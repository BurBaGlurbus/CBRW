//! How fluently an automatic run shows its screens. The log tells it when a screen goes. With
//! a crowd (`--demo-crowd <n>`) nothing holds the frames back, so that they show how much time
//! so many players cost.

use super::demo;
use crate::AppMode;
use bevy::prelude::*;
use fps_controller::settings::GameSettings;

/// After a change of the screen, pictures and shaders are prepared for so many seconds. These
/// frames are counted apart.
const START: f32 = 3.0;
/// A frame that takes longer than this many seconds is noticed.
const LATE: f32 = 1.0 / 60.0;
/// The largest limit of the settings stands for no limit at all.
const NO_LIMIT: i32 = 500;

#[derive(Default)]
struct Frames {
    number: u32,
    late: u32,
    seconds: f32,
    slowest: f32,
}

#[derive(Default)]
struct Pace {
    screen: AppMode,
    start: Frames,
    later: Frames,
}

impl Frames {
    fn count(&mut self, seconds: f32) {
        self.number += 1;
        self.late += u32::from(seconds > LATE);
        self.seconds += seconds;
        self.slowest = self.slowest.max(seconds);
    }
}

fn note_pace(time: Res<Time<Real>>, screen: Res<State<AppMode>>, mut pace: Local<Pace>) {
    let screen = *screen.get();
    if screen != pace.screen {
        let Pace { start, later, .. } = &*pace;
        if later.number > 0 {
            info!(
                "{:?} had {:.0} frames per second. {} of {} took longer than 1/60 s, the slowest \
                 {:.0} ms, and {:.0} ms in the first seconds",
                pace.screen,
                later.number as f32 / later.seconds,
                later.late,
                later.number,
                1000.0 * later.slowest,
                1000.0 * start.slowest,
            );
        }
        *pace = Pace {
            screen,
            ..default()
        };
    }
    let Pace { start, later, .. } = &mut *pace;
    let frames = if start.seconds < START { start } else { later };
    frames.count(time.delta_secs());
}

fn lift_limit(mut settings: ResMut<GameSettings>) {
    settings.vsync = 0;
    settings.fps_limit = NO_LIMIT;
}

pub fn install(app: &mut App) {
    app.add_systems(First, note_pace);
    if demo::option("--demo-crowd").is_some() {
        app.add_systems(Startup, lift_limit);
    }
}
