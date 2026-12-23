//! Sounds in the world as an `AudioSource` of Unity plays them: quieter with the distance,
//! from the side on which they are, and higher while they come closer. What they play is a clip
//! or the voice of somebody who speaks right now.

use super::PcmClip;
use crate::effect::curve::{Key, value_at};
use bevy::{
    audio::{AddAudioSource, GlobalVolume, Source},
    prelude::*,
};
use fps_controller::{
    controller::FpsCamera,
    voice::{playback::Stream, speech::RATE},
};
use rodio::buffer::SamplesBuffer;
use std::{
    f32::consts::SQRT_2,
    num::{NonZeroU16, NonZeroU32},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

/// Metres per second.
const SPEED_OF_SOUND: f32 = 343.0;
/// Whatever seems to move faster has been put somewhere else.
const FASTEST: f32 = 300.0;
/// Seconds that a change of the loudness takes, so that nothing clicks.
const GLIDE: f32 = 0.005;
/// Limits for what the movement does to the pitch.
const SHIFTS: [f32; 2] = [0.25, 4.0];

/// How a sound gets quieter with the distance (`AudioSource.rolloffMode`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reach {
    /// It sounds the same everywhere.
    Everywhere,
    /// `near / distance`, and beyond `far` no quieter any more.
    Falling { near: f32, far: f32 },
    /// A curve over the distance in shares of `far`.
    Curve { far: f32, keys: &'static [Key] },
}

impl Reach {
    fn loudness(self, distance: f32) -> f32 {
        match self {
            Self::Everywhere => 1.0,
            Self::Falling { near, far } => near / distance.clamp(near, far),
            Self::Curve { far, keys } => value_at(keys, distance / far),
        }
    }
}

/// Where a sound comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    At(Vec3),
    /// A point of something in the world, in the axes of that thing, and then where that was
    /// when it vanished.
    With(Entity, Vec3),
}

/// How something sounds in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    pub volume: f32,
    /// 1 plays the clip as it was recorded.
    pub pitch: f32,
    pub reach: Reach,
    /// How much of its place is heard (`spatialBlend`).
    pub blend: f32,
    /// `dopplerLevel`.
    pub doppler: f32,
}

/// What the thread that plays a sound has to do with it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Levels {
    /// Loudness of the clip's own two channels.
    wide: f32,
    /// Loudness on the left and on the right of both channels together.
    sides: [f32; 2],
    /// 0 until somebody knows where the sound is.
    speed: f32,
}

#[derive(Debug, Default)]
struct Dial([AtomicU32; 4]);

