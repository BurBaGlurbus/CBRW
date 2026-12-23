//! Sounds in the world as an `AudioSource` of Unity plays them: quieter with the distance,
//! from the side on which they are, and higher while they come closer. What they play is a clip
//! or the voice of somebody who speaks right now.
//!
//! The laws for that come from the engine of the original, `UnityPlayer.dll`: distance, share of
//! the place and Doppler effect from `AudioSource` (`0xAAFE70`), the two sides from the sound
//! library FMOD (`setPan` `0x111DB20`, `ChannelSoftware::update3D` `0x1130E40`). A clip with one
//! channel is 3 dB quieter there than somebody who only knows the clip would think.

use super::{
    PcmClip,
    filters::{Filter, Worker},
    loudspeaker,
};
use crate::effect::curve::{Key, value_at};
use bevy::{
    audio::{GlobalVolume, Source},
    prelude::*,
};
use fps_controller::{
    controller::FpsCamera,
    voice::{playback::Stream, speech},
};
use rodio::buffer::SamplesBuffer;
use std::{
    f32::consts::FRAC_1_SQRT_2,
    num::{NonZeroU16, NonZeroU32},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

/// Metres per second.
const SPEED_OF_SOUND: f32 = 340.0;
/// Whatever seems to move faster has been put somewhere else.
const FASTEST: f32 = 300.0;
/// The least distance, and the least pitch of something that leaves as fast as its sound.
const LEAST: f32 = 1e-6;
/// Every sound begins in silence and has its loudness after so many frames, as in the original
/// (`0x10A3D80`). Some loops of the maps begin far from zero and would click.
const RAMP: f32 = 64.0;
/// Seconds that a change of the loudness takes, so that nothing clicks.
const GLIDE: f32 = 0.005;
/// Seconds that a sound still goes on when it ends before its clip does. It falls silent
/// meanwhile.
const FAREWELL: f32 = 0.06;
/// So many seconds later it goes anyway. Then nobody reads the mixer.
const LAST_WAIT: f32 = 1.0;

/// How a sound gets quieter with the distance (`AudioSource.rolloffMode`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reach {
    /// It sounds the same everywhere.
    Everywhere,
    /// `near / distance`. Unity's handbook says that such a sound gets no quieter beyond its
    /// greatest distance, but the engine of the original does not look at that.
    Falling { near: f32 },
    /// A curve over the distance in shares of `far`.
    Curve { far: f32, keys: &'static [Key] },
}

impl Reach {
    fn loudness(self, distance: f32) -> f32 {
        match self {
            Self::Everywhere => 1.0,
            Self::Falling { near } => (near / distance.max(LEAST)).min(1.0),
            Self::Curve { far, keys } => value_at(keys, distance / far).clamp(0.0, 1.0),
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
    /// How much of its place is heard (`spatialBlend`). The rest sounds as it does everywhere.
    pub blend: f32,
    /// `dopplerLevel`.
    pub doppler: f32,
}

/// What the thread that plays a sound has to do with it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Levels {
    /// Loudness of the clip as it is.
    wide: f32,
    /// Loudness on the left and on the right of all its channels together.
    sides: [f32; 2],
    /// 0 until somebody knows where the sound is.
    speed: f32,
    /// The sound is about to end, and its filter with it.
    ends: bool,
}

impl Levels {
    /// The sound goes on while it falls silent.
    fn ending(self) -> Self {
        Self {
            wide: 0.0,
            sides: [0.0; 2],
            ends: true,
            ..self
        }
    }
}

#[derive(Debug, Default)]
struct Dial {
    /// Both kinds of loudness and the speed.
    values: [AtomicU32; 4],
    ends: AtomicBool,
}

impl Dial {
    fn set(&self, levels: Levels) {
        let [left, right] = levels.sides;
        let values = [levels.wide, left, right, levels.speed];
        for (place, value) in self.values.iter().zip(values) {
            place.store(value.to_bits(), Ordering::Relaxed);
        }
        self.ends.store(levels.ends, Ordering::Relaxed);
    }

    fn get(&self) -> Levels {
        let [wide, left, right, speed] =
            [0, 1, 2, 3].map(|place| f32::from_bits(self.values[place].load(Ordering::Relaxed)));
        Levels {
            wide,
            sides: [left, right],
            speed,
            ends: self.ends.load(Ordering::Relaxed),
        }
    }
}

/// What a [`Voice`] plays.
#[derive(Asset, TypePath)]
pub struct Track {
    tape: Tape,
    dial: Arc<Dial>,
    filter: Option<Filter>,
}

impl Track {
    /// The source has a filter behind it.
    pub fn through(self, filter: Option<Filter>) -> Self {
        Self { filter, ..self }
    }

    /// The clip as it was given.
    #[cfg(test)]
    pub fn samples(&self) -> Vec<f32> {
        match &self.tape {
            Tape::Clip { samples, .. } => samples.clone().collect(),
            Tape::Speech(_) => Vec::new(),
        }
    }
}

enum Tape {
    Clip {
        samples: SamplesBuffer,
        loops: bool,
    },
    /// It can be played only once.
    Speech(Box<Mutex<Option<Stream>>>),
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
    fn rate(&self) -> f32 {
        match self {
            Self::Clip { rest, .. } => rest.sample_rate().get() as f32,
            _ => speech::RATE as f32,
        }
    }

    fn is_mono(&self) -> bool {
        match self {
            Self::Clip { rest, .. } => rest.channels().get() == 1,
            _ => true,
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

/// Reads a [`Track`]. It always gives two channels, and as many frames per second as the mixer
/// has, because the filters of the original work behind everything that changes the pitch.
pub struct Needle {
    groove: Groove,
    dial: Arc<Dial>,
    levels: Option<Levels>,
    /// How far the levels go towards their goal with every frame.
    glide: f32,
    /// How much of its loudness the sound has at its beginning.
    risen: f32,
    /// Frames of the clip for each one that is heard.
    step: f32,
    /// The clip has only one channel.
    is_mono: bool,
    /// The two frames between which it stands, and where.
    frames: [[f32; 2]; 2],
    phase: f32,
    /// The clip has ended.
    is_over: bool,
    /// Frames that are left as soon as the sound has to end.
    rest: u32,
    filter: Option<Worker>,
    /// The second channel of the frame that has been begun.
    right: Option<f32>,
}

impl Needle {
    fn new(track: &Track) -> Self {
        let mut groove = Groove::new(&track.tape);
        let rate = loudspeaker::RATE.get() as f32;
        Self {
            frames: [(); 2].map(|()| groove.read().unwrap_or_default()),
            glide: 1.0 / (GLIDE * rate),
            risen: 0.0,
            step: groove.rate() / rate,
            is_mono: groove.is_mono(),
            groove,
            dial: track.dial.clone(),
            levels: None,
            phase: 0.0,
            is_over: false,
            rest: (FAREWELL * rate) as u32,
            filter: track.filter.as_ref().map(Worker::new),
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
                    ..goal
                }
            }
        };
        self.levels = Some(levels);
        levels
    }

    /// The next frame of the clip, as loud on each side as it should be.
    fn read(&mut self, goal: Levels) -> Option<[f32; 2]> {
        while self.phase >= 1.0 && !self.is_over {
            self.phase -= 1.0;
            match self.groove.read() {
                Some(frame) => self.frames = [self.frames[1], frame],
                None => self.is_over = true,
            }
        }
        if self.is_over {
            return None;
        }
        let levels = self.levels(goal);
        let [before, after] = self.frames;
        let [left, right] =
            [0, 1].map(|side| before[side] + (after[side] - before[side]) * self.phase);
        self.phase += self.step * levels.speed;
        let risen = self.risen;
        self.risen = (risen + 1.0 / RAMP).min(1.0);
        // In its place a clip has no width: both of its channels come from there. One channel
        // alone is divided between the two sides.
        let (wide, both) = if self.is_mono {
            (FRAC_1_SQRT_2 * levels.wide, left)
        } else {
            (levels.wide, left + right)
        };
        Some([
            risen * (wide * left + levels.sides[0] * both),
            risen * (wide * right + levels.sides[1] * both),
        ])
    }
}

impl Iterator for Needle {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(right) = self.right.take() {
            return Some(right);
        }
        let goal = self.dial.get();
        if goal.ends {
            self.rest = self.rest.checked_sub(1)?;
        }
        let is_waiting = goal.speed <= 0.0;
        if is_waiting && self.levels.is_none() {
            self.right = Some(0.0);
            return Some(0.0);
        }
        let sound = self.read(goal);
        let [left, right] = match &mut self.filter {
            Some(filter) => filter.pass(sound, is_waiting || goal.ends)?,
            None => sound?,
        };
        self.right = Some(right);
        Some(left)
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
        loudspeaker::RATE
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
}

/// Put on a [`Voice`], it ends that before its clip does. It falls silent within so many seconds
/// and goes when the loudspeaker has come to its end. If it went earlier, it would click, and one
/// long frame is enough for that.
#[derive(Component, Debug)]
pub struct Fading(f32);

impl Default for Fading {
    fn default() -> Self {
        Self(FAREWELL)
    }
}

/// Ends a voice.
pub fn hush(commands: &mut Commands, voice: Entity) {
    commands.entity(voice).try_insert(Fading::default());
}

impl Voice {
    /// A voice and what it has to play.
    pub fn new(clip: &PcmClip, loops: bool, tone: Tone, spot: Spot) -> (Self, Track) {
        let samples = clip.0.clone();
        Self::playing(Tape::Clip { samples, loops }, tone, spot)
    }

    /// The voice of somebody who speaks. It has no end.
    pub fn speaking(stream: Stream, tone: Tone, spot: Spot) -> (Self, Track) {
        let stream = Box::new(Mutex::new(Some(stream)));
        Self::playing(Tape::Speech(stream), tone, spot)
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
        };
        let filter = None;
        (voice, Track { tape, dial, filter })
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
                speed: self.pitch,
                ..default()
            };
        }
        let way = place - ear.place;
        let direction = way.normalize_or_zero();
        let mixed =
            |here: f32, everywhere: f32| self.blend * here + (1.0 - self.blend) * everywhere;
        // The distance counts for all of the sound, not only for the share that has a place.
        let loudness = self.volume * mixed(self.reach.loudness(way.length()), 1.0);
        // Both sides together are always equally strong.
        let side = direction.dot(ear.right).clamp(-1.0, 1.0);
        let strong = (2.0 - side * side).sqrt();
        let leaving = self.doppler * (velocity - ear.velocity).dot(direction);
        let shift = ((SPEED_OF_SOUND - leaving) / SPEED_OF_SOUND).max(LEAST);
        Levels {
            wide: loudness * (1.0 - self.blend),
            sides: [-side, side].map(|side| loudness * self.blend * 0.5 * (strong + side)),
            speed: self.pitch * mixed(shift, 1.0),
            ends: false,
        }
    }
}

