//! The end of a game (`level55`). Three far cameras show the winner in the dark, each with a
//! lamp of its own, and then the winner dances in the sun, over the name and the prize
//! (`WinManager`, `CameraController`). Only the host ends it, by sending the next map.
//!
//! All places, directions and turns in this file are in the original's axes.

use super::{
    effects::{CHEERS, LIGHTS, Music, Sparks, Speaker, WIN_MUSIC},
    figures::{Dancer, Fx, Workshop},
    hud::{approach, from_middle},
    is_online,
    kit::{covering, rgb, spawn_shade},
};
use crate::{
    AppMode,
    map::scene::{self, LoadedMap, MapAssets},
    sound::placed::Spot,
    ui::{
        caption::{Caption, Face},
        fade::FadeState,
    },
};
use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    picking::Pickable,
    post_process::dof::{DepthOfField, DepthOfFieldMode},
    prelude::*,
};
use fps_controller::{
    net::{
        client::News,
        convert::{look_along, rotation, vector},
        outfit::Worn,
        round::Effect,
    },
    online::{Online, OnlineNews, level::OfMap},
    settings::{GameSettings, ManagedGraphicsCamera},
    shake::{ShakePreset, Shaker},
};
use std::{
    f32::consts::PI,
    io,
    thread::{self, JoinHandle},
};

/// The scene in which it happens.
pub const PLAYGROUND: u32 = 55;
/// As the round's display: below the chat.
const LAYER: i32 = 5;

/// Where the winner stands, looking along -z, and about where the breast is.
const STAND: Vec3 = Vec3::new(0.5, -2.211, -0.5);
const BREAST: Vec3 = Vec3::new(0.5, -1.8, -0.5);

/// One of the first three cameras.
struct Shot {
    place: Vec3,
    turn: Quat,
    /// Degrees between the upper and the lower edge of the picture.
    fov: f32,
    lamp: Lamp,
    /// Pitch of the click with which the lamp goes on.
    pitch: f32,
}

/// A white spot light without shadows.
struct Lamp {
    place: Vec3,
    way: Vec3,
    intensity: f32,
    range: f32,
    /// Degrees between its edges.
    angle: f32,
}

const SHOTS: [Shot; 3] = [
    Shot {
        place: Vec3::new(7.0, -2.3, -13.0),
        turn: Quat::from_xyzw(-0.03079, -0.23774, -0.00578, 0.97082),
        fov: 5.5,
        lamp: Lamp {
            place: Vec3::new(3.0, 5.0, -7.0),
            way: Vec3::new(-0.25909, -0.69617, 0.66949),
            intensity: 0.5,
            range: 60.88,
            angle: 10.35,
        },
        pitch: 1.0,
    },
    Shot {
        place: Vec3::new(-12.0, -3.0, 12.0),
        turn: Quat::from_xyzw(-0.01749, 0.92274, 0.01138, 0.38486),
        fov: 5.5,
        lamp: Lamp {
            place: Vec3::new(-1.0, 8.0, 9.0),
            way: Vec3::new(0.10316, -0.73538, -0.66976),
            intensity: 0.75,
            range: 60.88,
            angle: 11.36,
        },
        pitch: 0.96,
    },
    Shot {
        place: Vec3::new(-10.0, -4.0, -9.0),
        turn: Quat::from_xyzw(-0.10918, 0.42919, 0.06311, 0.89437),
        fov: 2.5,
        lamp: Lamp {
            place: Vec3::new(-4.0, 8.0, -8.0),
            way: Vec3::new(0.35387, -0.70548, 0.61406),
            intensity: 0.75,
            range: 320.4,
            angle: 13.3,
        },
        pitch: 0.99,
    },
];

/// The last camera looks along +z and draws back from the winner (`CameraMove.Update`
/// `0x147B850`, `ChangeFov.Update` `0x1251B50`).
const NEAR_PLACE: Vec3 = Vec3::new(0.5, -1.0, -13.0);
const NEAR_FOV: f32 = 1.5;
const FAR_PLACE: Vec3 = Vec3::new(0.58, -2.3, -15.3);
const FAR_FOV: f32 = 28.0;
const PLACE_RATE: f32 = 1.0;
const FOV_RATE: f32 = 4.0;