impl Dial {
    fn set(&self, levels: Levels) {
        let [left, right] = levels.sides;
        let values = [levels.wide, left, right, levels.speed];
        for (place, value) in self.0.iter().zip(values) {
            place.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    fn get(&self) -> Levels {
        let [wide, left, right, speed] =
            [0, 1, 2, 3].map(|place| f32::from_bits(self.0[place].load(Ordering::Relaxed)));
        Levels {
            wide,
            sides: [left, right],
            speed,
        }
    }
}

/// What a [`Voice`] plays.
#[derive(Asset, TypePath)]
pub struct Track {
    tape: Tape,
    dial: Arc<Dial>,
}

enum Tape {
    Clip {
        samples: SamplesBuffer,
        loops: bool,
    },
    /// It can be played only once.
    Speech(Mutex<Option<Stream>>),
}

impl Decodable for Track {
    type Decoder = Needle;

    fn decoder(&self) -> Needle {
        Needle::new(self)
    }
}

enum Groove {
    Clip {
        rest: SamplesBuffer,
        /// The clip from its beginning, for the next turn.
        clip: Option<SamplesBuffer>,
    },
    Speech(Stream),
    Empty,
}

impl Groove {
    fn new(tape: &Tape) -> Self {
        match tape {
            Tape::Clip { samples, loops } => Self::Clip {
                rest: samples.clone(),
                clip: loops.then(|| samples.clone()),
            },
            Tape::Speech(stream) => {
                let mut stream = stream.lock().unwrap_or_else(PoisonError::into_inner);
                stream.take().map_or(Self::Empty, Self::Speech)
            }
        }
    }

    /// Frames per second.
    fn rate(&self) -> NonZeroU32 {
        match self {
            Self::Clip { rest, .. } => rest.sample_rate(),
            _ => const { NonZeroU32::new(RATE as u32).unwrap() },
        }
    }

    fn read(&mut self) -> Option<[f32; 2]> {
        let (rest, clip) = match self {
            Self::Clip { rest, clip } => (rest, clip),
            Self::Speech(stream) => return stream.next().map(|sample| [sample; 2]),
            Self::Empty => return None,
        };
        let left = match (rest.next(), clip) {
            (Some(left), _) => left,
            (None, Some(clip)) => {
                *rest = clip.clone();
                rest.next()?
            }
            (None, None) => return None,
        };
        let is_mono = rest.channels().get() == 1;
        let right = if is_mono { left } else { rest.next()? };
        Some([left, right])
    }
}

/// Reads a [`Track`]. It always gives two channels.
pub struct Needle {
    groove: Groove,
    dial: Arc<Dial>,
    levels: Option<Levels>,
    /// How far the levels go towards their goal with every frame.
    glide: f32,
    /// The two frames between which it stands, and where.
    frames: [[f32; 2]; 2],
    phase: f32,
    /// The second channel of the frame that has been begun.
    right: Option<f32>,
}

impl Needle {
    fn new(track: &Track) -> Self {
        let mut groove = Groove::new(&track.tape);
        Self {
            frames: [(); 2].map(|()| groove.read().unwrap_or_default()),
            glide: 1.0 / (GLIDE * groove.rate().get() as f32),
            groove,
            dial: track.dial.clone(),
            levels: None,
            phase: 0.0,
            right: None,
        }
    }

    /// The loudness that this frame has.
    fn levels(&mut self, goal: Levels) -> Levels {
        let levels = match self.levels {
            None => goal,
            Some(last) => {
                let near = |from: f32, to: f32| from + (to - from) * self.glide;
                Levels {
                    wide: near(last.wide, goal.wide),
                    sides: [0, 1].map(|side| near(last.sides[side], goal.sides[side])),
                    speed: goal.speed,
                }
            }
        };
        self.levels = Some(levels);
        levels
    }
}

impl Iterator for Needle {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(right) = self.right.take() {
            return Some(right);
        }
        let goal = self.dial.get();
        if goal.speed <= 0.0 && self.levels.is_none() {
            self.right = Some(0.0);
            return Some(0.0);
        }
        let levels = self.levels(goal);
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.frames = [self.frames[1], self.groove.read()?];
        }
        let [before, after] = self.frames;
        let [left, right] =
            [0, 1].map(|side| before[side] + (after[side] - before[side]) * self.phase);
        self.phase += levels.speed;
        let middle = 0.5 * (left + right);
        self.right = Some(levels.wide * right + levels.sides[1] * middle);
        Some(levels.wide * left + levels.sides[0] * middle)
    }
}

impl Source for Needle {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> NonZeroU16 {
        const { NonZeroU16::new(2).unwrap() }
    }

