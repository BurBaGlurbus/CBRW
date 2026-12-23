//! A tour through online play that nobody has to steer (`--lobby-preview`). It visits the
//! lobby of [`demo`](super::demo) and writes pictures to `target/lobby-*.png`. In a round of
//! Crab Fight (`--demo-mode 18`) it shows every attack of the crab. Instead of a round it
//! shows all particle effects with `--demo-effects`, what weapons do with `--demo-weapons`,
//! how players die with `--demo-deaths`, how a game ends with `--demo-winner`, and all that can
//! be worn with `--demo-wardrobe`. With `--demo-sights` it visits every kind of sign and of
//! moving part that the map has, and with `--demo-voices` it listens to the guests first. With
//! `--demo-inventory` it only goes through the page with the player's things.

use super::{
    Panel,
    art::{self, Art},
    chat, demo,
    effects::Sparks,
    field::Typing,
    figures::{Dancer, Dyes, Fx, Workshop},
    hosting::Hosting,
    inventory::{Shelf, samples},
    is_hidden,
    journey::{self, Travel},
    monkey,
    notice::Notices,
    pause::Pause,
    winner::Ceremony,
};
use crate::{AppMode, effect::particles, sound::placed::Spot, ui::caption::Caption};
use avian3d::prelude::{
    LinearVelocity, Position, SpatialQuery, SpatialQueryFilter, XpbdVelocityProjection,
};
use bevy::{
    input::ButtonState,
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use fps_controller::{
    controller::{FpsCamera, FpsLook, MAP_BIT},
    net::{
        client::News,
        convert::{look_along, vector},
        facts,
        items::{BAT, BOMB, DOUBLE_BARREL, HeldItem, KATANA, PISTOL, REVOLVER, SNOWBALL},
        outfit::{Look, Worn},
        packet::{HostPacket, ModeState, PlayerId},
        round::{Effect, NO_KILLER},
        tables::{DORM, ModeKind},
        transport::signed,
        wire::Blob,
    },
    online::{
        Online, OnlineNews,
        combat::CombatCue,
        controls::Pointer,
        level::{PartKind, Parts},
        map::MapFacts,
        modes::crab::{Boss, Motion},
        others::{OtherPlayer, OtherPlayerModel},
        things::{Reach, Target, Usable},
        view::View,
    },
    settings::{GameSettings, InputBind},
};
use std::{f32::consts::TAU, fs, path::PathBuf};

/// Nothing in the tour takes longer than this, in seconds.
const LONGEST_WAIT: f32 = 150.0;
/// The crab has passed a point in its clip for sure.
const LONGEST_CLIP: f32 = 12.0;
/// Saving a picture stops the game for a moment. After so many frames everything runs as usual.
const SETTLING: u32 = 10;
/// Some effects are over after a few frames.
const SLOW_MOTION: f32 = 0.2;

#[derive(Clone, Copy)]
enum Step {
    Do(fn(&mut World)),
    Wait(f32),
    /// Goes on as soon as this is true.
    Until(&'static str, fn(&World) -> bool),
    /// Looks at the nearest guest for so many seconds.
    Watch(f32),
    /// Looks at the body that has fallen over for so many seconds.
    Follow(f32),
    /// Stays face to face with the nearest guest who speaks from now on, and goes along with
    /// them for so many seconds.
    Listen(f32),
    /// Clicks on the picture with this name or on these words.
    Click(&'static str),
    /// Only moves the pointer there.
    Point(&'static str),
    Picture(&'static str),
    /// Stays in the air from now on and looks at the second point. Both are seen from the
    /// place of the crab, or from the start of the map if there is none.
    Sit([f32; 3], [f32; 3]),
    /// Stays in front of a wall from now on and looks at it.
    FaceWall,
    /// Looks so many metres to the right of the place that it is held to look at.
    LookBeside(f32),
    /// Is not held any more. After the sights the player is back where they were before.
    Stand,
    /// Goes on when the crab has come so far in this clip.
    Clip(Motion, f32),
    /// Goes on when the crab has nothing to do.
    Rest,
    /// Takes a picture of each kind of sign and of each kind of part that the map has.
    Sights,
    /// Looks at the map from where the original shows it before a round.
    Overlook,
    /// An effect, the way that it is turned to if its caller chooses that, how many metres
    /// ahead it starts, and the seconds until the picture.
    Show(Fx, Option<Vec3>, f32, f32),
    /// Two rows of figures, each of which wears one of these things.
    Try(Fitting),
}

use Step::{
    Click, Clip, Do, FaceWall, Follow, Listen, LookBeside, Overlook, Picture, Point, Rest, Show,
    Sights, Sit, Stand, Try, Until, Wait, Watch,
};

/// The first three of a [`Show`].
type Exhibit = (Fx, Option<Vec3>, f32);

/// The name of a picture, the first and the last number of the things on it, the tags that they
/// have by turns, and whether they are seen from behind.
type Fitting = (&'static str, i32, i32, &'static [&'static str], bool);

/// Everything up to the first look at the guests in the dorm.
const ARRIVAL: &[Step] = &[
    Wait(1.0),
    Do(|world| open(world, Panel::Microphone)),
    Until("the pictures", |world| {
        world.resource::<Art>().picture("tick").is_some()
    }),
    Wait(1.0),
    Picture("microphone"),
    Do(|world| open(world, Panel::Browser)),
    Wait(0.5),
    Picture("browser"),
    Do(|world| {
        let mut notices = world.resource_mut::<Notices>();
        notices.show(journey::ask_about_host(4));
    }),
    Wait(0.5),
    Picture("question"),
    Do(|world| {
        world.resource_mut::<Notices>().close();
        open(world, Panel::Hosting);
    }),
    Wait(0.5),
    Picture("hosting"),
    Do(|world| world.resource_mut::<Hosting>().show_maps()),
    Wait(0.5),
    Picture("hosting-maps"),
    Do(|world| world.resource_mut::<Hosting>().show_practice()),
    Wait(0.5),
    Picture("hosting-practice"),
    Do(|world| open(world, Panel::Browser)),
    Wait(0.5),
    Do(|world| {
        world.write_message(Travel::Join {
            lobby: demo::LOBBY,
            agreed: false,
        });
    }),
    Until("the loading screen", |world| is_in(world, AppMode::Loading)),
    Wait(1.5),
    Picture("loading"),
    Until("the dorm", in_scene),
    // The shaders need a few seconds after the first picture.
    Wait(12.0),
    Picture("dorm"),
    Do(visit),
    Watch(1.0),
    Picture("guests"),
];

/// Everything from there to the start of the first round.
const DEPARTURE: &[Step] = &[
    Do(|world| chat::draft(world, "hello everybody")),
    Wait(0.5),
    Picture("chat"),
    Do(|world| world.resource_mut::<Typing>().0 = None),
    Do(|world| *world.resource_mut::<Pause>() = Pause::Menu),
    Wait(0.5),
    Picture("pause"),
    Do(|world| *world.resource_mut::<Pause>() = Pause::Friends),
    Wait(0.5),
    Picture("pause-friends"),
    Do(|world| *world.resource_mut::<Pause>() = Pause::Closed),
    Do(|world| hold(world, KeyCode::Tab, true)),
    Wait(0.5),
    Picture("players"),
    Do(|world| hold(world, KeyCode::Tab, false)),
    Do(|world| visit_usable(world, Some(demo::READY_BUTTON))),
    Wait(0.5),
    Picture("button"),
    Do(press_ready),
    Wait(0.1),
    Picture("button-pressed"),
    Until("the first round", |world| {
        in_scene(world) && mode(world).is_some_and(|mode| mode != ModeKind::Waiting)
    }),
    Until("the flight over the map", |world| {
        matches!(world.resource::<View>(), View::Overview { .. })
    }),
    Wait(5.0),
    Picture("introduction"),
    Until("the end of the freeze", |world| {
        let round = world.get_resource::<Online>().and_then(Online::round);
        round.is_some_and(|round| round.phase() == ModeState::Playing)
    }),
];

/// The voice chat: the microphone, a mouth that moves, and the button to mute somebody.
const TALK: &[Step] = &[
    Until("the own voice", |world| {
        world.resource::<Online>().voice().is_on_air()
    }),
    Wait(0.7),
    Picture("voice-own"),
    Until("the end of the own voice", |world| {
        !world.resource::<Online>().voice().is_on_air()
    }),
    Wait(0.7),
    Picture("voice-silent"),
    Until("somebody who speaks", |world| {
        let voice = world.resource::<Online>().voice();
        voice
            .speakers()
            .any(|(player, _)| voice.is_sounding(player))
    }),
    Listen(0.7),
    Picture("voice-mouth-1"),
    Listen(0.05),
    Picture("voice-mouth-2"),
    Listen(0.05),
    Picture("voice-mouth-3"),
    Listen(0.05),
    Picture("voice-mouth-4"),
    Stand,
    Do(|world| hold(world, KeyCode::Tab, true)),
    Wait(0.5),
    Click("more"),
    Wait(0.3),
    Picture("voice-manager"),
    Click("Mute"),
    Wait(0.3),
    Picture("voice-muted"),
    Click("Unmute"),
    Do(|world| hold(world, KeyCode::Tab, false)),
];

/// Slabs, blocks, and platforms come and go while the last pictures are taken.
const SIGHTS: &[Step] = &[
    Wait(1.5),
    Sights,
    Overlook,
    Wait(1.0),
    Picture("above-1"),
    Wait(1.0),
    Picture("above-2"),
    Wait(1.0),
    Picture("above-3"),
    Wait(1.0),
    Picture("above-4"),
    Wait(1.0),
    Picture("above-5"),
    Wait(1.0),
    Picture("above-6"),
    Stand,
];

const ROUND: &[Step] = &[
    Wait(1.5),
    Picture("round"),
    Do(visit),
    Watch(1.0),
    Picture("round-guests"),
    Do(|world| visit_usable(world, None)),
    Wait(0.7),
    Picture("round-thing"),
    Do(take),
    Wait(1.0),
    Picture("round-hand"),
    Do(use_item),
    Wait(0.12),
    Picture("round-use"),
    // The lights of Lights Out go out after ten seconds.
    Wait(8.0),
    Picture("round-later"),
];

const ROUNDS_END: &[Step] = &[
    Until("the end of the round", |world| {
        let round = world.get_resource::<Online>().and_then(Online::round);
        // If nobody is left, the game is over in the same moment.
        round.is_some_and(|round| matches!(round.phase(), ModeState::Ended | ModeState::GameOver))
    }),
    Wait(1.5),
    Picture("round-over"),
];

/// The host stops playing when the crab comes, and says what the tour needs.
const CRAB: &[Step] = &[
    Until("the crab", |world| world.resource::<Boss>().is_there()),
    // It turns to its target.
    Do(|world| {
        let player = world.resource::<Online>().me();
        demo::order([HostPacket::CrabTarget { player }]);
    }),
    Sit([15.0, 4.0, -31.0], [0.0, -1.0, -8.0]),
    Clip(Motion::Spawn, 0.9),
    Picture("crab-comes"),
    Clip(Motion::Spawn, 1.55),
    Picture("crab-lands"),
    Rest,
    Wait(0.5),
    Picture("crab-waits"),
    Do(|_| animate(0)),
    Clip(Motion::Jump, 1.2),
    Picture("crab-jumps"),
    Clip(Motion::Jump, 2.25),
    Picture("crab-jump-ends"),
    Clip(Motion::Jump, 2.8),
    Picture("crab-ring"),
    Rest,
    Do(|_| animate(1)),
    Clip(Motion::Slam, 1.4),
    Picture("crab-aims"),
    Clip(Motion::Slam, 2.15),
    Picture("crab-slams"),
    Rest,
    Do(|_| animate(2)),
    Clip(Motion::Rain, 1.0),
    Do(|world| attack(world, 0, [-6.0, 70.0, -24.0])),
    Wait(0.6),
    Picture("crab-ball"),
    Do(|world| attack(world, 0, [-10.0, 70.0, -20.0])),
    Wait(0.95),
    Picture("crab-ball-bursts"),
    Rest,
    Do(|_| animate(3)),
    Clip(Motion::Spikes, 0.9),
    Picture("crab-digs"),
    Do(|world| attack(world, 1, [-4.0, 0.0, -24.0])),
    Wait(0.7),
    Picture("crab-mark"),
    Wait(0.1),
    Picture("crab-spikes"),
    Rest,
    Do(|_| animate(4)),
    Clip(Motion::JumpDouble, 3.1),
    Picture("crab-lands-again"),
    Rest,
    Do(|_| demo::order([HostPacket::CrabHealth { health: 40.0 }])),
    // It has to turn to the other side.
    Sit([-24.0, 4.0, -20.0], [0.0, -1.0, 0.0]),
    Wait(2.0),
    Picture("crab-turns"),
    Sit([3.0, 2.0, -17.0], [0.0, 3.0, 0.0]),
    Wait(1.2),
    Picture("crab-face"),
    Sit([15.0, 4.0, -31.0], [0.0, -1.0, 0.0]),
    Do(|_| {
        demo::order([HostPacket::CrabHealth { health: 0.0 }]);
        animate(5);
    }),
    Clip(Motion::Death, 1.2),
    Picture("crab-dies"),
    Clip(Motion::Dead, 0.0),
    Wait(1.0),
    Picture("crab-dead"),
];

/// All particle effects of the original: the small ones over the ground, the large ones in
/// the open air.
const GALLERY: &[Step] = &[
    Do(|_| demo::order([])),
    Sit([24.0, -2.0, -50.0], [24.5, -18.0, -80.0]),
    Wait(4.0),
    Show(Fx::SnowballBurst, Some(Vec3::Y), 3.0, 0.15),
    Show(Fx::Muzzle, Some(Vec3::X), 2.5, 0.01),
    Show(Fx::Bullet, Some(Vec3::X), 6.0, 0.02),
    Show(Fx::PaintBullet, Some(Vec3::X), 6.0, 0.02),
    Show(Fx::PlayerHit, Some(Vec3::Y), 3.0, 0.1),
    Show(Fx::MeleeHit, Some(Vec3::Y), 2.0, 0.05),
    Show(Fx::BulletHit, Some(Vec3::Y), 2.0, 0.05),
    Show(Fx::Fuse, None, 2.5, 1.0),
    Show(Fx::Tag, None, 5.0, 0.4),
    Show(Fx::FireBall, Some(Vec3::Y), 3.0, 0.5),
    Sit([24.0, -2.0, -50.0], [34.0, -2.6, -90.0]),
    Wait(0.5),
    Show(Fx::KingZone, None, 14.0, 2.0),
    Show(Fx::PlayerExplosion, None, 8.0, 0.25),
    Show(Fx::GlassBreaks, None, 9.0, 0.3),
    Show(Fx::IceBreaks, None, 9.0, 0.3),
    Show(Fx::RockBreaks, None, 9.0, 0.3),
    Show(Fx::SandPlatformCracks, None, 12.0, 0.6),
    Show(Fx::SandPlatformBreaks, None, 12.0, 0.3),
    Show(Fx::RockPlatformCracks, None, 12.0, 0.6),
    Show(Fx::RockPlatformBreaks, None, 12.0, 0.3),
    Show(Fx::IcePlatformCracks, None, 12.0, 0.6),
    Show(Fx::IcePlatformBreaks, None, 12.0, 0.3),
    Show(Fx::BlockLands, Some(Vec3::Y), 20.0, 0.5),
    Show(Fx::SlabLands, Some(Vec3::Y), 80.0, 0.7),
    Show(Fx::CrabLands, None, 40.0, 0.4),
    Show(Fx::SpikesStart, None, 30.0, 0.4),
    Show(Fx::Spikes, None, 30.0, 0.25),
    Show(Fx::BallBursts, Some(Vec3::Y), 15.0, 0.3),
    Show(Fx::Ring, None, 30.0, 0.5),
];

/// Everything that players can wear.
const FITTING_ROOM: &[Step] = &[
    Do(|_| demo::order([])),
    Sit([24.0, -2.0, -50.0], [34.0, -2.6, -90.0]),
    Wait(4.0),
    Try(("wear-hair", 1, 12, &["color:red"], false)),
    Try(("wear-hair-behind", 1, 12, &["color:red"], true)),
    Try(("wear-hats-1", 200, 212, &["color:red"], false)),
    Try(("wear-hats-2", 213, 224, &["color:red"], false)),
    Try(("wear-hats-brand", 200, 212, &["brand:crab"], false)),
    Try(("wear-faces-1", 400, 410, &["color:red"], false)),
    Try(("wear-faces-2", 411, 420, &["color:red"], false)),
    Try(("wear-shoes", 600, 612, &["color:red"], false)),
    Try(("wear-tops", 800, 801, &[""], false)),
    Try(("wear-backpacks", 900, 903, &["color:red"], true)),
    Try(("wear-colours", 202, 202, &COLOURED, false)),
    Try(("wear-shiny", 202, 202, &SHINY, false)),
];
const COLOURED: [&str; 12] = [
    "color:brown",
    "color:blond",
    "color:gray",
    "color:light blue",
    "color:creme",
    "color:blue",
    "color:green",
    "color:red",
    "color:orange",
    "color:pink",
    "color:black",
    "color:golden",
];
const SHINY: [&str; 12] = [
    "color:brown;shiny:0.5",
    "color:blond;shiny:0.5",
    "color:gray;shiny:0.5",
    "color:light blue;shiny:0.5",
    "color:creme;shiny:0.5",
    "color:blue;shiny:0.5",
    "color:green;shiny:0.1",
    "color:red;shiny:0.5",
    "color:orange;shiny:0.5",
    "color:pink;shiny:0.5",
    "color:black;shiny:0.5",
    "shiny:1",
];

/// Shots and blows at a wall and by somebody else. The demo's host does not mind weapons that
/// are forbidden elsewhere, because it does not play any more.
const ARMOURY: &[Step] = &[
    Do(|_| demo::order([])),
    FaceWall,
    Do(|world| arm(world, PISTOL)),
    Wait(1.5),
    Picture("arms-pistol"),
    Do(|world| slow_down(world, true)),
    Do(click),
    Picture("arms-shot"),
    Do(|world| slow_down(world, false)),
    Wait(1.0),
    Do(|world| arm(world, REVOLVER)),
    LookBeside(0.8),
    Wait(1.5),
    Do(|world| slow_down(world, true)),
    Do(click),
    Picture("arms-paint"),
    Do(|world| slow_down(world, false)),
    Wait(1.0),
    Do(|world| arm(world, KATANA)),
    LookBeside(-0.6),
    Wait(1.5),
    Do(click),
    Wait(0.15),
    Picture("arms-cut"),
    Do(|world| arm(world, BOMB)),
    LookBeside(0.0),
    Wait(2.0),
    Picture("arms-marks"),
    Stand,
    Do(|world| arm(world, PISTOL)),
    Do(|world| visit_guest(world, 0)),
    Watch(1.5),
    Do(click),
    Watch(0.3),
    Picture("arms-number"),
    Do(|_| demo::order([PISTOL, KATANA, BAT, DOUBLE_BARREL].map(drop_weapon))),
    Watch(1.5),
    Picture("arms-dropped"),
    Do(|_| demo::order(GUESTS_WEAPONS.map(show_weapon))),
    Do(|world| visit_guest(world, 0)),
    Watch(1.0),
    Do(|world| guests_shoot(world, 6)),
    Do(|world| slow_down(world, true)),
    Watch(0.05),
    Picture("arms-guest-pistol"),
    Do(|world| visit_guest(world, 1)),
    Do(|world| slow_down(world, false)),
    Watch(1.0),
    Do(|world| guests_shoot(world, 6)),
    Do(|world| slow_down(world, true)),
    Watch(0.05),
    Picture("arms-guest-revolver"),
    Do(|world| visit_guest(world, 2)),
    Do(|world| slow_down(world, false)),
    Watch(1.0),
    Picture("arms-guest-bomb"),
    Do(|world| visit_guest(world, 3)),
    Watch(1.0),
    Do(|world| guests_shoot(world, 1)),
    Watch(0.2),
    Picture("arms-guest-katana"),
];

/// A guest falls over, another one bursts, and then the player dies. All three stand in the list
/// of players then.
const DEATHS: &[Step] = &[
    Do(|_| demo::order([])),
    Do(|world| visit_guest(world, 0)),
    Watch(1.0),
    Do(|world| slow_down(world, true)),
    Do(|world| kill(world, GUESTS_WEAPONS[0].0, GUESTS_WEAPONS[1].0)),
    Wait(0.5),
    Picture("death-hit"),
    Do(|world| slow_down(world, false)),
    Follow(0.4),
    Picture("death-falls"),
    Follow(5.0),
    Picture("death-lies"),
    Do(|world| visit_guest(world, 1)),
    Watch(1.0),
    Do(|world| slow_down(world, true)),
    Do(|world| kill(world, GUESTS_WEAPONS[1].0, NO_KILLER)),
    Wait(0.3),
    Picture("death-bursts"),
    Wait(0.7),
    Picture("death-parts"),
    Do(|world| slow_down(world, false)),
    Wait(2.5),
    Picture("death-remains"),
    Do(|world| visit_guest(world, 2)),
    Watch(1.0),
    Do(|world| kill(world, demo::ME, GUESTS_WEAPONS[2].0)),
    Wait(0.4),
    Picture("death-own"),
    Wait(2.0),
    Picture("death-own-later"),
    Do(|world| hold(world, KeyCode::Tab, true)),
    Wait(0.5),
    Picture("death-list"),
    Do(|world| hold(world, KeyCode::Tab, false)),
];

/// The end of a game with all of its cameras, and the way back into the dorm. Steam gives
/// everybody something, and three of the guests open a crate.
const HONOURS: &[Step] = &[
    Do(|_| {
        demo::order([HostPacket::ShowWinner {
            winner: GUESTS_WEAPONS[0].0,
            prize: 5_000_000,
        }]);
        demo::order(GIFTS.map(give));
    }),
    Until("the first camera", |world| ceremony(world) > 0.6),
    Picture("winner-first"),
    Until("the second camera", |world| ceremony(world) > 1.6),
    Picture("winner-second"),
    Until("the third camera", |world| ceremony(world) > 2.6),
    Picture("winner-third"),
    Until("the dance", |world| ceremony(world) > 3.2),
    Picture("winner-dances"),
    Do(|_| demo::order(CRATES.map(unpack))),
    Until("the whole picture", |world| ceremony(world) > 5.0),
    Picture("winner-later"),
    Do(point_at_gifts),
    Wait(0.2),
    Do(|world| monkey::turn_wheel(world, -20.0)),
    Until("the money", |world| ceremony(world) > 9.0),
    Picture("winner-last"),
    Do(|_| demo::order([HostPacket::LoadMap { map: DORM, mode: 0 }])),
    Until("the loading screen", |world| is_in(world, AppMode::Loading)),
    Wait(2.0),
    Picture("winner-loading"),
    Do(|_| demo::order([HostPacket::EnterGame])),
    Until("the dorm", |world| is_in(world, AppMode::Dorm)),
    Wait(2.0),
    Picture("winner-dorm"),
];

/// The page with the player's things beside the figure of the main menu, and in a lobby. The star
/// stands behind the name of every thing.
const BELONGINGS: &[Step] = &[
    Wait(1.0),
    Do(|world| open(world, Panel::Inventory)),
    Wait(0.5),
    Picture("things-awaited"),
    Until("the pictures", |world| {
        world.resource::<Art>().picture("goods").is_some()
    }),
    Until("the figure", |world| {
        world.resource::<Workshop>().models().is_some()
    }),
    Wait(4.0),
    Picture("things"),
    Click("Hats"),
    Wait(0.5),
    Point("Cowboy\u{e004}"),
    Wait(1.2),
    Picture("things-details"),
    Click("Cowboy\u{e004}"),
    Wait(0.4),
    Picture("things-menu"),
    Click("Equip"),
    Wait(0.6),
    Picture("things-worn"),
    Click("Default"),
    Wait(0.4),
    Picture("things-orders"),
    Click("Rarity"),
    Wait(0.4),
    Picture("things-sorted"),
    // With a colour, a brand and a shine.
    Click("Fisherman\u{e004}"),
    Wait(0.4),
    Click("Inspect"),
    Wait(4.0),
    Picture("things-inspect"),
    // Every button turns it, but the tour lets go of the left one in every frame.
    Do(|world| point_at(world, [900.0, 600.0])),
    Wait(0.1),
    Do(|world| hold_mouse(world, MouseButton::Right, ButtonState::Pressed)),
    Wait(0.1),
    Do(|world| point_at(world, [1060.0, 600.0])),
    Wait(0.1),
    Picture("things-inspect-turning"),
    Do(|world| hold_mouse(world, MouseButton::Right, ButtonState::Released)),
    Wait(3.0),
    Picture("things-inspect-turned"),
    Do(|world| point_at(world, INSPECT_CLOSE)),
    Wait(0.1),
    Do(|world| hold_mouse(world, MouseButton::Left, ButtonState::Pressed)),
    Wait(0.1),
    Do(|world| hold_mouse(world, MouseButton::Left, ButtonState::Released)),
    Wait(0.4),
    Picture("things-inspect-closed"),
    Click("Boxes"),
    Wait(0.3),
    Point("Crab Box 2\u{e004}"),
    Wait(1.2),
    Picture("things-crate"),
    Click("Crab Box 2\u{e004}"),
    Wait(0.4),
    Picture("things-crate-menu"),
    Click("Inspect"),
    Wait(4.0),
    Picture("things-inspect-crate"),
    Do(|world| point_at(world, INSPECT_CLOSE)),
    Wait(0.1),
    Do(|world| hold_mouse(world, MouseButton::Left, ButtonState::Pressed)),
    Wait(0.1),
    Do(|world| hold_mouse(world, MouseButton::Left, ButtonState::Released)),
    Wait(0.4),
    Click("All"),
    Wait(0.4),
    Do(turn_page),
    Wait(0.4),
    Picture("things-page"),
    Click("Item Store"),
    Wait(0.4),
    Picture("things-store"),
    Do(|world| {
        world.resource_mut::<Notices>().close();
        open(world, Panel::Closed);
    }),
    Wait(3.0),
    Picture("things-closed"),
    Do(|world| {
        world.write_message(Travel::Join {
            lobby: demo::LOBBY,
            agreed: false,
        });
    }),
    Until("the dorm", in_scene),
    Wait(10.0),
    Do(|world| *world.resource_mut::<Pause>() = Pause::Menu),
    Wait(0.5),
    Picture("things-pause"),
    Click("Inventory"),
    Wait(0.8),
    Picture("things-lobby"),
    Click("Back"),
    Wait(0.5),
    Point("Cool Backpack\u{e004}"),
    Wait(1.2),
    Picture("things-lobby-details"),
    Click("Cool Backpack\u{e004}"),
    Wait(0.4),
    Picture("things-lobby-menu"),
    Click("Equip"),
    Wait(0.6),
    Picture("things-lobby-worn"),
    // The others see it from now on.
    Click("exit"),
    Wait(0.5),
    Picture("things-lobby-closed"),
    Click("Inventory"),
    Wait(0.5),
    Click("Back"),
    Wait(0.5),
    Click("Cool Backpack\u{e004}"),
    Wait(0.4),
    Click("Inspect"),
    Wait(4.0),
    Picture("things-lobby-inspect"),
    // That closes the page, too.
    Do(|world| escape(world, ButtonState::Pressed)),
    Wait(0.2),
    Do(|world| escape(world, ButtonState::Released)),
    Until("the pause menu", |world| {
        *world.resource::<Pause>() == Pause::Menu
    }),
];

/// The same when Steam does not answer.
const NO_BELONGINGS: &[Step] = &[
    Wait(1.0),
    Do(|world| open(world, Panel::Inventory)),
    Until("the pictures", |world| {
        world.resource::<Art>().picture("goods").is_some()
    }),
    Wait(4.0),
    Picture("things-unknown"),
    Do(|world| {
        world.resource_mut::<Notices>().close();
    }),
    Wait(0.4),
    Picture("things-usual"),
];

/// No other things have numbers like these.
const OWN_OBJECT: i32 = 90_000;
const DROPPED_OBJECT: i32 = 91_000;
/// What the guests of the demo hold in the [`ARMOURY`].
const GUESTS_WEAPONS: [(PlayerId, i32); 4] = [(3, PISTOL), (4, REVOLVER), (5, BOMB), (6, KATANA)];

/// Who gets what at the end, and what is special about it. More than what the list has room for.
type Gift = (PlayerId, i32, &'static str);
const GIFTS: [Gift; 10] = [
    (3, 200, "color:red"),
    (demo::ME, 1000, ""),
    (4, 209, "color:light blue;shiny:0.6;brand:yike"),
    (5, 9, "color:black"),
    (6, 214, "shiny:0.35"),
    (2, 224, ""),
    (3, 415, "color:golden"),
    (4, 606, "color:creme;brand:yike"),
    (5, 1_234_567, "color:red"),
    (6, 607, "color:green;shiny:1.0"),
];

fn give((player, item_definition, tags): Gift) -> HostPacket {
    let pairs = tags.split(';').filter_map(|tag| tag.split_once(':'));
    let pairs = pairs.map(|(name, value)| (name.to_owned(), value.to_owned()));
    HostPacket::PlayerReceivedDrop {
        player,
        item_definition,
        attributes: pairs.collect(),
    }
}

/// What comes out of crates.
const CRATES: [Gift; 3] = [
    (4, 201, "color:red"),
    (6, 210, "color:light blue"),
    (5, 409, "color:golden;shiny:0.5;brand:yike"),
];

fn unpack((player, item, tags): Gift) -> HostPacket {
    HostPacket::SerializedDrop {
        player,
        drop: Blob(signed(player, &[(1000, ""), (item, tags)])),
    }
}

/// Holds the pointer over the list at the right side.
fn point_at_gifts(world: &mut World) {
    point_at(world, [1786.0, 540.0]);
}

/// The cross of the window in which one thing is looked at. That of the page is behind it.
const INSPECT_CLOSE: [f32; 2] = [1427.5, 172.5];

/// Moves the pointer to a place on a screen of 1920x1080 units.
fn point_at(world: &mut World, place: [f32; 2]) {
    let mut windows = world.query::<&Window>();
    let size = windows.iter(world).next().map(Window::size);
    if let Some(size) = size {
        monkey::point_at(world, Vec2::from(place) / Vec2::new(1920.0, 1080.0) * size);
    }
}

fn hold_mouse(world: &mut World, button: MouseButton, state: ButtonState) {
    monkey::hold(world, InputBind::Mouse(button), state);
}

/// Goes to the next page with the player's things.
fn turn_page(world: &mut World) {
    world.resource_mut::<Shelf>().turn(1);
}

fn show_weapon((player, item): (PlayerId, i32)) -> HostPacket {
    HostPacket::PlayerActiveItem { player, item }
}

/// The first guest drops something.
fn drop_weapon(item: i32) -> HostPacket {
    HostPacket::DropItem {
        player: GUESTS_WEAPONS[0].0,
        item,
        object: DROPPED_OBJECT + item,
        ammo: 1,
    }
}

fn steps() -> Vec<Step> {
    let is_given = |option: &str| std::env::args().any(|arg| arg == option);
    if is_given(samples::OPTION) {
        let has_nothing = demo::option(samples::OPTION) == Some(0);
        return if has_nothing {
            NO_BELONGINGS
        } else {
            BELONGINGS
        }
        .into();
    }
    let round: &[&[Step]] = match demo::option("--demo-mode") {
        _ if is_given("--demo-effects") => &[GALLERY],
        _ if is_given("--demo-weapons") => &[ARMOURY],
        _ if is_given("--demo-deaths") => &[DEATHS],
        _ if is_given("--demo-winner") => &[HONOURS],
        _ if is_given("--demo-wardrobe") => &[FITTING_ROOM],
        _ if is_given("--demo-sights") => &[SIGHTS, ROUND],
        mode if mode.is_some() && mode == ModeKind::CrabFight.number() => &[CRAB],
        _ => &[ROUND, ROUNDS_END],
    };
    let talk: &[&[Step]] = if is_given("--demo-voices") {
        &[TALK]
    } else {
        &[]
    };
    [&[ARRIVAL], talk, &[DEPARTURE], round].concat().concat()
}

/// Tells the crab which clip to play.
fn animate(animation: i32) {
    demo::order([HostPacket::CrabAnimation { animation }]);
}

/// Lets the crab send a fire ball (0) or spikes (1) to a place that is seen from it.
fn attack(world: &mut World, attack: i32, place: [f32; 3]) {
    let place = world
        .resource::<Boss>()
        .place()
        .transform_point(place.into());
    let position = vector(place);
    demo::order([HostPacket::CrabAttack { position, attack }]);
}

fn open(world: &mut World, panel: Panel) {
    world.resource_mut::<NextState<Panel>>().set(panel);
}

fn is_in(world: &World, mode: AppMode) -> bool {
    *world.resource::<State<AppMode>>().get() == mode
}

/// Seconds since the win screen has begun.
fn ceremony(world: &World) -> f32 {
    let ceremony = world.get_resource::<Ceremony>();
    ceremony.and_then(Ceremony::seconds).unwrap_or(0.0)
}

fn in_scene(world: &World) -> bool {
    world.get_resource::<Online>().is_some_and(Online::in_scene)
}

fn mode(world: &World) -> Option<ModeKind> {
    let online = world.get_resource::<Online>()?;
    Some(online.round()?.mode.kind)
}

pub(super) fn press_ready(world: &mut World) {
    if let Some(mut online) = world.get_resource_mut::<Online>() {
        online.act(|client, link| client.interact(link, demo::READY_BUTTON));
    }
}

/// Puts this player near somebody else, if possible near one with a role or an item.
pub(super) fn visit(world: &mut World) {
    let mut others = world.query::<(&OtherPlayer, &Transform)>();
    let round = world.get_resource::<Online>().and_then(Online::round);
    let interest = |id| {
        let has_role = round.is_some_and(|round| round.facts().marked.contains(&id));
        let player = round.and_then(|round| round.player(id));
        let is_alive = player.is_some_and(|player| player.alive);
        let has_item = player.is_some_and(|player| player.item.is_some());
        (is_alive, has_role, has_item)
    };
    let guest = others.iter(world).max_by_key(|(id, _)| interest(id.0));
    if let Some(goal) = guest.map(|(_, place)| place.translation) {
        stand_near(world, goal);
    }
}

/// Puts this player near one of the [`GUESTS_WEAPONS`].
fn visit_guest(world: &mut World, guest: usize) {
    let (id, _) = GUESTS_WEAPONS[guest];
    let mut others = world.query::<(&OtherPlayer, &Transform)>();
    let place = others.iter(world).find(|(other, _)| other.0 == id);
    if let Some(goal) = place.map(|(_, place)| place.translation) {
        stand_near(world, goal);
    }
}

fn stand_near(world: &mut World, goal: Vec3) {
    const DISTANCE: f32 = 3.5;
    /// The other one may crouch, or stand lower on a slope.
    const HIGHER: f32 = 1.2;
    let mut own = world.query::<(&mut Position, &mut LinearVelocity, &FpsLook)>();
    for (mut place, mut velocity, _) in own.iter_mut(world) {
        let way = (goal - place.0).with_y(0.0).normalize_or(Vec3::NEG_Z);
        place.0 = goal - way * DISTANCE + HIGHER * Vec3::Y;
        velocity.0 = Vec3::ZERO;
    }
}

/// Puts this player in front of the nearest thing that can be used, or of the one with this
/// number, and looks at it.
pub(super) fn visit_usable(world: &mut World, object: Option<i32>) {
    const DISTANCE: f32 = 2.2;
    const STANDING: f32 = 1.9;
    let mut own = world.query_filtered::<&Transform, With<FpsLook>>();
    let Some(here) = own.iter(world).next().map(|place| place.translation) else {
        return;
    };
    let mut things = world.query::<(&GlobalTransform, &Usable)>();
    let is_wanted = |usable: &Usable| object.is_none_or(|id| usable.0 == Target::Object(id));
    let things = things.iter(world).filter(|(_, usable)| is_wanted(usable));
    let places = things.map(|(place, _)| place.translation());
    let nearest = places.min_by(|a, b| a.distance(here).total_cmp(&b.distance(here)));
    let Some(goal) = nearest else {
        return;
    };
    let way = (goal - here).with_y(0.0).normalize_or(Vec3::NEG_Z);
    let mut own = world.query::<(&mut Position, &mut LinearVelocity, &mut FpsLook)>();
    for (mut place, mut velocity, mut look) in own.iter_mut(world) {
        place.0 = goal - way * DISTANCE + Vec3::Y * STANDING;
        velocity.0 = Vec3::ZERO;
        look.yaw = (-way.x).atan2(-way.z).to_degrees();
        look.pitch = -40.0;
    }
}

fn take(world: &mut World) {
    let Some(Target::Object(object)) = world.resource::<Reach>().target else {
        return;
    };
    if let Some(mut online) = world.get_resource_mut::<Online>() {
        online.act(|client, link| client.interact(link, object));
    }
    let mut looks = world.query::<&mut FpsLook>();
    for mut look in looks.iter_mut(world) {
        look.pitch = 0.0;
    }
}

/// Swings, shoots or throws whatever is in the hand.
fn use_item(world: &mut World) {
    let mut own = world.query::<(&Transform, &FpsLook)>();
    let Some((place, look)) = own.iter(world).next() else {
        return;
    };
    let turn = Quat::from_rotation_y(look.yaw.to_radians());
    let aim = place.translation + turn * Vec3::NEG_Z * 30.0;
    let Some(mut online) = world.get_resource_mut::<Online>() else {
        return;
    };
    let player = online.me();
    let used = online.act(|client, link| client.use_item(link, vector(aim)));
    if let Some(HeldItem { item, .. }) = used.filter(|held| held.item != SNOWBALL) {
        world.write_message(CombatCue::Used { player, item, aim });
    }
}

/// Lets the host take away the last weapon and give another one.
fn arm(world: &mut World, item: i32) {
    let held = world.resource::<Online>().client().hands().held();
    let gone = held.map(|held| HostPacket::ForceRemoveItem {
        object: held.object,
    });
    let object = OWN_OBJECT + item;
    demo::order(gone);
    demo::order([HostPacket::ForceGiveItem { item, object }]);
}

/// Presses the attack button for one frame.
fn click(world: &mut World) {
    world.resource_mut::<Pointer>().0 = true;
    let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
    mouse.press(MouseButton::Left);
}

/// The guests shoot at the ground before this player, a little beside each other.
fn guests_shoot(world: &mut World, times: i32) {
    let mut own = world.query::<(&Transform, &FpsLook)>();
    let Some((place, look)) = own.iter(world).next() else {
        return;
    };
    let turn = Quat::from_rotation_y(look.yaw.to_radians());
    let [ahead, aside] = [turn * Vec3::NEG_Z, turn * Vec3::X];
    for time in 0..times {
        for (guest, (player, item)) in GUESTS_WEAPONS.into_iter().enumerate() {
            let way = ahead * (2.5 + 0.4 * time as f32) + aside * (guest as f32 - 1.5);
            let aim = place.translation + way - Vec3::Y * 1.9;
            demo::order([HostPacket::UseItem {
                player,
                item,
                direction: vector(aim),
                object: 0,
            }]);
        }
    }
}

/// Lets the host say that somebody has died from a blow. A guest falls away from this player.
fn kill(world: &mut World, player: PlayerId, killer: PlayerId) {
    let online = world.resource::<Online>();
    let place = |id| online.body_of(id).map(|body| body.translation);
    let other = if player == demo::ME { killer } else { demo::ME };
    let way = place(player)
        .zip(place(other))
        .map(|(here, there)| there - here);
    let direction = vector(way.unwrap_or(Vec3::Y).normalize_or(Vec3::Y));
    demo::order([HostPacket::PlayerDied {
        player,
        killer,
        direction,
    }]);
}

fn slow_down(world: &mut World, is_slow: bool) {
    let mut time = world.resource_mut::<Time<Virtual>>();
    time.set_relative_speed(if is_slow { SLOW_MOTION } else { 1.0 });
}

/// The place and the middle of the view for a look at the nearest wall that is large enough.
fn find_wall(space: SpatialQuery, own: Query<&Position, With<FpsLook>>) -> Option<(Vec3, Vec3)> {
    const DISTANCE: f32 = 2.2;
    const WAYS: usize = 48;
    let filter = SpatialQueryFilter::from_mask(MAP_BIT);
    let here = own.iter().next()?.0;
    let mut nearest: Option<(f32, Vec3, Vec3)> = None;
    for way in 0..WAYS {
        let way = Quat::from_rotation_y(TAU * way as f32 / WAYS as f32) * Dir3::NEG_Z;
        let hit = |beside: Vec3| space.cast_ray(here + beside, way, 100.0, true, &filter);
        let Some(wall) = hit(Vec3::ZERO) else {
            continue;
        };
        let across = wall.normal.cross(Vec3::Y);
        let corners = [[1.5, 0.8], [-1.5, 0.8], [1.5, -0.8], [-1.5, -0.8]];
        let is_large = corners.into_iter().all(|[side, up]| {
            let corner = hit(across * side + Vec3::Y * up);
            corner.is_some_and(|corner| corner.normal.distance(wall.normal) < 0.01)
        });
        let is_near = nearest.is_none_or(|(distance, ..)| wall.distance < distance);
        if is_large && is_near && wall.normal.y.abs() < 0.1 && wall.distance > DISTANCE {
            let place = here + way * wall.distance;
            nearest = Some((wall.distance, place + wall.normal * DISTANCE, place));
        }
    }
    nearest.map(|(_, place, sight)| (place, sight))
}

/// Something to look at: the name of its picture, a place before it, and its middle.
type Sight = (String, Vec3, Vec3);

/// The first sign and the first part of each kind that this mode has.
fn find_sights(
    facts: Res<MapFacts>,
    parts: Res<Parts>,
    zones: Query<&GlobalTransform>,
) -> Vec<Sight> {
    let mut sights: Vec<Sight> = Vec::new();
    let mut add = |kind: String, place, middle| {
        // Without the numbers behind its name.
        let kind = kind.split([' ', '(', '{']).next().unwrap_or_default();
        let name = format!("sight-{kind}");
        if sights.iter().all(|(known, ..)| *known != name) {
            sights.push((name, place, middle));
        }
    };
    for sign in &facts.signs {
        if sign.part.is_none_or(|part| parts.in_mode(part)) {
            // Large boards are only seen where their text begins. From farther away a wall
            // could be in between.
            let seen = sign.size.min(Vec2::splat(8.0));
            let aside = (sign.anchor * (sign.size - seen)).extend(0.0);
            let middle = sign.center + sign.rotation * aside;
            let away = sign.rotation * Vec3::Z * (1.5 + seen.max_element());
            add(format!("{:?}", sign.kind), middle + away, middle);
        }
    }
    for (index, part) in parts.iter().filter(|(index, _)| parts.in_mode(*index)) {
        let entity = parts
            .entity(index)
            .and_then(|entity| zones.get(entity).ok());
        let Some(middle) = entity.map(GlobalTransform::translation) else {
            continue;
        };
        let distance = match part.kind {
            PartKind::Object { .. } | PartKind::StageButton { .. } => 3.0,
            PartKind::Pane { .. } | PartKind::Tile { .. } => 8.0,
            _ => 25.0,
        };
        // From above, and from the side of the middle of the map.
        let way = (-middle.with_y(0.0)).normalize_or(Vec3::Z) + Vec3::Y * 0.5;
        add(format!("{:?}", part.kind), middle + way * distance, middle);
    }
    sights
}

fn turn_to(look: &mut FpsLook, way: Vec3) {
    look.yaw = (-way.x).atan2(-way.z).to_degrees();
    look.pitch = way.y.atan2(way.xz().length()).to_degrees();
}

/// Turns the view to the nearest guest.
fn watch(world: &mut World) {
    let mut others = world.query_filtered::<&Transform, With<OtherPlayer>>();
    let others: Vec<Vec3> = others.iter(world).map(|place| place.translation).collect();
    let mut own = world.query::<(&Transform, &mut FpsLook)>();
    for (place, mut look) in own.iter_mut(world) {
        let ways = others.iter().map(|other| other - place.translation);
        if let Some(way) = ways.min_by(|a, b| a.length().total_cmp(&b.length())) {
            turn_to(&mut look, way);
            look.pitch -= 5.0;
        }
    }
}

/// Turns the view to the middle of all falling bones.
fn follow(world: &mut World) {
    let mut bones = world.query_filtered::<&Position, With<XpbdVelocityProjection>>();
    let bones: Vec<Vec3> = bones.iter(world).map(|place| place.0).collect();
    let middle = bones.iter().sum::<Vec3>() / bones.len().max(1) as f32;
    let mut own = world.query::<(&Transform, &mut FpsLook)>();
    for (place, mut look) in own.iter_mut(world) {
        turn_to(&mut look, middle - place.translation);
    }
}

/// A place face to face with the nearest guest who speaks, and what one sees from there.
fn before_a_speaker(world: &mut World) -> Option<(Vec3, Vec3)> {
    const DISTANCE: f32 = 1.4;
    /// A face is so much lower than the eyes.
    const DOWN: f32 = 0.1;
    let mut own = world.query_filtered::<&Position, With<FpsLook>>();
    let here = own.iter(world).next()?.0;
    let mut bodies = world.query::<(&OtherPlayer, &GlobalTransform)>();
    let mut figures = world.query::<(&OtherPlayerModel, &GlobalTransform)>();
    let voice = world.resource::<Online>().voice();
    let speakers = bodies.iter(world).filter(|(id, _)| voice.is_sounding(id.0));
    let speakers = speakers.map(|(id, place)| (id.0, place.translation()));
    let (speaker, place) =
        speakers.min_by(|a, b| a.1.distance(here).total_cmp(&b.1.distance(here)))?;
    let mut figures = figures.iter(world);
    let (_, figure) = figures.find(|(id, _)| id.0 == speaker)?;
    let ahead = figure.forward().with_y(0.0).normalize_or(Vec3::NEG_Z);
    let eyes = place + ahead * DISTANCE;
    Some((eyes, eyes - ahead * DISTANCE - Vec3::Y * DOWN))
}

/// The screens of the stage show what the last button did, or whose turn it is.
fn color_screens(world: &mut World, state: facts::ButtonState) {
    let packet = HostPacket::ButtonState {
        state: state.into(),
    };
    world.write_message(OnlineNews(News::Round(Effect::Mode(packet))));
}

/// The middle of the first picture with this name, or of the first text with these words. The
/// pointer does not count the display's pixels.
fn find(world: &mut World, what: &str) -> Option<Vec2> {
    let mut windows = world.query::<&Window>();
    let scale = windows.iter(world).next()?.scale_factor();
    let mut pictures = world.query::<(&art::Picture, &UiGlobalTransform)>();
    let picture = pictures.iter(world).find(|(picture, _)| picture.0 == what);
    if let Some((_, place)) = picture {
        return Some(place.translation / scale);
    }
    let mut texts = world.query::<(&Caption, &UiGlobalTransform)>();
    let is_it = |text: &Caption| text.spans.iter().any(|(words, _)| words == what);
    let text = texts.iter(world).find(|(text, _)| is_it(text));
    text.map(|(_, place)| place.translation / scale)
}

/// A key that is only pressed once has to come from the window.
fn escape(world: &mut World, state: ButtonState) {
    monkey::hold(world, InputBind::Key(KeyCode::Escape), state);
}

fn hold(world: &mut World, key: KeyCode, is_held: bool) {
    let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
    if is_held {
        keys.press(key);
    } else {
        keys.release(key);
    }
}

struct Tour {
    steps: Vec<Step>,
    step: usize,
    /// Seconds in this step, and frames.
    waited: f32,
    frames: u32,
    /// Seconds of an effect that runs.
    shown: Option<f32>,
    is_taken: bool,
    /// Where the player is held, what they look at, and how many metres to the right of it.
    seat: Option<(Vec3, Vec3)>,
    aside: f32,
    /// Where they were before the sights, and what they looked at.
    home: Option<(Vec3, Vec3)>,
    /// What there is still to see, the next one last.
    sights: Option<Vec<Sight>>,
}

impl Default for Tour {
    fn default() -> Self {
        Self {
            steps: steps(),
            step: 0,
            waited: 0.0,
            frames: 0,
            shown: None,
            is_taken: false,
            seat: None,
            aside: 0.0,
            home: None,
            sights: None,
        }
    }
}

impl Tour {
    /// Returns whether the picture is there.
    fn take(&mut self, world: &mut World, name: &str) -> bool {
        let file = PathBuf::from(format!("target/lobby-{name}.png"));
        if self.is_taken {
            return file.exists() || self.waited > 5.0;
        }
        self.is_taken = true;
        let _ = fs::remove_file(&file);
        world
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(file));
        false
    }

    /// Moves the pointer, presses and lets go, with time for the program to notice each of it.
    fn click(&self, world: &mut World, what: &str) -> bool {
        let button = InputBind::Mouse(MouseButton::Left);
        match self.frames {
            1 => match find(world, what) {
                Some(place) => monkey::point_at(world, place),
                None => warn!("There is nothing like {what:?} on the screen"),
            },
            4 => monkey::hold(world, button, ButtonState::Pressed),
            8 => monkey::hold(world, button, ButtonState::Released),
            _ => {}
        }
        self.frames > 10
    }

    /// Remembers where the player was when they went to see the sights.
    fn leave_home(&mut self, world: &mut World) {
        if self.home.is_none() {
            let mut own = world.query::<(&Position, &FpsLook)>();
            self.home = own.iter(world).next().map(|(place, look)| {
                let turn = Quat::from_rotation_y(look.yaw.to_radians());
                (place.0, place.0 + turn * Vec3::NEG_Z)
            });
        }
    }

    /// Returns whether everything has been seen.
    fn see_the_sights(&mut self, world: &mut World) -> bool {
        const LOOK: f32 = 1.2;
        self.leave_home(world);
        let Some(sights) = &self.sights else {
            self.sights = world.run_system_cached(find_sights).ok();
            return self.sights.is_none();
        };
        let Some((name, place, middle)) = sights.last().cloned() else {
            return true;
        };
        self.seat = Some((place, middle));
        let is_colored = name == "sight-TurnColor";
        if is_colored && self.frames == SETTLING {
            color_screens(world, facts::ButtonState::Harmless);
        }
        if self.waited > LOOK && self.frames > SETTLING && self.take(world, &name) {
            if is_colored {
                color_screens(world, facts::ButtonState::Choose);
            }
            self.sights.as_mut().and_then(Vec::pop);
            (self.waited, self.frames) = (0.0, 0);
            self.is_taken = false;
        }
        false
    }

    /// Returns whether the picture of an effect that has begun so many seconds ago is there.
    fn show(&mut self, world: &mut World, exhibit: Exhibit, seconds: f32) -> bool {
        let mut time = world.resource_mut::<Time<Virtual>>();
        let Some(shown) = &mut self.shown else {
            if self.frames > SETTLING {
                self.shown = Some(0.0);
                time.set_relative_speed(SLOW_MOTION);
                let _ = world.run_system_cached_with(start, exhibit);
            }
            return false;
        };
        *shown += time.delta_secs();
        if *shown < seconds || !self.take(world, &format!("fx-{:?}", exhibit.0)) {
            return false;
        }
        let mut time = world.resource_mut::<Time<Virtual>>();
        time.set_relative_speed(1.0);
        let mut shows = world.query_filtered::<Entity, With<particles::Show>>();
        for show in shows.iter(world).collect::<Vec<_>>() {
            world.despawn(show);
        }
        true
    }
}

impl Tour {
    /// Returns whether the picture of these figures is there.
    fn try_on(&mut self, world: &mut World, fitting: Fitting) -> bool {
        const LOOK: f32 = 1.5;
        if self.shown.is_none() {
            self.shown = Some(0.0);
            let _ = world.run_system_cached_with(dress_up, fitting);
        }
        if self.waited < LOOK || self.frames < SETTLING || !self.take(world, fitting.0) {
            return false;
        }
        let mut figures = world.query_filtered::<Entity, With<Mannequin>>();
        for figure in figures.iter(world).collect::<Vec<_>>() {
            world.despawn(figure);
        }
        true
    }
}

/// Starts an effect in front of the camera.
fn start(
    In((fx, way, distance)): In<Exhibit>,
    cameras: Query<&GlobalTransform, With<FpsCamera>>,
    mut sparks: Sparks,
) {
    for camera in &cameras {
        let spot = Spot::At(camera.translation() + camera.forward() * distance);
        match way {
            Some(way) => sparks.play_turned(fx, spot, look_along(way)),
            None => sparks.play(fx, spot),
        };
    }
}

/// A figure of the [`FITTING_ROOM`].
#[derive(Component)]
struct Mannequin;

/// Puts figures before the camera, with the numbers of what they wear over their heads.
fn dress_up(
    In((_, first, last, tags, from_behind)): In<Fitting>,
    mut commands: Commands,
    workshop: Res<Workshop>,
    mut dyes: ResMut<Dyes>,
    cameras: Query<&GlobalTransform, With<FpsCamera>>,
) {
    const ROW: usize = 7;
    const ASIDE: f32 = 2.2;
    const UP: f32 = 4.4;
    const AHEAD: f32 = 11.0;
    let (Some(models), Some(camera)) = (workshop.models(), cameras.iter().next()) else {
        return;
    };
    let kinds = (last - first + 1) as usize;
    let number = kinds.max(tags.len());
    for (figure, tags) in (0..number).zip(tags.iter().cycle()) {
        let item = first + (figure % kinds) as i32;
        let (column, row) = (figure % ROW, figure / ROW);
        let aside = (column as f32 - 0.5 * (ROW - 1) as f32) * ASIDE;
        let up = (0.5 - row as f32) * UP;
        let place = camera.translation()
            + camera.forward() * AHEAD
            + camera.right() * aside
            + camera.up() * up;
        let to_camera = camera.back().with_y(0.0);
        let ahead = if from_behind { -to_camera } else { to_camera };
        let place = Transform::from_translation(place).looking_to(ahead, Vec3::Y);
        let mannequin = commands
            .spawn((Mannequin, place, Visibility::default()))
            .id();
        let outfit = [Worn {
            item,
            look: Look::read(tags),
        }];
        let name = item.to_string();
        let figure = Dancer::new(
            models,
            &mut commands,
            &mut dyes,
            mannequin,
            Some(&name),
            Some(&outfit),
        );
        commands.entity(mannequin).insert(figure);
    }
}

/// Holds the player at a place in the air.
fn sit(world: &mut World, (place, sight): (Vec3, Vec3)) {
    let mut own = world.query::<(&mut Position, &mut LinearVelocity, &mut FpsLook)>();
    for (mut position, mut velocity, mut look) in own.iter_mut(world) {
        position.0 = place;
        velocity.0 = Vec3::ZERO;
        turn_to(&mut look, sight - place);
    }
}

fn tour(world: &mut World, mut tour: Local<Tour>) {
    tour.waited += world.resource::<Time<Real>>().delta_secs();
    tour.frames += 1;
    let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
    mouse.release(MouseButton::Left);
    let Some(&step) = tour.steps.get(tour.step) else {
        world.write_message(AppExit::Success);
        return;
    };
    let is_done = match step {
        Do(action) => {
            action(world);
            true
        }
        Wait(seconds) => tour.waited >= seconds,
        Watch(seconds) => {
            watch(world);
            tour.waited >= seconds
        }
        Follow(seconds) => {
            follow(world);
            tour.waited >= seconds
        }
        Listen(seconds) => {
            tour.seat = before_a_speaker(world).or(tour.seat);
            tour.waited >= seconds
        }
        Click(what) => tour.click(world, what),
        Point(what) => {
            if let Some(place) = find(world, what) {
                monkey::point_at(world, place);
            }
            true
        }
        Until(what, happens) => {
            let is_over = tour.waited > LONGEST_WAIT;
            if is_over {
                error!("The tour has waited too long for {what}");
                world.write_message(AppExit::error());
            }
            is_over || happens(world)
        }
        Picture(name) => tour.take(world, name),
        Sit(place, sight) => {
            let origin = world.resource::<Boss>().place();
            tour.seat = Some((
                origin.transform_point(place.into()),
                origin.transform_point(sight.into()),
            ));
            true
        }
        LookBeside(aside) => {
            tour.aside = aside;
            true
        }
        Stand => {
            tour.seat = None;
            if let Some(home) = tour.home.take() {
                sit(world, home);
            }
            true
        }
        FaceWall => {
            tour.seat = world.run_system_cached(find_wall).ok().flatten();
            if tour.seat.is_none() {
                warn!("There is no wall near the player");
            }
            true
        }
        Clip(motion, seconds) => {
            let (now, next) = world.resource::<Boss>().playing();
            let clips = [Some(now), next.map(|(next, _)| next)];
            let mut clips = clips.into_iter().flatten();
            let is_there = clips.any(|clip| clip.motion == motion && clip.seconds >= seconds);
            is_there || tour.waited > LONGEST_CLIP
        }
        Rest => {
            let (now, next) = world.resource::<Boss>().playing();
            let rests = matches!(now.motion, Motion::Idle | Motion::Rotate) && next.is_none();
            rests || tour.waited > LONGEST_CLIP
        }
        Show(fx, way, distance, seconds) => tour.show(world, (fx, way, distance), seconds),
        Try(fitting) => tour.try_on(world, fitting),
        Sights => tour.see_the_sights(world),
        Overlook => {
            tour.leave_home(world);
            let overview = world.resource::<MapFacts>().overview;
            tour.seat = overview.map(|overview| {
                let ahead = overview.rotation * Vec3::NEG_Z;
                (overview.position, overview.position + ahead)
            });
            true
        }
    };
    if let Some((place, sight)) = tour.seat {
        let right = (sight - place).cross(Vec3::Y).normalize_or_zero();
        sit(world, (place, sight + right * tour.aside));
    }
    if is_done {
        tour.step += 1;
        tour.waited = 0.0;
        tour.frames = 0;
        tour.shown = None;
        tour.is_taken = false;
    }
}

/// The program shows everything by itself and takes pictures of it.
pub fn is_wanted() -> bool {
    std::env::args_os().any(|arg| arg == "--lobby-preview")
}

/// Nobody listens to an automatic run.
fn be_quiet(mut settings: ResMut<GameSettings>) {
    settings.volume = 0;
}

pub fn install(app: &mut App) {
    // A hidden one has no loudspeaker, but its sounds can be recorded.
    app.add_systems(Startup, be_quiet.run_if(|| !is_hidden()))
        .add_systems(Update, tour);
}