/// Every voice is told how it is heard from the camera.
#[allow(clippy::type_complexity)]
fn tune(
    mut commands: Commands,
    time: Res<Time<Real>>,
    master: Res<GlobalVolume>,
    cameras: Query<(&GlobalTransform, Has<FpsCamera>), With<Camera3d>>,
    mut last_ear: Local<Ear>,
    mut voices: Query<(
        Entity,
        &mut Voice,
        Option<&mut AudioSink>,
        Option<&mut Fading>,
    )>,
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
    for (entity, mut voice, sink, fading) in &mut voices {
        // It is only applied when a sound begins.
        if let Some(mut sink) = sink.filter(|_| master.is_changed()) {
            sink.set_volume(master.volume);
        }
        if let Some(mut fading) = fading {
            fading.0 -= seconds;
            voice.dial.set(voice.dial.get().ending());
            continue;
        }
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
            voice.dial.set(voice.dial.get().ending());
            // Nobody has heard anything of it yet.
            let is_new = voice.place.is_none();
            let fading = if is_new { Fading(0.0) } else { default() };
            commands.entity(entity).try_insert(fading);
            continue;
        };
        let velocity = velocity(voice.place, place, seconds);
        voice.place = Some(place);
        voice.dial.set(if voice.pauses {
            Levels::default()
        } else {
            voice.tone.heard(&last_ear, place, velocity)
        });
    }
}