    fn sample_rate(&self) -> NonZeroU32 {
        self.groove.rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Something that is heard. It ends with its clip.
#[derive(Component, Debug)]
pub struct Voice {
    pub tone: Tone,
    pub spot: Spot,
    /// It waits where it is until this is over.
    pub pauses: bool,
    /// It ends together with the thing that it comes from, as everything does that loops.
    pub is_bound: bool,
    dial: Arc<Dial>,
    place: Option<Vec3>,
    /// Its thing has gone.
    is_over: bool,
}

impl Voice {
    /// A voice and what it has to play.
    pub fn new(clip: &PcmClip, loops: bool, tone: Tone, spot: Spot) -> (Self, Track) {
        let samples = clip.0.clone();
        Self::playing(Tape::Clip { samples, loops }, tone, spot)
    }

    /// The voice of somebody who speaks. It has no end.
    pub fn speaking(stream: Stream, tone: Tone, spot: Spot) -> (Self, Track) {
        Self::playing(Tape::Speech(Mutex::new(Some(stream))), tone, spot)
    }

    fn playing(tape: Tape, tone: Tone, spot: Spot) -> (Self, Track) {
        let dial = Arc::new(Dial::default());
        let voice = Self {
            tone,
            spot,
            pauses: false,
            is_bound: matches!(tape, Tape::Clip { loops: true, .. }),
            dial: dial.clone(),
            place: None,
            is_over: false,
        };
        (voice, Track { tape, dial })
    }
}

/// Where the player hears from.
#[derive(Debug, Clone, Copy, Default)]
struct Ear {
    place: Vec3,
    right: Vec3,
    velocity: Vec3,
}

fn velocity(from: Option<Vec3>, to: Vec3, seconds: f32) -> Vec3 {
    let velocity = from.map_or(Vec3::ZERO, |from| (to - from) / seconds.max(1e-4));
    if velocity.length() > FASTEST {
        Vec3::ZERO
    } else {
        velocity
    }
}

impl Tone {
    /// How a sound at a place that moves is heard.
    fn heard(&self, ear: &Ear, place: Vec3, velocity: Vec3) -> Levels {
        if self.reach == Reach::Everywhere {
            return Levels {
                wide: self.volume,
                sides: [0.0; 2],
                speed: self.pitch,
            };
        }
        let way = place - ear.place;
        let direction = way.normalize_or_zero();
        let loudness = self.volume * self.blend * self.reach.loudness(way.length());
        // Both sides together are always equally strong, and each is 1 in the middle.
        let side = direction.dot(ear.right).clamp(-1.0, 1.0);
        let coming = self.doppler * ear.velocity.dot(direction);
        let leaving = self.doppler * velocity.dot(direction);
        let shift = (SPEED_OF_SOUND + coming) / (SPEED_OF_SOUND + leaving).max(1.0);
        Levels {
            wide: self.volume * (1.0 - self.blend),
            sides: [-side, side].map(|side| loudness * (1.0 + side).sqrt().min(SQRT_2)),
            speed: self.pitch * shift.clamp(SHIFTS[0], SHIFTS[1]),
        }
    }
}

/// Every voice is told how it is heard from the camera.
fn tune(
    time: Res<Time<Real>>,
    master: Res<GlobalVolume>,
    cameras: Query<(&GlobalTransform, Has<FpsCamera>), With<Camera3d>>,
    mut last_ear: Local<Ear>,
    mut voices: Query<(&mut Voice, Option<&mut AudioSink>)>,
    places: Query<&GlobalTransform>,
) {
    let seconds = time.delta_secs();
    let camera = cameras.iter().max_by_key(|(_, is_player)| *is_player);
    if let Some((camera, _)) = camera {
        let place = camera.translation();
        *last_ear = Ear {
            place,
            right: *camera.right(),
            velocity: velocity(Some(last_ear.place), place, seconds),
        };
    }
    for (mut voice, sink) in &mut voices {
        let place = match voice.spot {
            Spot::At(place) => Some(place),
            Spot::With(thing, point) => {
                let thing = places.get(thing).ok();
                thing.map(|thing| thing.transform_point(point))
            }
        };
        // The thing can be gone before anybody has heard where it is.
        let last = voice.place.filter(|_| !voice.is_bound);
        let Some(place) = place.or(last) else {
            voice.is_over = true;
            continue;
        };
        let velocity = velocity(voice.place, place, seconds);
        voice.place = Some(place);
        voice.dial.set(if voice.pauses {
            Levels::default()
        } else {
            voice.tone.heard(&last_ear, place, velocity)
        });
        // Bevy only applies it when a sound begins.
        if let Some(mut sink) = sink.filter(|_| master.is_changed()) {
            sink.set_volume(master.volume);
        }
    }
}

/// Not a part of [`tune`]: at the same time Bevy begins the new sounds, and one that is gone
/// by then would end the program.
fn end(mut commands: Commands, voices: Query<(Entity, &Voice)>) {
    for (entity, _) in voices.iter().filter(|(_, voice)| voice.is_over) {
        commands.entity(entity).try_despawn();
    }
}

pub fn install(app: &mut App) {
    app.add_audio_source::<Track>()
        .add_systems(PostUpdate, tune.after(TransformSystems::Propagate))
        .add_systems(Last, end);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEAR: Reach = Reach::Falling {
        near: 5.0,
        far: 100.0,
    };
    const HERE: Spot = Spot::At(Vec3::ZERO);

    fn tone(reach: Reach) -> Tone {
        Tone {
            volume: 0.8,
            pitch: 1.0,
            reach,
            blend: 1.0,
            doppler: 1.0,
        }
    }

    fn ear() -> Ear {
        Ear {
            right: Vec3::X,
            ..default()
        }
    }

    fn clip(samples: Vec<f32>) -> PcmClip {
        let [channels, rate] = [NonZeroU16::new(1), NonZeroU16::new(48_000)].map(Option::unwrap);
        PcmClip(SamplesBuffer::new(channels, rate.into(), samples))
    }

    #[test]
    fn sounds_get_quieter_with_the_distance() {
        assert_eq!(Reach::Everywhere.loudness(1000.0), 1.0);
        for (distance, loudness) in [(1.0, 1.0), (5.0, 1.0), (10.0, 0.5), (500.0, 0.05)] {
            assert_eq!(NEAR.loudness(distance), loudness);
        }
        let ahead = tone(NEAR).heard(&ear(), Vec3::NEG_Z * 10.0, Vec3::ZERO);
        assert_eq!((ahead.wide, ahead.sides, ahead.speed), (0.0, [0.4; 2], 1.0));
    }

    #[test]
    fn sounds_come_from_their_side() {
        let [left, right] = tone(NEAR).heard(&ear(), Vec3::X, Vec3::ZERO).sides;
        assert!(left < 1e-6 && (right - 0.8 * SQRT_2).abs() < 1e-6);
        let place = Vec3::new(-1.0, 0.0, -1.0);
        let [left, right] = tone(NEAR).heard(&ear(), place, Vec3::ZERO).sides;
        assert!(left > right);
        assert!((left * left + right * right - 2.0 * 0.8 * 0.8).abs() < 1e-5);
    }

    #[test]
    fn whatever_comes_closer_sounds_higher() {
        let place = Vec3::NEG_Z * 20.0;
        let heard = |velocity| tone(NEAR).heard(&ear(), place, velocity).speed;
        assert!((heard(Vec3::Z * 34.3) - 1.0 / 0.9).abs() < 1e-5);
        assert!(heard(Vec3::NEG_Z * 34.3) < 1.0);
        assert_eq!(heard(Vec3::X * 34.3), 1.0);
        assert_eq!(velocity(Some(Vec3::ZERO), Vec3::X * 90.0, 0.01), Vec3::ZERO);
    }

    /// Bevy begins the new sounds at the same time as they are tuned.
    fn begin(mut commands: Commands, voices: Query<Entity, Added<Voice>>) {
        for voice in &voices {
            commands.entity(voice).insert(Name::new("begun"));
        }
    }

    #[test]
    fn a_sound_outlives_its_thing_unless_it_is_bound_to_it() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<GlobalVolume>()
            .add_systems(PostUpdate, (tune, begin).chain_ignore_deferred())
            .add_systems(Last, end);
        let thing = app.world_mut().spawn(GlobalTransform::default()).id();
        let speak = |app: &mut App, loops, is_bound| {
            let spot = Spot::With(thing, Vec3::ZERO);
            let (mut voice, _) = Voice::new(&clip(vec![0.0; 9]), loops, tone(NEAR), spot);
            voice.is_bound |= is_bound;
            app.world_mut().spawn(voice).id()
        };
        let shot = speak(&mut app, false, false);
        let fire = speak(&mut app, true, false);
        let snowball = speak(&mut app, false, true);
        app.update();
        app.world_mut().despawn(thing);
        let too_late = speak(&mut app, false, false);
        app.update();
        let voices = [shot, fire, snowball, too_late];
        let are_there = voices.map(|voice| app.world().get_entity(voice).is_ok());
        assert_eq!(are_there, [true, false, false, false]);
    }

    #[test]
    fn a_track_waits_for_its_place_and_ends_with_its_clip() {
        let clip = clip(vec![1.0; 100]);
        let (voice, track) = Voice::new(&clip, false, tone(Reach::Everywhere), HERE);
        let mut needle = track.decoder();
        assert_eq!([needle.next(), needle.next()], [Some(0.0); 2]);
        let levels = voice.tone.heard(&ear(), Vec3::ZERO, Vec3::ZERO);
        voice.dial.set(levels);
        // The very first sample is as loud as it should be.
        assert_eq!([needle.next(), needle.next()], [Some(0.8); 2]);
        assert_eq!(needle.count(), 2 * 98);
    }

    #[test]
    fn the_pitch_makes_a_clip_shorter_and_loops_go_on() {
        let slope: Vec<f32> = (0..101).map(|number| number as f32).collect();
        let fast = Tone {
            volume: 1.0,
            pitch: 2.0,
            ..tone(Reach::Everywhere)
        };
        for loops in [false, true] {
            let (voice, track) = Voice::new(&clip(slope.clone()), loops, fast, HERE);
            voice
                .dial
                .set(voice.tone.heard(&ear(), Vec3::ZERO, Vec3::ZERO));
            let heard: Vec<f32> = track.decoder().step_by(2).take(120).collect();
            assert_eq!(heard[..4], [0.0, 2.0, 4.0, 6.0]);
            assert_eq!(heard.len(), if loops { 120 } else { 50 });
        }
    }
}
