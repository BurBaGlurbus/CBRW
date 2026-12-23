//! How fluently an automatic run shows its screens, and what its frames spend their time on.
//! The log tells it when a screen goes. With a crowd (`--demo-crowd <n>`) nothing holds the
//! frames back, so that they show how much time so many players cost. `--pace <n>` does the same
//! with the screen that the program starts with, and ends it after so many seconds.

use super::demo;
use crate::{AppMode, ui::shaders::Missing};
use bevy::{
    app::MainScheduleOrder,
    diagnostic::DiagnosticsStore,
    ecs::schedule::{InternedScheduleLabel, ScheduleLabel},
    prelude::*,
    render::{Render, RenderApp, RenderSystems, diagnostic::RenderDiagnosticsPlugin},
    window::PresentMode,
};
use fps_controller::settings::GameSettings;
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

/// After a change of the screen, pictures and shaders are prepared for so many seconds. These
/// frames are counted apart.
const START: f32 = 3.0;
/// A frame that takes longer than this many seconds is noticed.
const LATE: f32 = 1.0 / 60.0;
/// The largest limit of the settings stands for no limit at all.
const NO_LIMIT: i32 = 500;
/// Parts of a frame that take fewer milliseconds are not named.
const WORTH_NAMING: f64 = 0.05;
const OPTION: &str = "--pace";

pub fn is_wanted() -> bool {
    demo::option(OPTION).is_some()
}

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
    gap: Gap,
}

/// Pictures in a row that lacked something, because its shaders were not ready.
#[derive(Default)]
struct Gap {
    /// Seconds from the change of the screen to the first of them.
    start: f32,
    seconds: f32,
    shaders: usize,
}

impl Pace {
    /// Those of the first seconds are behind the black curtain, except at the start of a tour,
    /// which has none there.
    fn note_gap(&mut self, seconds: f32, missing: usize) {
        if missing > 0 {
            if self.gap.shaders == 0 {
                self.gap.start = self.start.seconds + self.later.seconds;
            }
            self.gap.seconds += seconds;
            self.gap.shaders = self.gap.shaders.max(missing);
        } else if self.gap.shaders > 0 {
            let gap = std::mem::take(&mut self.gap);
            info!(
                "{:?} lacked {} shaders for {:.0} ms, from {:.1} s on",
                self.screen,
                gap.shaders,
                1000.0 * gap.seconds,
                gap.start,
            );
        }
    }
}

impl Frames {
    fn count(&mut self, seconds: f32) {
        self.number += 1;
        self.late += u32::from(seconds > LATE);
        self.seconds += seconds;
        self.slowest = self.slowest.max(seconds);
    }
}

/// Adds up how long the parts of the frames have taken, on one thread.
#[derive(Resource, Clone)]
struct Meter(Arc<Mutex<Laps>>);

struct Laps {
    parts: Vec<(String, f64)>,
    since: Instant,
    frames: u32,
}

impl Meter {
    fn new(names: impl IntoIterator<Item = String>) -> Self {
        Self(Arc::new(Mutex::new(Laps {
            parts: names.into_iter().map(|name| (name, 0.0)).collect(),
            since: Instant::now(),
            frames: 0,
        })))
    }

    /// This part of the frame ends now, and the next one begins.
    fn end_part(&self, number: usize) {
        let mut laps = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let since = std::mem::replace(&mut laps.since, Instant::now());
        let seconds = (laps.since - since).as_secs_f64();
        laps.parts[number].1 += seconds;
        laps.frames += u32::from(number == 0);
    }

    fn start_anew(&self) {
        let mut laps = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        laps.frames = 0;
        for (_, seconds) in &mut laps.parts {
            *seconds = 0.0;
        }
    }

    /// Milliseconds of each part in an average frame.
    fn describe(&self) -> String {
        let laps = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let frames = f64::from(laps.frames.max(1));
        let parts = laps.parts.iter();
        name_all(parts.map(|(name, seconds)| (name.as_str(), 1000.0 * seconds / frames)))
    }
}

fn name_all<'a>(parts: impl Iterator<Item = (&'a str, f64)>) -> String {
    let worth = parts.filter(|(_, milliseconds)| *milliseconds >= WORTH_NAMING);
    let named = worth.map(|(name, milliseconds)| format!("{name} {milliseconds:.1}"));
    named.collect::<Vec<_>>().join(", ")
}

#[derive(Resource)]
struct RenderMeter(Meter);