/// Way and colour of the sun that shines on the dance.
const SUN: Vec3 = Vec3::new(-0.32139, -0.76604, 0.55667);
const SUN_COLOR: Color = Color::srgb(1.0, 0.957, 0.839);
/// The sun has intensity 0.75 and the ambient light is 0.5 grey, both as they are written on
/// the screen: `0.5 + 0.75 * n`. These two (lux and nits) come closest to it in linear light.
const SUNLIGHT: f32 = 3653.0;
const AMBIENT: f32 = 217.6;
/// Lux that show a white face as white.
const WHITE: f32 = 3135.6;
const SKY: Color = Color::srgb(0.192157, 0.301961, 0.474510);

/// The emitters of the two particle systems. That of the money follows the camera in the
/// original, which moves it by 1.3 m (`FollowPlayerCamera.Update` `0x17F8DA0`).
const SNOW: Vec3 = Vec3::new(0.5, 8.0, -4.0);
const MONEY: Vec3 = Vec3::new(0.58, 7.7, -15.3);

/// Seconds in which the music begins (`CameraController.NextCamera` `0x14063C0`) and ends.
const MUSIC_STARTS: f32 = 0.15;
const MUSIC_ENDS: f32 = 2.0;

const GOLD: Color = rgb(0xFFE066);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Cue {
    /// It has been snowing for a while.
    Snow,
    /// The picture comes from one of the [`SHOTS`].
    Cut(usize),
    /// Its lamp goes on (`EnableAudio.Awake` `0x124F630`).
    Lamp(usize),
    Dance,
}

/// What happens after how many seconds (`CameraController.Start` `0x1402CF0`).
static SCRIPT: [(f32, Cue); 8] = [
    (0.0, Cue::Snow),
    (0.0, Cue::Cut(0)),
    (0.2, Cue::Lamp(0)),
    (1.0, Cue::Cut(1)),
    (1.2, Cue::Lamp(1)),
    (2.0, Cue::Cut(2)),
    (2.2, Cue::Lamp(2)),
    (3.0, Cue::Dance),
];

/// How far the [`SCRIPT`] has been played.
#[derive(Default)]
struct Progress {
    seconds: f32,
    given: usize,
}

impl Progress {
    /// The cues of the next so many seconds. The first ones wait for the curtain, because nobody
    /// would see most of the first shot behind it.
    fn step(&mut self, seconds: f32, is_closed: bool) -> &'static [(f32, Cue)] {
        if is_closed && self.given == 0 {
            return &[];
        }
        self.seconds += seconds;
        let due = SCRIPT.partition_point(|(time, _)| *time <= self.seconds);
        let cues = &SCRIPT[self.given..due];
        self.given = due;
        cues
    }
}

/// The honours for a winner, from the news about them until the lobby moves on.
#[derive(Resource)]
pub struct Ceremony {
    name: String,
    prize: u64,
    /// What the winner is known to wear.
    outfit: Option<Vec<Worn>>,
    loader: Option<JoinHandle<io::Result<LoadedMap>>>,
    /// Begins when everything stands.
    progress: Option<Progress>,
    /// The lamp that burns, and its sound.
    lamp: Vec<Entity>,
}

impl Ceremony {
    /// The curtain is open.
    #[cfg(test)]
    pub fn begun() -> Self {
        Self {
            name: String::new(),
            prize: 0,
            outfit: None,
            loader: None,
            progress: Some(Progress {
                seconds: 1.0,
                given: 0,
            }),
            lamp: Vec::new(),
        }
    }

    /// Seconds since the first picture.
    pub fn seconds(&self) -> Option<f32> {
        self.progress.as_ref().map(|progress| progress.seconds)
    }
}

/// The camera. The original has four of them.
#[derive(Component)]
struct Eye {
    place: Vec3,
    turn: Quat,
    fov: f32,
    /// Only the last one moves, and it is never still (`LobbyCamera.Awake` `0xBCF990`).
    shaker: Option<Shaker>,
}

impl Eye {
    fn of(shot: &Shot) -> Self {
        Self {
            place: shot.place,
            turn: shot.turn,
            fov: shot.fov,
            shaker: None,
        }
    }

    /// Sees everything that will be in the picture later, so that the graphics card gets it ready
    /// behind the curtain.
    fn far() -> Self {
        Self {
            place: FAR_PLACE,
            turn: Quat::IDENTITY,
            fov: FAR_FOV,
            shaker: None,
        }
    }

    fn last() -> Self {
        let mut shaker = Shaker::default();
        shaker.shake(ShakePreset::MENU);
        Self {
            place: NEAR_PLACE,
            turn: Quat::IDENTITY,
            fov: NEAR_FOV,
            shaker: Some(shaker),
        }
    }
}

