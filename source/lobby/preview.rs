//! A tour through online play that nobody has to steer (`--lobby-preview`). It visits the
//! lobby of [`demo`](super::demo) and writes pictures to `target/lobby-*.png`.

use super::{
    Panel,
    art::Art,
    chat, demo,
    field::Typing,
    hosting::Hosting,
    journey::{self, Travel},
    notice::Notices,
    pause::Pause,
};
use crate::AppMode;
use avian3d::prelude::{LinearVelocity, Position};
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use fps_controller::{
    controller::FpsLook,
    net::{
        convert::vector,
        items::{HeldItem, SNOWBALL},
        packet::ModeState,
        tables::ModeKind,
    },
    online::{
        Online,
        combat::CombatCue,
        others::OtherPlayer,
        things::{Reach, Target, Usable},
        view::View,
    },
    settings::GameSettings,
};
use std::{fs, path::PathBuf};

/// Nothing in the tour takes longer than this, in seconds.
const LONGEST_WAIT: f32 = 150.0;

enum Step {
    Do(fn(&mut World)),
    Wait(f32),
    /// Goes on as soon as this is true.
    Until(&'static str, fn(&World) -> bool),
    /// Looks at the nearest guest for so many seconds.
    Watch(f32),
    Picture(&'static str),
}

use Step::{Do, Picture, Until, Wait, Watch};

const TOUR: &[Step] = &[
    Wait(1.0),
    Do(|world| open(world, Panel::Browser)),
    Until("the pictures", |world| {
        world.resource::<Art>().picture("tick").is_some()
    }),
    Wait(1.0),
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
    Do(|world| {
        open(world, Panel::Closed);
        world.write_message(Travel::Join {
            lobby: demo::LOBBY,
            agreed: false,
        });
    }),
    Until("the loading screen", |world| {
        *world.resource::<State<AppMode>>().get() == AppMode::Loading
    }),
    Wait(0.7),
    Picture("loading"),
    Until("the dorm", in_scene),
    // The shaders need a few seconds after the first picture.
    Wait(12.0),
    Picture("dorm"),
    Do(visit),
    Watch(1.0),
    Picture("guests"),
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
    Do(press_ready),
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
    Wait(1.5),
    Picture("round"),
    Do(visit),
    Watch(1.0),
    Picture("round-guests"),
    Do(visit_thing),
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
    Until("the end of the round", |world| {
        let round = world.get_resource::<Online>().and_then(Online::round);
        round.is_some_and(|round| round.phase() == ModeState::Ended)
    }),
    Wait(1.5),
    Picture("round-over"),
];

fn open(world: &mut World, panel: Panel) {
    world.resource_mut::<NextState<Panel>>().set(panel);
}

fn in_scene(world: &World) -> bool {
    world.get_resource::<Online>().is_some_and(Online::in_scene)
}

fn mode(world: &World) -> Option<ModeKind> {
    let online = world.get_resource::<Online>()?;
    Some(online.round()?.mode.kind)
}

fn press_ready(world: &mut World) {
    if let Some(mut online) = world.get_resource_mut::<Online>() {
        online.act(|client, link| client.interact(link, demo::READY_BUTTON));
    }
}

/// Puts this player near somebody else, if possible near one with a role or an item.
fn visit(world: &mut World) {
    const DISTANCE: f32 = 3.5;
    let mut others = world.query::<(&OtherPlayer, &Transform)>();
    let round = world.get_resource::<Online>().and_then(Online::round);
    let interest = |id| {
        let has_role = round.is_some_and(|round| round.facts().marked.contains(&id));
        let player = round.and_then(|round| round.player(id));
        let has_item = player.is_some_and(|player| player.item.is_some());
        (has_role, has_item)
    };
    let guest = others.iter(world).max_by_key(|(id, _)| interest(id.0));
    let Some(goal) = guest.map(|(_, place)| place.translation) else {
        return;
    };
    let mut own = world.query::<(&mut Position, &mut LinearVelocity, &FpsLook)>();
    for (mut place, mut velocity, _) in own.iter_mut(world) {
        let way = (goal - place.0).with_y(0.0).normalize_or(Vec3::NEG_Z);
        place.0 = goal - way * DISTANCE;
        velocity.0 = Vec3::ZERO;
    }
}

/// Puts this player in front of the nearest thing that can be used, and looks at it.
fn visit_thing(world: &mut World) {
    const DISTANCE: f32 = 2.2;
    const STANDING: f32 = 1.9;
    let mut own = world.query_filtered::<&Transform, With<FpsLook>>();
    let Some(here) = own.iter(world).next().map(|place| place.translation) else {
        return;
    };
    let mut things = world.query_filtered::<&GlobalTransform, With<Usable>>();
    let things = things.iter(world).map(GlobalTransform::translation);
    let nearest = things.min_by(|a, b| a.distance(here).total_cmp(&b.distance(here)));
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

/// Turns the view to the nearest guest.
fn watch(world: &mut World) {
    let mut others = world.query_filtered::<&Transform, With<OtherPlayer>>();
    let others: Vec<Vec3> = others.iter(world).map(|place| place.translation).collect();
    let mut own = world.query::<(&Transform, &mut FpsLook)>();
    for (place, mut look) in own.iter_mut(world) {
        let ways = others.iter().map(|other| other - place.translation);
        if let Some(way) = ways.min_by(|a, b| a.length().total_cmp(&b.length())) {
            look.yaw = (-way.x).atan2(-way.z).to_degrees();
            look.pitch = way.y.atan2(way.xz().length()).to_degrees() - 5.0;
        }
    }
}

fn hold(world: &mut World, key: KeyCode, is_held: bool) {
    let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
    if is_held {
        keys.press(key);
    } else {
        keys.release(key);
    }
}

fn file(name: &str) -> PathBuf {
    PathBuf::from(format!("target/lobby-{name}.png"))
}

#[derive(Default)]
struct Tour {
    step: usize,
    /// Seconds in this step.
    waited: f32,
    is_taken: bool,
}

fn tour(world: &mut World, mut tour: Local<Tour>) {
    tour.waited += world.resource::<Time<Real>>().delta_secs();
    let Some(step) = TOUR.get(tour.step) else {
        world.write_message(AppExit::Success);
        return;
    };
    let is_done = match step {
        Do(action) => {
            action(world);
            true
        }
        Wait(seconds) => tour.waited >= *seconds,
        Watch(seconds) => {
            watch(world);
            tour.waited >= *seconds
        }
        Until(what, happens) => {
            let is_over = tour.waited > LONGEST_WAIT;
            if is_over {
                error!("The tour has waited too long for {what}");
                world.write_message(AppExit::error());
            }
            is_over || happens(world)
        }
        Picture(name) => {
            let file = file(name);
            if !tour.is_taken {
                tour.is_taken = true;
                let _ = fs::remove_file(&file);
                world
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(file));
                false
            } else {
                file.exists() || tour.waited > 5.0
            }
        }
    };
    if is_done {
        *tour = Tour {
            step: tour.step + 1,
            ..default()
        };
    }
}

/// Nobody listens to an automatic run.
fn be_quiet(mut settings: ResMut<GameSettings>) {
    settings.volume = 0;
}

pub fn install(app: &mut App) {
    app.add_systems(Startup, be_quiet).add_systems(Update, tour);
}
