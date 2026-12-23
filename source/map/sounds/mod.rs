//! The sounds that a map has of its own: its ambience, radios, the hum of the walls of light in
//! King of the Hill and of the statue, and the music of a film. `importers/map_sounds.py` writes
//! them into `scene.json`, and each clip once for all maps into `target/maps/sounds`.
//!
//! In the original they begin with their scene and end with it. That happens behind the black
//! curtain, which opens at once (`LoadingScreen` `0xF790B0`). Nothing makes them quieter while
//! it falls, and nothing but the main volume changes how loud they are.

mod preview;

use super::{
    import::{ensure_map_imported, maps_dir},
    paint::parse,
};
use crate::{
    AppMode,
    effect::curve::Key,
    sound::{
        PcmClip, decode_pcm_chunk,
        filters::{Edge, Filter},
        placed::{Fading, Reach, Spot, Tone, Track, Voice, hush},
        reverb::Acoustics,
    },
    ui::fade::FadeState,
};
use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::{
    controller::{FpsCamera, MAP_BIT},
    online::level::{Away, OfMap, Parts},
};
use serde::Deserialize;
use std::{
    fs, io,
    sync::{Mutex, PoisonError},
    thread::{self, JoinHandle},
};

/// The scene of the dorm, which is built from files of its own.
const DORM: u32 = 2;

/// Seconds between two looks of `DiffuseAudio` for walls (`Awake` `0x11E3B10`).
const LOOKS_EVERY: f32 = 0.1;
/// Behind a wall the edge of the low pass goes to this share of itself (`SlowUpdate`
/// `0x11E3C20`).
const DULLER: f32 = 0.09;
/// Shares of the way that loudness and edge go per second (`Update` `0x11EAFA0`).
const VOLUME_SPEED: f32 = 5.0;
const EDGE_SPEED: f32 = 4.0;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ReachData {
    Falling { near: f32 },
    Curve { far: f32, keys: Vec<Key> },
}

impl ReachData {
    fn reach(self) -> Reach {
        match self {
            Self::Falling { near } => Reach::Falling { near },
            Self::Curve { far, keys } => Reach::Curve {
                far,
                keys: keep(keys),
            },
        }
    }
}

/// A [`Reach`] is there as long as the program. All maps together have three curves.
fn keep(keys: Vec<Key>) -> &'static [Key] {
    static KNOWN: Mutex<Vec<&[Key]>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(same) = known.iter().find(|known| **known == keys) {
        return same;
    }
    let keys: &'static [Key] = keys.leak();
    known.push(keys);
    keys
}

#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum FilterData {
    Reverb(Acoustics),
    HighPass { edge: f32, quality: f32 },
    LowPass { edge: f32, quality: f32 },
}

impl FilterData {
    fn filter(self) -> Filter {
        match self {
            Self::Reverb(acoustics) => Filter::reverb(acoustics),
            Self::HighPass { edge, quality } => Filter::HighPass { edge, quality },
            Self::LowPass { edge, quality } => Filter::LowPass {
                edge: Edge::new(edge),
                quality,
            },
        }
    }
}

/// What walls do to a source with the script `DiffuseAudio`.
#[derive(Deserialize, Debug, Clone, Copy)]
struct WallData {
    starts_silent: bool,
    /// What is left of the loudness behind a wall.
    volume: f32,
}

/// A source as the importer writes it.
#[derive(Deserialize)]
pub struct SoundData {
    /// What the clip is called in the original.
    name: String,
    /// Its file in `target/maps/sounds`.
    clip: String,
    volume: f32,
    pitch: f32,
    loops: bool,
    blend: f32,
    doppler: f32,
    reach: ReachData,
    /// In the axes of its part, if it has one.
    position: Vec3,
    part: Option<usize>,
    filter: Option<FilterData>,
    walls: Option<WallData>,
}

/// A source of the map that is in the world. It goes with the map.
#[derive(Component)]
pub struct MapSound {
    name: String,
    clip: PcmClip,
    loops: bool,
    tone: Tone,
    position: Vec3,
    part: Option<usize>,
    filter: Option<FilterData>,
    walls: Option<WallData>,
    /// Who plays it at the moment.
    voice: Option<Entity>,
}