/// The round is only known until the scene changes.
fn hear(
    mut commands: Commands,
    mode: Res<State<AppMode>>,
    online: Res<Online>,
    ceremony: Option<ResMut<Ceremony>>,
    mut news: MessageReader<OnlineNews>,
) {
    let winners = news.read().filter_map(|OnlineNews(item)| match item {
        News::Round(Effect::Winner { winner, prize }) => Some((*winner, *prize)),
        _ => None,
    });
    let Some((winner, prize)) = winners.last() else {
        return;
    };
    if *mode.get() == AppMode::WinScreen {
        return;
    }
    // A loader cannot be stopped, and a changed host may name winners all the time.
    let loader = ceremony.and_then(|mut ceremony| ceremony.loader.take());
    let loader = loader.unwrap_or_else(|| thread::spawn(|| scene::load(PLAYGROUND, |_| ())));
    commands.insert_resource(Ceremony {
        name: online.link().name(winner),
        prize,
        outfit: online.client().outfit(winner).map(<[Worn]>::to_vec),
        loader: Some(loader),
        progress: None,
        lamp: Vec::new(),
    });
}

fn spawn_eye(mut commands: Commands) {
    commands.spawn((
        DespawnOnExit(AppMode::WinScreen),
        Eye::far(),
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        Projection::from(PerspectiveProjection {
            near: 0.3,
            far: 1000.0,
            ..default()
        }),
        focus(FAR_FOV),
        // The profile "LobbyPP" has nothing but a depth of field.
        ManagedGraphicsCamera {
            bloom_intensity: 0.0,
            apply_fov: false,
            allow_ao: false,
        },
        Tonemapping::Linear,
        Msaa::Off,
    ));
}

/// The depth of field of "LobbyPP": sharp at 12.8 m, aperture 0.5, focal length 46 mm, which
/// is `f^2 / (H * N) = 0.17633` with Unity's film of 24 mm. Bevy works the focal length out
/// from the angle of the picture.
fn focus(fov: f32) -> DepthOfField {
    const FOCAL_LENGTH: f32 = 0.046;
    const FILM: f32 = 0.024;
    const APERTURE: f32 = 0.5;
    let height = 2.0 * FOCAL_LENGTH * (0.5 * fov.to_radians()).tan();
    DepthOfField {
        mode: DepthOfFieldMode::Gaussian,
        focal_distance: 12.8,
        sensor_height: height,
        aperture_f_stops: FILM * APERTURE / height,
        max_circle_of_confusion_diameter: 18.0,
        max_depth: 50.0,
    }
}

/// Raises the curtain as soon as the playground and the winner are there.
fn begin(
    mut commands: Commands,
    mut ceremony: ResMut<Ceremony>,
    workshop: Res<Workshop>,
    mut assets: MapAssets,
    mut camera: Single<&mut Camera, With<Eye>>,
) {
    let ceremony = &mut *ceremony;
    let is_loading = |loader: &JoinHandle<_>| !loader.is_finished();
    if ceremony.progress.is_some()
        || ceremony.loader.as_ref().is_some_and(is_loading)
        || workshop.is_busy()
    {
        return;
    }
    match ceremony.loader.take().map(JoinHandle::join) {
        Some(Ok(Ok(playground))) => playground.spawn_unlit(&mut commands, &mut assets),
        Some(Ok(Err(error))) => error!("The win screen has no background: {error}"),
        _ => error!("The win screen has no background"),
    }
    if let Some(models) = workshop.models() {
        let place = Transform::from_translation(vector(STAND)).with_rotation(look_along(Vec3::Z));
        let winner = (
            DespawnOnExit(AppMode::WinScreen),
            place,
            Visibility::default(),
        );
        let winner = commands.spawn(winner).id();
        let name = Some(&*ceremony.name);
        let outfit = ceremony.outfit.as_deref();
        let dyes = &mut assets.paints.plain;
        let dancer = Dancer::new(models, &mut commands, dyes, winner, name, outfit);
        commands.entity(winner).insert(dancer);
    }
    camera.clear_color = ClearColorConfig::Custom(SKY);
    commands.insert_resource(ambient(0.0));
    ceremony.progress = Some(Progress::default());
}

fn ambient(brightness: f32) -> GlobalAmbientLight {
    GlobalAmbientLight {
        color: Color::WHITE,
        brightness,
        ..default()
    }
}

