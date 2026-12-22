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
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use fps_controller::{
    net::{packet::ModeState, tables::ModeKind},
    online::{Online, view::View},
};
use std::{fs, path::PathBuf};

/// Nothing in the tour takes longer than this, in seconds.
const LONGEST_WAIT: f32 = 150.0;

enum Step {
    Do(fn(&mut World)),
    Wait(f32),
    /// Goes on as soon as this is true.
    Until(&'static str, fn(&World) -> bool),
    Picture(&'static str),
}

use Step::{Do, Picture, Until, Wait};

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

pub fn install(app: &mut App) {
    app.add_systems(Update, tour);
}