fn read_clip(name: &str) -> io::Result<PcmClip> {
    let file = maps_dir().join("sounds").join(format!("{name}.pcm"));
    decode_pcm_chunk(&mut &fs::read(file)?[..], "Invalid sound of a map")
}

/// Reads the clips. This takes a moment and needs nothing of the world.
pub fn prepare(sounds: Vec<SoundData>) -> Vec<MapSound> {
    let mut prepared = Vec::new();
    for sound in sounds {
        match read_clip(&sound.clip) {
            Ok(clip) => prepared.push(MapSound::new(sound, clip)),
            // The map is still good without it.
            Err(error) => warn!("Sound: \"{}\" is not there: {error}", sound.name),
        }
    }
    prepared
}

/// The sounds of a map alone.
fn load(map: u32) -> io::Result<Vec<MapSound>> {
    #[derive(Deserialize)]
    struct Sounds {
        #[serde(default)]
        sounds: Vec<SoundData>,
    }
    let folder = ensure_map_imported(map)?;
    let scene: Sounds = parse(&fs::read_to_string(folder.join("scene.json"))?)?;
    Ok(prepare(scene.sounds))
}

pub fn spawn(commands: &mut Commands, sounds: Vec<MapSound>) {
    for sound in sounds {
        commands.spawn((OfMap, sound));
    }
}

impl MapSound {
    fn new(data: SoundData, clip: PcmClip) -> Self {
        Self {
            name: data.name,
            clip,
            loops: data.loops,
            tone: Tone {
                volume: data.volume,
                pitch: data.pitch,
                reach: data.reach.reach(),
                blend: data.blend,
                doppler: data.doppler,
            },
            position: data.position,
            part: data.part,
            filter: data.filter,
            walls: data.walls,
            voice: None,
        }
    }

    /// Where it is heard, unless its part of the map is not there in this mode.
    fn spot(&self, parts: Option<&Parts>, away: &Query<(), With<Away>>) -> Option<Spot> {
        let Some(part) = self.part else {
            return Some(Spot::At(self.position));
        };
        let piece = parts?.entity(part)?;
        (!away.contains(piece)).then_some(Spot::With(piece, self.position))
    }

    /// `source` is the entity with this.
    fn play(
        &self,
        source: Entity,
        spot: Spot,
        commands: &mut Commands,
        tracks: &mut Assets<Track>,
    ) -> Entity {
        debug!("{} begins at {spot:?}", self.name);
        let filter = self.filter.map(FilterData::filter);
        let muffled = Muffled::new(self, filter.as_ref());
        let (mut voice, track) = Voice::new(&self.clip, self.loops, self.tone, spot);
        if self.walls.is_some_and(|walls| walls.starts_silent) {
            voice.tone.volume = 0.0;
        }
        let heard = HeardFrom {
            source,
            part: self.part,
        };
        let track = AudioPlayer(tracks.add(track.through(filter)));
        // Nobody but the map ends what loops.
        let settings = if self.loops {
            PlaybackSettings::ONCE
        } else {
            PlaybackSettings::DESPAWN
        };
        let mut voice = commands.spawn((heard, voice, track, settings));
        if let Some(muffled) = muffled {
            voice.insert(muffled);
        }
        voice.id()
    }
}

/// The voice of a [`MapSound`].
#[derive(Component)]
pub struct HeardFrom {
    source: Entity,
    /// Number of the part of the map that sounds.
    pub part: Option<usize>,
}

/// While the curtain is closed the new scene is not there yet for the player.
fn begin(
    mut commands: Commands,
    fade: Option<Res<FadeState>>,
    parts: Option<Res<Parts>>,
    away: Query<(), With<Away>>,
    mut sources: Query<(Entity, &mut MapSound)>,
    mut tracks: ResMut<Assets<Track>>,
) {
    if fade.is_some_and(|fade| fade.is_closed()) {
        return;
    }
    for (entity, mut source) in &mut sources {
        match (source.voice, source.spot(parts.as_deref(), &away)) {
            (None, Some(spot)) => {
                source.voice = Some(source.play(entity, spot, &mut commands, &mut tracks));
            }
            (Some(voice), None) => {
                hush(&mut commands, voice);
                source.voice = None;
            }
            _ => {}
        }
    }
}