/// Runs after one of the schedules of a frame.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct After(usize);

/// Between the schedules of the main thread stand others that only look at the clock.
fn time_the_game(app: &mut App) {
    let mut order = app.world_mut().resource_mut::<MainScheduleOrder>();
    let labels = std::mem::take(&mut order.labels);
    let start: InternedScheduleLabel = After(0).intern();
    let names = labels.iter().map(|label| format!("{label:?}"));
    // Between two frames the picture is handed to the other thread.
    let meter = Meter::new(std::iter::once("between".to_owned()).chain(names));
    let clocks = 0..=labels.len();
    let parts = labels.into_iter().enumerate();
    let timed = parts.flat_map(|(number, label)| [label, After(number + 1).intern()]);
    order.labels = std::iter::once(start).chain(timed).collect();
    for number in clocks {
        let look = move |meter: Res<Meter>| meter.end_part(number);
        app.add_systems(After(number), look);
    }
    app.insert_resource(meter);
}

fn time_the_drawing(app: &mut App) {
    let sets = [
        RenderSystems::ExtractCommands,
        RenderSystems::PrepareAssets,
        RenderSystems::PrepareMeshes,
        RenderSystems::CreateViews,
        RenderSystems::Specialize,
        RenderSystems::PrepareViews,
        RenderSystems::Queue,
        RenderSystems::PhaseSort,
        RenderSystems::Prepare,
        RenderSystems::Render,
        RenderSystems::Cleanup,
    ];
    let names = sets.iter().map(|set| format!("{set:?}"));
    let meter = Meter::new(std::iter::once("waiting".to_owned()).chain(names));
    app.insert_resource(RenderMeter(meter.clone()));
    let Some(drawing) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    drawing.insert_resource(meter);
    let look = |number| move |meter: Res<Meter>| meter.end_part(number);
    drawing.add_systems(Render, look(0).before(sets[0].clone()));
    for (number, set) in sets.iter().enumerate() {
        let clock = look(number + 1).after(set.clone());
        drawing.add_systems(
            Render,
            match sets.get(number + 1) {
                Some(next) => clock.before(next.clone()),
                None => clock,
            },
        );
    }
}

fn note_pace(
    time: Res<Time<Real>>,
    screen: Res<State<AppMode>>,
    mut ends: MessageReader<AppExit>,
    (game, drawing, missing): (Res<Meter>, Res<RenderMeter>, Res<Missing>),
    measurements: Res<DiagnosticsStore>,
    mut pace: Local<Pace>,
) {
    let screen = *screen.get();
    if screen != pace.screen || ends.read().next().is_some() {
        // What was missing until the end is named as well.
        pace.note_gap(0.0, 0);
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
            let card = measurements.iter().filter_map(|measurement| {
                let name = measurement.path().as_str().strip_suffix("/elapsed_gpu")?;
                Some((name.trim_start_matches("render/"), measurement.average()?))
            });
            info!(
                "Milliseconds of a frame. The game: {}. Drawing: {}. The graphics card: {}",
                game.describe(),
                drawing.0.describe(),
                name_all(card),
            );
        }
        *pace = Pace {
            screen,
            ..default()
        };
    }
    pace.note_gap(time.delta_secs(), missing.count());
    let Pace { start, later, .. } = &mut *pace;
    if start.seconds < START {
        start.count(time.delta_secs());
        game.start_anew();
        drawing.0.start_anew();
    } else {
        later.count(time.delta_secs());
    }
}

/// Neither the settings nor the display hold the frames back. The settings of an automatic run
/// do not reach the window.
fn lift_limit(mut settings: ResMut<GameSettings>, mut windows: Query<&mut Window>) {
    settings.fps_limit = NO_LIMIT;
    for mut window in &mut windows {
        window.present_mode = PresentMode::AutoNoVsync;
    }
}

fn end_in_time(time: Res<Time<Real>>, mut ends: MessageWriter<AppExit>) {
    if demo::option(OPTION).is_some_and(|seconds| time.elapsed_secs() > seconds as f32) {
        ends.write(AppExit::Success);
    }
}

pub fn install(app: &mut App) {
    time_the_game(app);
    time_the_drawing(app);
    app.add_plugins(RenderDiagnosticsPlugin)
        .add_systems(Update, end_in_time)
        .add_systems(Last, note_pace);
    if is_wanted() || demo::option("--demo-crowd").is_some() {
        app.add_systems(Startup, lift_limit);
    }
}