fn play(
    mut commands: Commands,
    (time, fade): (Res<Time>, Res<FadeState>),
    mut ceremony: ResMut<Ceremony>,
    mut eye: Single<&mut Eye>,
    mut dancers: Query<&mut Dancer>,
    (mut music, mut speaker, mut sparks): (ResMut<Music>, Speaker, Sparks),
) {
    let ceremony = &mut *ceremony;
    let Some(progress) = &mut ceremony.progress else {
        return;
    };
    for (_, cue) in progress.step(time.delta_secs(), fade.is_closed()) {
        if let Cue::Cut(_) | Cue::Dance = cue {
            for part in ceremony.lamp.drain(..) {
                commands.entity(part).try_despawn();
            }
        }
        match *cue {
            Cue::Snow => {
                sparks.play(Fx::Snow, Spot::At(vector(SNOW)));
            }
            Cue::Cut(shot) => **eye = Eye::of(&SHOTS[shot]),
            Cue::Lamp(shot) => {
                let Shot { lamp, pitch, .. } = &SHOTS[shot];
                ceremony.lamp.push(commands.spawn(lamp.light()).id());
                let sound = speaker.play(LIGHTS.at_pitch(*pitch));
                ceremony.lamp.extend(sound.map(|sound| sound.id()));
            }
            Cue::Dance => {
                **eye = Eye::last();
                for mut dancer in &mut dancers {
                    dancer.start();
                }
                commands.spawn(sun());
                commands.insert_resource(ambient(AMBIENT));
                sparks.play(Fx::Money, Spot::At(vector(MONEY)));
                speaker.play(CHEERS);
                music.begin(WIN_MUSIC, MUSIC_STARTS, &mut speaker);
                spawn_texts(&mut commands, &ceremony.name, ceremony.prize);
            }
        }
    }
}

impl Lamp {
    /// Unity adds `intensity / (1 + 25 * (distance / range)^2)` to a white face that is turned
    /// to the lamp, as it is written on the screen, and `n` times as much to one that is not.
    /// In linear light, all faces together come closest to that with 0.568 of its power 2.2.
    /// Towards the edge Unity dims the light with the picture "Soft", which Bevy comes closest
    /// to between 0.69 and 0.93 of the tangent.
    fn light(&self) -> impl Bundle {
        let distance = self.place.distance(BREAST);
        let strength = self.intensity / (1.0 + 25.0 * (distance / self.range).powi(2));
        let illuminance = 0.568 * WHITE * strength.powf(2.2);
        let edge = (0.5 * self.angle.to_radians()).tan();
        (
            DespawnOnExit(AppMode::WinScreen),
            SpotLight {
                color: Color::WHITE,
                intensity: 4.0 * PI * distance * distance * illuminance,
                range: 4.0 * distance,
                inner_angle: (0.69 * edge).atan(),
                outer_angle: (0.93 * edge).atan(),
                ..default()
            },
            Transform::from_translation(vector(self.place))
                .with_rotation(look_along(vector(self.way))),
        )
    }
}