/// The map has gone.
fn end(
    mut commands: Commands,
    voices: Query<(Entity, &HeardFrom), Without<Fading>>,
    sources: Query<(), With<MapSound>>,
) {
    for (voice, heard) in &voices {
        if !sources.contains(heard.source) {
            hush(&mut commands, voice);
        }
    }
}

/// `DiffuseAudio` at work: the music of a film is only heard by those who can see where it comes
/// from.
#[derive(Component)]
struct Muffled {
    behind_walls: f32,
    /// Loudness and edge of the low pass without walls.
    volume: f32,
    highest: f32,
    edge: Edge,
    /// Shares of both that are wanted since the last look for walls. Before the first one it
    /// falls silent.
    wanted: [f32; 2],
    /// Seconds since then.
    pause: f32,
}

impl Muffled {
    fn new(sound: &MapSound, filter: Option<&Filter>) -> Option<Self> {
        let walls = sound.walls?;
        let edge = match filter {
            Some(Filter::LowPass { edge, .. }) => edge.clone(),
            _ => return None,
        };
        Some(Self {
            behind_walls: walls.volume,
            volume: sound.tone.volume,
            highest: edge.get(),
            edge,
            wanted: [0.0; 2],
            pause: 0.0,
        })
    }

    /// Goes on for so many seconds. `is_blocked` is only asked from time to time.
    fn step(&mut self, voice: &mut Voice, seconds: f32, is_blocked: impl Fn() -> Option<bool>) {
        self.pause += seconds;
        if self.pause >= LOOKS_EVERY {
            self.pause %= LOOKS_EVERY;
            self.wanted = match is_blocked() {
                Some(true) => [self.behind_walls, DULLER],
                Some(false) => [1.0; 2],
                None => self.wanted,
            };
        }
        let near = |from: f32, to: f32, speed: f32| from + (to - from) * (speed * seconds).min(1.0);
        let [volume, edge] = self.wanted;
        voice.tone.volume = near(voice.tone.volume, volume * self.volume, VOLUME_SPEED);
        let edge = near(self.edge.get(), edge * self.highest, EDGE_SPEED);
        self.edge.set(edge);
    }
}

fn muffle(
    time: Res<Time>,
    space: SpatialQuery,
    cameras: Query<&GlobalTransform, With<FpsCamera>>,
    mut voices: Query<(&mut Voice, &mut Muffled)>,
) {
    let walls = SpatialQueryFilter::from_mask(MAP_BIT);
    for (mut voice, mut muffled) in &mut voices {
        let Spot::At(source) = voice.spot else {
            continue;
        };
        let is_blocked = || {
            let way = cameras.iter().next()?.translation() - source;
            let Ok((direction, length)) = Dir3::new_and_length(way) else {
                return Some(false);
            };
            let wall = space.cast_ray(source, direction, length, false, &walls);
            Some(wall.is_some())
        };
        muffled.step(&mut voice, time.delta_secs(), is_blocked);
    }
}

/// The sounds of the dorm on their way.
#[derive(Resource)]
struct Order(Option<JoinHandle<io::Result<Vec<MapSound>>>>);

/// Whoever is alone in the dorm has never needed the files of its map before, and to make them
/// takes some seconds.
fn order(mut commands: Commands) {
    commands.insert_resource(Order(Some(thread::spawn(|| load(DORM)))));
}

fn receive(mut commands: Commands, mut order: ResMut<Order>) {
    let Some(finished) = order.0.take_if(|loader| loader.is_finished()) else {
        return;
    };
    match finished.join() {
        Ok(Ok(sounds)) => spawn(&mut commands, sounds),
        Ok(Err(error)) => warn!("Sound: the dorm stays silent: {error}"),
        Err(_) => warn!("Sound: the dorm stays silent"),
    }
}