fn end(mut commands: Commands, voices: Query<(Entity, &Fading, Option<&AudioSink>)>) {
    for (entity, &Fading(seconds), sink) in &voices {
        let is_unheard = sink.is_none_or(|sink| sink.empty() || seconds < -LAST_WAIT);
        if seconds <= 0.0 && is_unheard {
            commands.entity(entity).try_despawn();
        }
    }
}

pub fn install(app: &mut App) {
    loudspeaker::add_source::<Track>(app);
    app.add_systems(PostUpdate, tune.after(TransformSystems::Propagate))
        .add_systems(Last, end);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::reverb::Acoustics;
    use bevy::time::TimeUpdateStrategy;
    use rodio::Player;
    use std::f32::consts::TAU;

    const NEAR: Reach = Reach::Falling { near: 5.0 };
    const HERE_AT: Vec3 = Vec3::ZERO;
    const HERE: Spot = Spot::At(HERE_AT);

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

    fn recorded(channels: u16, rate: u32, samples: Vec<f32>) -> PcmClip {
        let channels = NonZeroU16::new(channels).unwrap();
        PcmClip(SamplesBuffer::new(
            channels,
            NonZeroU32::new(rate).unwrap(),
            samples,
        ))
    }

    /// The same on both sides.
    fn clip(samples: Vec<f32>) -> PcmClip {
        let both = samples.iter().flat_map(|sample| [*sample; 2]);
        recorded(2, 48_000, both.collect())
    }

    /// What is heard of a clip that is always the same, as soon as it is as loud as it should be.
    fn heard(frame: &[f32], tone: Tone, place: Vec3) -> [f32; 2] {
        let clip = recorded(frame.len() as u16, 48_000, frame.repeat(99));
        let (voice, track) = Voice::new(&clip, false, tone, HERE);
        voice.dial.set(tone.heard(&ear(), place, Vec3::ZERO));
        let mut needle = track.decoder().skip(2 * RAMP as usize);
        [0, 1].map(|_| needle.next().unwrap())
    }

    fn assert_near(is: [f32; 2], wanted: [f32; 2]) {
        let is_near = is
            .iter()
            .zip(wanted)
            .all(|(is, wanted)| (is - wanted).abs() < 1e-4);
        assert!(is_near, "{is:?}, {wanted:?}");
    }

    #[test]
    fn sounds_get_quieter_with_the_distance() {
        assert_eq!(Reach::Everywhere.loudness(1000.0), 1.0);
        for (distance, loudness) in [(0.0, 1.0), (5.0, 1.0), (10.0, 0.5), (500.0, 0.01)] {
            assert_eq!(NEAR.loudness(distance), loudness);
        }
        let keys = &[(0.2, 1.1, 0.0), (1.0, -0.1, 0.0)];
        let radio = Reach::Curve { far: 10.0, keys };
        assert_eq!([0.0, 20.0].map(|way| radio.loudness(way)), [1.0, 0.0]);
        let ahead = tone(NEAR).heard(&ear(), Vec3::NEG_Z * 10.0, Vec3::ZERO);
        assert_eq!((ahead.wide, ahead.speed), (0.0, 1.0));
        assert_near(ahead.sides, [0.4 * FRAC_1_SQRT_2; 2]);
    }

    /// These numbers are answers of the original's own function (`0x1130E40`).
    #[test]
    fn sounds_come_from_their_side() {
        for (degrees, left, right) in [
            (0.0_f32, FRAC_1_SQRT_2, FRAC_1_SQRT_2),
            (30.0, 0.41144, 0.91144),
            (60.0, 0.126, 0.99203),
            (90.0, 0.0, 1.0),
            (135.0, 0.25882, 0.96593),
            (-30.0, 0.91144, 0.41144),
        ] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let place = Vec3::new(3.0 * sin, 0.0, -3.0 * cos);
            let loud = Tone {
                volume: 1.0,
                ..tone(NEAR)
            };
            assert_near(heard(&[1.0], loud, place), [left, right]);
            // Both channels of a clip are there.
            let both = heard(&[1.0, 0.5], loud, place);
            assert_near(both, [1.5 * left, 1.5 * right]);
        }
    }

    #[test]
    fn a_clip_without_a_place_is_as_it_is() {
        let flat = tone(Reach::Everywhere);
        assert_near(heard(&[1.0, 0.5], flat, Vec3::X), [0.8, 0.4]);
        // One channel is divided between the sides.
        assert_near(heard(&[1.0], flat, Vec3::X), [0.8 * FRAC_1_SQRT_2; 2]);
        // A fifth of this one has a place, and all of it gets quieter with the distance.
        let partly = Tone {
            volume: 1.0,
            blend: 0.2,
            ..tone(NEAR)
        };
        let loudness = 0.2 * 0.5 + 0.8;
        let sides = [0.56569 * loudness, 0.76569 * loudness];
        assert_near(heard(&[1.0], partly, Vec3::X * 10.0), sides);
        let sides = [0.8 * loudness, (0.8 * 0.5 + 0.2 * 1.5) * loudness];
        assert_near(heard(&[1.0, 0.5], partly, Vec3::X * 10.0), sides);
    }

    #[test]
    fn whatever_comes_closer_sounds_higher() {
        let place = Vec3::NEG_Z * 20.0;
        let speed = |tone: Tone, ear: Ear, velocity| tone.heard(&ear, place, velocity).speed;
        let heard = |velocity| speed(tone(NEAR), ear(), velocity);
        assert!((heard(Vec3::Z * 34.0) - 1.1).abs() < 1e-5);
        assert!((heard(Vec3::NEG_Z * 34.0) - 0.9).abs() < 1e-5);
        assert_eq!(heard(Vec3::X * 34.0), 1.0);
        assert_eq!(velocity(Some(Vec3::ZERO), Vec3::X * 90.0, 0.01), Vec3::ZERO);
        // The same if the player runs towards it.
        let running = Ear {
            velocity: Vec3::NEG_Z * 34.0,
            ..ear()
        };
        assert!((speed(tone(NEAR), running, Vec3::ZERO) - 1.1).abs() < 1e-5);
        let partly = Tone {
            blend: 0.2,
            doppler: 2.0,
            ..tone(NEAR)
        };
        assert!((speed(partly, ear(), Vec3::Z * 34.0) - 1.04).abs() < 1e-5);
    }

    #[test]
    fn a_sound_outlives_its_thing_unless_it_is_bound_to_it() {
        let frame = 0.7 * FAREWELL;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
                frame,
            )))
            .init_resource::<GlobalVolume>()
            .add_systems(PostUpdate, tune)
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
        let are_there = |app: &App| voices.map(|voice| app.world().get_entity(voice).is_ok());
        // They get a moment to fade.
        assert_eq!(are_there(&app), [true, true, true, false]);
        let levels = |app: &App, voice| app.world().get::<Voice>(voice).unwrap().dial.get();
        let silent = Levels {
            speed: 1.0,
            ends: true,
            ..default()
        };
        assert_eq!(levels(&app, fire), silent);
        assert!(levels(&app, shot).sides[0] > 0.1);
        app.update();
        app.update();
        assert_eq!(are_there(&app), [true, false, false, false]);
    }

    /// The end of a map is a long frame.
    #[test]
    fn a_sound_fades_however_long_a_frame_takes() {
        let mut app = App::new();
        let frame = Duration::from_secs_f32(5.0 * FAREWELL);
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
            .init_resource::<GlobalVolume>()
            .add_systems(PostUpdate, tune)
            .add_systems(Last, end);
        let (voice, track) = Voice::new(&clip(vec![0.5; 9]), true, tone(Reach::Everywhere), HERE);
        let (player, sound) = Player::new();
        player.append(track.decoder());
        let voice = app.world_mut().spawn((voice, AudioSink::new(player))).id();
        let is_there = |app: &App| app.world().get_entity(voice).is_ok();
        app.update();
        let mut left = sound.step_by(2);
        let mut hear = |frames: usize| left.by_ref().take(frames).collect::<Vec<f32>>();
        assert!((hear(1000)[999] - 0.4).abs() < 1e-4);

        hush(&mut app.world_mut().commands(), voice);
        app.update();
        app.update();
        assert!(is_there(&app), "nobody has heard its end yet");
        let end = hear(loudspeaker::RATE.get() as usize / 10);
        let step = |pair: &[f32]| (pair[1] - pair[0]).abs();
        assert!(end[0] > 0.39 && end.windows(2).all(|pair| step(pair) < 0.002));
        assert_eq!(end.last(), Some(&0.0));
        app.update();
        assert!(!is_there(&app));

        // Nobody listens to this one.
        let (voice, track) = Voice::new(&clip(vec![0.5; 9]), true, tone(Reach::Everywhere), HERE);
        let (player, _sound) = Player::new();
        player.append(track.decoder());
        let voice = app.world_mut().spawn((voice, AudioSink::new(player)));
        let voice = voice.id();
        hush(&mut app.world_mut().commands(), voice);
        for _ in 0..5 {
            app.update();
        }
        assert!(app.world().get_entity(voice).is_err());
    }

    #[test]
    fn a_track_waits_for_its_place_and_ends_with_its_clip() {
        let clip = clip(vec![1.0; 100]);
        let (voice, track) = Voice::new(&clip, false, tone(Reach::Everywhere), HERE);
        let mut needle = track.decoder();
        assert_eq!([needle.next(), needle.next()], [Some(0.0); 2]);
        let levels = voice.tone.heard(&ear(), Vec3::ZERO, Vec3::ZERO);
        voice.dial.set(levels);
        // It is as loud as it should be after a moment (1.3 ms).
        let heard: Vec<f32> = needle.step_by(2).collect();
        assert_eq!(
            [heard[0], heard[32], heard[64], heard[98]],
            [0.0, 0.4, 0.8, 0.8]
        );
        assert_eq!(heard.len(), 99);
    }

    #[test]
    fn the_pitch_makes_a_clip_shorter_and_loops_go_on() {
        let slope: Vec<f32> = (0..201).map(|number| number as f32).collect();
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
            let heard: Vec<f32> = track.decoder().step_by(2).take(220).collect();
            assert_eq!(heard[64..68], [128.0, 130.0, 132.0, 134.0]);
            assert_eq!(heard.len(), if loops { 220 } else { 100 });
        }
    }

    #[test]
    fn a_loop_has_no_gap() {
        // Ten whole waves, so that its end goes on in its beginning.
        const FRAMES: usize = 4410;
        let wave = |frame: usize| (10.0 * TAU * frame as f32 / FRAMES as f32).sin();
        let samples = (0..FRAMES).flat_map(|frame| [wave(frame); 2]).collect();
        let clip = recorded(2, 44_100, samples);
        let loud = Tone {
            volume: 1.0,
            ..tone(Reach::Everywhere)
        };
        let (voice, track) = Voice::new(&clip, true, loud, HERE);
        voice.dial.set(loud.heard(&ear(), HERE_AT, Vec3::ZERO));
        // The clip has another rate than the mixer, and a tenth of a second is as long there.
        let sound = track.decoder().step_by(2).take(3 * 4800);
        for (frame, sample) in sound.enumerate().skip(RAMP as usize) {
            let wanted = (10.0 * TAU * frame as f32 / 4800.0).sin();
            assert!(
                (sample - wanted).abs() < 5e-3,
                "{frame}: {sample}, {wanted}"
            );
        }
    }

    #[test]
    fn a_source_with_a_filter_ends_a_moment_after_its_clip() {
        let hall = Filter::reverb(Acoustics {
            dry: 0.0,
            room: -1000.0,
            room_hf: -300.0,
            decay: 1.49,
            decay_hf_ratio: 0.59,
            reflections: -1219.0,
            reflections_delay: 0.0,
            reverb: 441.0,
            reverb_delay: 0.011,
            diffusion: 100.0,
            density: 100.0,
            hf_edge: 5000.0,
        });
        let hear = |filter| {
            let (voice, track) =
                Voice::new(&clip(vec![0.5; 4801]), false, tone(Reach::Everywhere), HERE);
            voice
                .dial
                .set(voice.tone.heard(&ear(), HERE_AT, Vec3::ZERO));
            let sound: Vec<f32> = track.through(filter).decoder().step_by(2).collect();
            sound
        };
        let dry = hear(None);
        assert_eq!((dry.len(), dry[4799]), (4800, 0.4));
        let first = hear(Some(hall.clone()));
        assert!((4800 + 1000..4800 + 1024).contains(&first.len()));
        // The sound itself is still as loud, and the room comes on top of it.
        assert!((first[1] - dry[1]).abs() < 0.01 * dry[1] && (first[4799] - 0.4).abs() > 0.03);
        let step = |pair: &[f32]| (pair[1] - pair[0]).abs();
        assert!(first[4801..].windows(2).all(|pair| step(pair) < 0.01));
        // The next sound of the same source begins with what is left of the last one.
        let second = hear(Some(hall));
        assert!(second[0] > first[0] + 0.02, "{} {}", second[0], first[0]);
    }
}