fn sun() -> impl Bundle {
    (
        DespawnOnExit(AppMode::WinScreen),
        DirectionalLight {
            color: SUN_COLOR,
            illuminance: SUNLIGHT,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_rotation(look_along(vector(SUN))),
    )
}

/// `WinManager.Start` `0x14251E0`.
fn spawn_texts(commands: &mut Commands, name: &str, prize: u64) {
    let name = Caption::new(name, 80.0, GOLD).shadowed().cut(1000.0);
    let prize = Caption::new(format!("Won {}", dollars(prize)), 60.0, Color::WHITE);
    let cheer = Caption::new("pogchamp", 36.0, Color::WHITE);
    let texts = [
        (name, 281.9, 1000.0, 95.9),
        (prize.face(Face::Regular), 366.4, 800.0, 85.6),
        (cheer.face(Face::Italic), 434.4, 800.0, 85.6),
    ];
    let root = (
        DespawnOnExit(AppMode::WinScreen),
        GlobalZIndex(LAYER),
        Pickable::IGNORE,
        covering(),
    );
    commands.spawn(root).with_children(|root| {
        spawn_shade(root, "fade_down", 1.0);
        spawn_shade(root, "vignette", 0.251);
        for (text, top, width, height) in texts {
            let place = Node {
                justify_content: JustifyContent::Center,
                ..from_middle(-0.5 * width, top, width, height)
            };
            root.spawn((Pickable::IGNORE, place, children![text]));
        }
    });
}

/// `{0:c0}` as in the United States.
fn dollars(amount: u64) -> String {
    let digits = amount.to_string();
    let mut text = String::from("$");
    for (place, digit) in digits.char_indices() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

fn look(
    time: Res<Time>,
    settings: Res<GameSettings>,
    mut eyes: Query<(&mut Eye, &mut Transform, &mut Projection, &mut DepthOfField)>,
) {
    let seconds = time.delta_secs();
    for (mut eye, mut place, mut projection, mut blur) in &mut eyes {
        let mut shake = (Vec3::ZERO, Quat::IDENTITY);
        if let Some(shaker) = &mut eye.shaker {
            let moved = shaker.update_bevy(seconds);
            if settings.camera_shake {
                shake = moved;
            }
            let share = (PLACE_RATE * seconds).min(1.0);
            eye.place = eye.place.lerp(FAR_PLACE, share);
            eye.fov = approach(eye.fov, FAR_FOV, FOV_RATE, seconds);
        }
        let turn = rotation(eye.turn).normalize();
        place.translation = vector(eye.place) + turn * shake.0;
        place.rotation = turn * shake.1;
        if let Projection::Perspective(perspective) = &mut *projection {
            perspective.fov = eye.fov.to_radians();
        }
        *blur = focus(eye.fov);
    }
}

fn leave(mut commands: Commands, of_map: Query<Entity, With<OfMap>>, mut music: ResMut<Music>) {
    scene::clear(&mut commands, &of_map);
    commands.remove_resource::<Ceremony>();
    music.fade_out(MUSIC_ENDS);
}

pub fn install(app: &mut App) {
    app.add_systems(OnEnter(AppMode::WinScreen), spawn_eye)
        .add_systems(
            Update,
            (
                hear.run_if(is_online),
                (
                    begin.run_if(resource_exists::<Ceremony>),
                    play.run_if(resource_exists::<Ceremony>),
                    look,
                )
                    .chain()
                    .run_if(in_state(AppMode::WinScreen)),
            ),
        )
        .add_systems(OnExit(AppMode::WinScreen), leave);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cue_comes_once() {
        let mut progress = Progress::default();
        let mut cues = |seconds, is_closed| -> Vec<Cue> {
            let cues = progress.step(seconds, is_closed);
            cues.iter().map(|(_, cue)| *cue).collect()
        };
        // The curtain is still closed.
        assert_eq!(cues(1.5, true), []);
        assert_eq!(cues(1.5, true), []);
        assert_eq!(cues(0.0, false), [Cue::Snow, Cue::Cut(0)]);
        assert_eq!(cues(0.19, false), []);
        assert_eq!(cues(0.02, false), [Cue::Lamp(0)]);
        // The program was busy for a while.
        assert_eq!(cues(1.0, false), [Cue::Cut(1), Cue::Lamp(1)]);
        assert_eq!(cues(1.0, false), [Cue::Cut(2), Cue::Lamp(2)]);
        // It falls again, and until then the show goes on.
        assert_eq!(cues(1.0, true), [Cue::Dance]);
        assert_eq!(cues(20.0, true), []);
    }

    #[test]
    fn every_camera_and_every_lamp_looks_at_the_winner() {
        // Some part of the body is in the middle of what they see: once it is the head.
        let sees = |place: Vec3, way: Vec3, angle: f32| {
            let mut body = (-18..=17).map(|height| STAND + Vec3::Y * 0.1 * height as f32);
            body.any(|part| way.angle_between(part - place) < 0.25 * angle.to_radians())
        };
        for Shot {
            place,
            turn,
            fov,
            lamp,
            ..
        } in &SHOTS
        {
            assert!(sees(*place, *turn * Vec3::Z, *fov), "{place}");
            assert!(sees(lamp.place, lamp.way, lamp.angle), "{}", lamp.place);
        }
    }

    #[test]
    fn the_blur_does_not_depend_on_the_angle() {
        for fov in [1.5, 5.5, 28.0, 60.0] {
            let DepthOfField {
                sensor_height,
                aperture_f_stops,
                ..
            } = focus(fov);
            let focal_length = 0.5 * sensor_height / (0.5 * fov.to_radians()).tan();
            assert!((focal_length - 0.046).abs() < 1e-6);
            let blur = focal_length * focal_length / (sensor_height * aperture_f_stops);
            assert!((blur - 0.17633).abs() < 1e-4, "{blur}");
        }
    }

    #[test]
    fn prizes_are_written_with_commas() {
        let written = [0, 999, 1_000, 500_000, 5_000_000, 12_000_000].map(dollars);
        let expected = [
            "$0",
            "$999",
            "$1,000",
            "$500,000",
            "$5,000,000",
            "$12,000,000",
        ];
        assert_eq!(written, expected);
    }
}