pub fn install(app: &mut App) {
    app.add_systems(OnEnter(AppMode::Dorm), order)
        .add_systems(OnExit(AppMode::Dorm), |mut commands: Commands| {
            commands.remove_resource::<Order>();
        })
        .add_systems(
            Update,
            (receive.run_if(resource_exists::<Order>), begin, muffle, end).chain(),
        );
    preview::install(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use fps_controller::online::level::Level;
    use rodio::buffer::SamplesBuffer;
    use std::{collections::BTreeMap, time::Duration};

    /// A map with wind, and a part of King of the Hill that hums.
    const SOUNDS: &str = r#"[
        {"name": "Wind", "clip": "", "volume": 0.25, "pitch": 1.0, "loops": true,
         "blend": 0.0, "doppler": 1.0, "reach": {"kind": "falling", "near": 1.0},
         "position": [1, 2, 3], "part": null, "filter": null, "walls": null},
        {"name": "forcefield", "clip": "", "volume": 0.2, "pitch": 1.0, "loops": true,
         "blend": 1.0, "doppler": 1.0, "position": [0, 5, 0], "part": 0,
         "reach": {"kind": "curve", "far": 40.0, "keys": [[0.25, 1.0, 0.0], [1.0, 0.0, 0.0]]},
         "filter": {"kind": "high_pass", "edge": 2000.0, "quality": 1.0}, "walls": null}
    ]"#;
    const LEVEL: &str = r#"{"parts": [
        {"kind": "only_in", "position": [0, 0, 0], "rotation": [0, 0, 0, 1], "mode": 2}
    ]}"#;

    fn sounds(text: &str) -> Vec<MapSound> {
        let sounds: Vec<SoundData> = parse(text).unwrap();
        let clip = || {
            let samples = vec![0.5; 9600];
            PcmClip(SamplesBuffer::new(
                2.try_into().unwrap(),
                48_000.try_into().unwrap(),
                samples,
            ))
        };
        sounds
            .into_iter()
            .map(|sound| MapSound::new(sound, clip()))
            .collect()
    }

    /// What is played at the moment, with its loudness.
    fn heard(app: &mut App) -> Vec<f32> {
        let world = app.world_mut();
        let mut voices = world.query_filtered::<&Voice, (With<HeardFrom>, Without<Fading>)>();
        voices.iter(world).map(|voice| voice.tone.volume).collect()
    }

    #[test]
    fn a_map_is_heard_from_the_open_curtain_to_its_end() {
        let mut app = App::new();
        let frame = Duration::from_secs_f32(1.0 / 60.0);
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
            .init_resource::<GlobalVolume>()
            .insert_resource(FadeState::new(false))
            .add_systems(Update, (begin, end).chain());
        crate::sound::placed::install(&mut app);
        let level = Level::read(LEVEL).unwrap().build(&[]);
        level.spawn(&mut app.world_mut().commands());
        spawn(&mut app.world_mut().commands(), sounds(SOUNDS));
        app.update();
        assert!(heard(&mut app).is_empty(), "the curtain is closed");

        app.insert_resource(FadeState::new(true));
        let part = app.world().resource::<Parts>().entity(0).unwrap();
        app.world_mut().entity_mut(part).insert(Away);
        app.update();
        app.update();
        assert_eq!(heard(&mut app), [0.25]);
        app.world_mut().entity_mut(part).remove::<Away>();
        app.update();
        app.update();
        assert_eq!(heard(&mut app), [0.25, 0.2], "each of them once");
        app.world_mut().entity_mut(part).insert(Away);
        app.update();
        assert_eq!(heard(&mut app), [0.25]);

        let world = app.world_mut();
        let mut of_map = world.query_filtered::<Entity, With<OfMap>>();
        for entity in of_map.iter(world).collect::<Vec<_>>() {
            world.despawn(entity);
        }
        for _ in 0..10 {
            app.update();
        }
        let world = app.world_mut();
        assert_eq!(world.query::<&Voice>().iter(world).count(), 0);
    }

    #[test]
    fn the_music_of_a_film_stays_behind_walls() {
        let text = SOUNDS.replace(
            r#""filter": null, "walls": null"#,
            r#""filter": {"kind": "low_pass",
                "edge": 22000.0, "quality": 1.0},
                "walls": {"starts_silent": true, "volume": 0.0}"#,
        );
        let film = &sounds(&text)[0];
        let filter = film.filter.map(FilterData::filter);
        let mut muffled = Muffled::new(film, filter.as_ref()).unwrap();
        let (mut voice, _) = Voice::new(&film.clip, true, film.tone, Spot::At(film.position));
        voice.tone.volume = 0.0;
        let mut wait = |seconds: f32, is_blocked| {
            for _ in 0..(60.0 * seconds) as usize {
                muffled.step(&mut voice, 1.0 / 60.0, || Some(is_blocked));
            }
            [voice.tone.volume, muffled.edge.get()]
        };
        assert_eq!(wait(0.05, false)[0], 0.0, "nobody has looked yet");
        let [volume, edge] = wait(3.0, false);
        assert!(
            (volume - 0.25).abs() < 1e-3 && edge > 21_900.0,
            "{volume}, {edge}"
        );
        let [volume, edge] = wait(3.0, true);
        assert!(
            volume < 1e-3 && (edge / 1980.0 - 1.0).abs() < 0.01,
            "{volume}, {edge}"
        );
    }

    /// Clips of the maps that bring them along, with the loudness and the greatest distance of
    /// those that have a place.
    #[test]
    #[ignore = "requires locally imported Steam files"]
    fn maps_have_the_sounds_of_the_original() {
        let radio = |far: f32| ("crabtheme1", 0.65, Some(far));
        let everywhere = |name, volume| (name, volume, None);
        let expected = BTreeMap::from([
            (2, vec![everywhere("Lobby", 0.35), radio(10.0)]),
            (3, vec![("StatueSounds", 0.4, Some(500.0)), radio(10.0)]),
            (4, vec![("StatueSounds", 0.4, Some(500.0))]),
            (5, vec![everywhere("Room", 0.05)]),
            (6, vec![everywhere("Wind", 0.35), everywhere("water", 0.35)]),
            (
                7,
                vec![
                    everywhere("City", 0.35),
                    everywhere("Karlsonvibe", 0.35),
                    radio(10.0),
                ],
            ),
            (12, vec![everywhere("City", 0.35), radio(6.0)]),
            (
                18,
                vec![
                    everywhere("Seagulls", 0.15),
                    everywhere("Wind", 0.35),
                    everywhere("water", 0.35),
                ],
            ),
            (24, vec![everywhere("City", 0.35), radio(5.0)]),
            (
                25,
                vec![
                    everywhere("Train", 0.7),
                    everywhere("Wind", 0.5),
                    everywhere("traintracks", 0.6),
                ],
            ),
            (
                59,
                vec![
                    everywhere("City", 0.35),
                    radio(6.25),
                    ("forcefield", 0.2, Some(40.0)),
                ],
            ),
            (
                62,
                vec![
                    everywhere("Lava", 0.55),
                    everywhere("Wind", 0.25),
                    radio(10.0),
                ],
            ),
        ]);
        for (map, expected) in expected {
            let mut sounds = load(map).unwrap();
            sounds.sort_by(|a, b| a.name.cmp(&b.name));
            let mut expected = expected;
            expected.sort_by(|a, b| a.0.cmp(b.0));
            assert_eq!(sounds.len(), expected.len(), "map {map}");
            for (sound, (name, volume, far)) in sounds.iter().zip(expected) {
                assert_eq!(sound.name, name, "map {map}");
                assert!(
                    (sound.tone.volume - volume).abs() < 1e-6,
                    "map {map}: {name}"
                );
                assert!(sound.loops && sound.tone.pitch == 1.0, "map {map}: {name}");
                assert_eq!(sound.tone.blend > 0.0, far.is_some(), "map {map}: {name}");
                if let (Some(far), Reach::Curve { far: is, .. }) = (far, sound.tone.reach) {
                    assert!((far - is).abs() < 1e-6, "map {map}: {name}, {is} m");
                }
                let is_radio = name == "crabtheme1";
                let has_high_pass = matches!(sound.filter, Some(FilterData::HighPass { .. }));
                assert_eq!(is_radio, has_high_pass, "map {map}: {name}");
            }
        }
    }
}
