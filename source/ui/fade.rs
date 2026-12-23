//! Crab Game `FadeTransition` (`႟ႥႚႣႦ႞ႚႛႣႧႧ`) screen transitions and `BgFade` UI fade-ins.
//!
//! Measured directly from `GameAssembly.dll` + `level0` (`GO #149 'FadeTransition'`):
//! - `FadeTransition.Awake` (`0x15F3080`): starts opaque black `(0, 0, 0, 1)` and calls
//!   `overlay.CrossFadeAlpha(0.0f, 2.0f, false)` for a smooth 2.0 s launch fade-in.
//! - `FadeTransition.StartTransition(0.5f, callback)` (`0x15F31D0`, coroutine `MoveNext` `0xF796B0`),
//!   called by `LoadMap` (`0xD3EC64`), `ShowWinner` (`0xD40F16`), and lobby transitions (`0xF793EE`):
//!   fades alpha `0 -> 1` over `0.5 s`, invokes the scene/mode switch at full black, waits one
//!   rendered settle frame so synchronous map loading never skips the fade-in, then fades `1 -> 0`
//!   over `0.5 s`.
//!
//! Before a new scene appears, the curtain waits for its shaders (see [`super::shaders`]). The
//! original has them ready with the first frame.

use super::shaders::{self, Missing};
use crate::{AppMode, map::explorer::ActiveMap};
use bevy::{picking::Pickable, prelude::*};

/// `FadeTransition.Awake` (`0x15F3080`): `CrossFadeAlpha(0f, 2.0f, false)`.
pub const STARTUP_FADE_IN_SECS: f32 = 2.0;

/// `LoadMap` (`0xD3EC64`) / `ShowWinner` (`0xD40F16`) / lobby transition (`0xF793EE`): `0.5 s` each way.
pub const SCENE_FADE_SECS: f32 = 0.5;

/// The curtain opens after so many seconds even if the scene still lacks something.
const LONGEST_WAIT_SECS: f32 = 4.0;

/// A scene is complete when nothing has been missing for so many frames. What it needs is only
/// known once it has been drawn, one frame after it has been built.
const COMPLETE_FRAMES: u32 = 3;

/// Smooth UI overlay / panel fade-in duration (`BgFade` / `CrossFadeAlpha`).
pub const UI_OVERLAY_FADE_SECS: f32 = 0.15;

/// Destination executed at the opaque-black midpoint of a `FadeTransition`.
#[derive(Clone, Debug)]
pub enum TransitionTarget {
    Mode(AppMode),
    LoadMap {
        id: u32,
        name: String,
        category: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FadePhase {
    Idle,
    FadeOut,
    /// Wait one frame after issuing the mode/map change so synchronous scene
    /// spawn finishes behind pure black before fading back in.
    HoldBlack(u8),
    FadeIn,
}

/// Something that belongs to the new scene is still being read, and the curtain waits for it as
/// it does for the shaders.
#[derive(Resource, Debug, Default, PartialEq)]
pub struct Unfinished(pub bool);

/// The wait for a new scene behind the closed curtain.
#[derive(Clone, Debug, Default)]
pub struct Wait {
    complete_frames: u32,
    seconds: f32,
}

impl Wait {
    /// One more frame has passed, in which so many shaders were missing. Returns whether the
    /// curtain may open.
    pub fn ends(&mut self, seconds: f32, missing: usize) -> bool {
        self.seconds += seconds;
        self.complete_frames = match missing {
            0 => self.complete_frames + 1,
            _ => 0,
        };
        self.complete_frames >= COMPLETE_FRAMES || self.seconds >= LONGEST_WAIT_SECS
    }
}

/// Global Crab Game screen-fade controller (`FadeTransition.Instance`).
#[derive(Resource, Debug)]
pub struct FadeState {
    phase: FadePhase,
    alpha: f32,
    duration: f32,
    elapsed: f32,
    pending: Option<TransitionTarget>,
    /// The new scene is not shown yet.
    wait: Option<Wait>,
}

impl FadeState {
    pub fn new(skip_startup_fade: bool) -> Self {
        if skip_startup_fade {
            Self {
                phase: FadePhase::Idle,
                alpha: 0.0,
                duration: STARTUP_FADE_IN_SECS,
                elapsed: STARTUP_FADE_IN_SECS,
                pending: None,
                wait: None,
            }
        } else {
            Self {
                phase: FadePhase::FadeIn,
                alpha: 1.0,
                duration: STARTUP_FADE_IN_SECS,
                elapsed: 0.0,
                pending: None,
                wait: Some(Wait::default()),
            }
        }
    }

    /// Start a Crab Game `0.5 s` fade-out -> midpoint switch -> `0.5 s` fade-in.
    /// Ignores duplicate requests while already fading out to prevent double triggers.
    pub fn start_transition(&mut self, target: TransitionTarget) {
        self.start_transition_with_duration(target, SCENE_FADE_SECS);
    }

    pub fn start_transition_with_duration(&mut self, target: TransitionTarget, duration: f32) {
        if matches!(self.phase, FadePhase::FadeOut | FadePhase::HoldBlack(_)) {
            return;
        }
        let d = duration.max(0.05);
        self.phase = FadePhase::FadeOut;
        self.duration = d;
        // Continue smoothly from current alpha if a startup fade-in is still active.
        self.elapsed = self.alpha.clamp(0.0, 1.0) * d;
        self.pending = Some(target);
    }

    /// True while fading out to black or holding at the black scene-switch midpoint.
    pub fn is_fading_out(&self) -> bool {
        matches!(self.phase, FadePhase::FadeOut | FadePhase::HoldBlack(_))
    }

    /// The curtain falls, or the new scene is still behind it. Nobody can see then what they
    /// do, and what happens there would be missed.
    pub fn is_closed(&self) -> bool {
        self.is_fading_out() || self.wait.is_some()
    }

    /// Current black curtain opacity (`0.0` transparent .. `1.0` opaque black).
    #[cfg(test)]
    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    /// Remaining visibility scale (`1.0` clear .. `0.0` black) for ducking menu audio on exit.
    pub fn audio_duck_factor(&self) -> f32 {
        if self.is_fading_out() {
            (1.0 - self.alpha).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }
}

#[derive(Component)]
struct FadeCurtain;

/// Smoothly fades a UI backdrop or overlay `BackgroundColor` alpha from `0 -> target_alpha`.
#[derive(Component, Clone, Copy, Debug)]
pub struct UiFadeIn {
    pub rgb: [f32; 3],
    pub target_alpha: f32,
    pub duration: f32,
    pub elapsed: f32,
}

impl UiFadeIn {
    pub fn backdrop(target_alpha: f32) -> Self {
        Self {
            rgb: [0.0, 0.0, 0.0],
            target_alpha,
            duration: UI_OVERLAY_FADE_SECS,
            elapsed: 0.0,
        }
    }
}

/// The program was started for pictures and ends by itself.
pub fn is_preview_run() -> bool {
    std::env::args_os().any(|s| {
        s == "--dorm-preview"
            || s == "--menu-preview"
            || s == "--settings-preview"
            || s == "--fx-preview"
            || s == "--map-preview"
            || s == "--lobby-preview"
    })
}

pub fn install(app: &mut App) {
    shaders::install(app);
    app.insert_resource(FadeState::new(is_preview_run()))
        .init_resource::<Unfinished>()
        .add_systems(Startup, spawn_fade_curtain)
        .add_systems(Update, (step_fade_transition, step_ui_fade_ins));
}

fn spawn_fade_curtain(mut commands: Commands, state: Res<FadeState>) {
    commands.spawn((
        FadeCurtain,
        Pickable::IGNORE,
        GlobalZIndex(1000),
        if state.alpha <= 0.001 {
            Visibility::Hidden
        } else {
            Visibility::Visible
        },
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, state.alpha)),
    ));
}

fn step_fade_transition(
    time: Res<Time>,
    (missing, unfinished): (Res<Missing>, Res<Unfinished>),
    mode: Res<State<AppMode>>,
    mut next_mode: ResMut<NextState<AppMode>>,
    mut active_map: Option<ResMut<ActiveMap>>,
    mut state: ResMut<FadeState>,
    mut curtain: Query<(&mut BackgroundColor, &mut Pickable, &mut Visibility), With<FadeCurtain>>,
) {
    // Clamp dt so a heavy synchronous map load frame never jumps straight past the fade-in.
    let dt = time.delta_secs().clamp(0.0, 0.05);

    match state.phase {
        FadePhase::Idle => {
            state.alpha = 0.0;
        }
        FadePhase::FadeOut => {
            state.elapsed += dt;
            let t = (state.elapsed / state.duration.max(0.001)).clamp(0.0, 1.0);
            state.alpha = smoothstep(t);
            if t >= 1.0 {
                state.alpha = 1.0;
                if let Some(target) = state.pending.take() {
                    match target {
                        TransitionTarget::Mode(dest) => {
                            if *mode.get() != dest {
                                next_mode.set(dest);
                            }
                        }
                        TransitionTarget::LoadMap { id, name, category } => {
                            if let Some(ref mut am) = active_map {
                                am.id = id;
                                am.name = name;
                                am.category = category;
                                if *mode.get() == AppMode::Map {
                                    am.reload = true;
                                } else {
                                    next_mode.set(AppMode::Map);
                                }
                            } else {
                                next_mode.set(AppMode::Map);
                            }
                        }
                    }
                }
                // Hold opaque black for 2 frames so OnExit + OnEnter + synchronous map load
                // complete completely behind black before the smooth 0.5 s reveal starts.
                state.phase = FadePhase::HoldBlack(2);
            }
        }
        FadePhase::HoldBlack(frames_left) => {
            state.alpha = 1.0;
            if frames_left <= 1 {
                state.phase = FadePhase::FadeIn;
                state.elapsed = 0.0;
                state.wait = Some(Wait::default());
            } else {
                state.phase = FadePhase::HoldBlack(frames_left - 1);
            }
        }
        FadePhase::FadeIn => {
            let missing = missing.count() + usize::from(unfinished.0);
            state
                .wait
                .take_if(|wait| wait.ends(time.delta_secs(), missing));
            if state.wait.is_none() {
                state.elapsed += dt;
            }
            let t = (state.elapsed / state.duration.max(0.001)).clamp(0.0, 1.0);
            state.alpha = 1.0 - smoothstep(t);
            if t >= 1.0 {
                state.alpha = 0.0;
                state.phase = FadePhase::Idle;
            }
        }
    }

    for (mut bg, mut pick, mut vis) in &mut curtain {
        let want_vis = if state.alpha <= 0.001 && !state.is_fading_out() {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
        if *vis != want_vis {
            *vis = want_vis;
        }
        let next = Color::srgba(0.0, 0.0, 0.0, state.alpha);
        if bg.0 != next {
            bg.0 = next;
        }
        let want_pick = if state.is_closed() {
            Pickable::default()
        } else {
            Pickable::IGNORE
        };
        if *pick != want_pick {
            *pick = want_pick;
        }
    }
}

fn step_ui_fade_ins(
    time: Res<Time>,
    mut commands: Commands,
    mut nodes: Query<(Entity, &mut UiFadeIn, &mut BackgroundColor)>,
) {
    let dt = time.delta_secs().clamp(0.0, 0.05);
    for (entity, mut fade, mut bg) in &mut nodes {
        fade.elapsed += dt;
        let t = (fade.elapsed / fade.duration.max(0.001)).clamp(0.0, 1.0);
        let a = fade.target_alpha * smoothstep(t);
        bg.0 = Color::srgba(fade.rgb[0], fade.rgb[1], fade.rgb[2], a);
        if t >= 1.0 {
            commands.entity(entity).remove::<UiFadeIn>();
        }
    }
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{state::app::StatesPlugin, time::TimeUpdateStrategy};
    use std::time::Duration;

    #[test]
    fn fade_startup_and_scene_transition_timings() {
        let mut s = FadeState::new(false);
        assert_eq!(s.phase, FadePhase::FadeIn);
        assert!((s.alpha() - 1.0).abs() < 1e-5);
        assert!((s.duration - STARTUP_FADE_IN_SECS).abs() < 1e-5);

        s.start_transition(TransitionTarget::Mode(AppMode::Dorm));
        assert!(s.is_fading_out());
        assert!((s.duration - SCENE_FADE_SECS).abs() < 1e-5);
    }

    const FRAME: f32 = 1.0 / 60.0;

    /// Goes to the dorm, which lacks shaders for so many seconds. Returns how many seconds
    /// after the change of the scene the curtain begins to open, and when it is gone.
    fn time_the_curtain(slow: f32) -> [f32; 2] {
        let step = TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(FRAME));
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .init_state::<AppMode>()
            .insert_resource(step);
        install(&mut app);
        let mut state = FadeState::new(true);
        state.start_transition(TransitionTarget::Mode(AppMode::Dorm));
        app.insert_resource(state);

        let (mut seconds, mut opens) = (0.0, None);
        loop {
            app.update();
            let world = app.world();
            if *world.resource::<State<AppMode>>().get() != AppMode::Dorm {
                continue;
            }
            let state = world.resource::<FadeState>();
            let (alpha, is_closed) = (state.alpha(), state.is_closed());
            if !is_closed {
                opens.get_or_insert(seconds);
            }
            if alpha == 0.0 {
                return [opens.unwrap(), seconds];
            }
            assert!(alpha < 1.0 || opens.is_none_or(|opens| opens == seconds));
            // Clicks do not reach what nobody sees.
            let mut curtain = app.world_mut().query::<(&Pickable, &FadeCurtain)>();
            let (pickable, _) = curtain.single(app.world()).unwrap();
            assert_eq!(pickable.is_hoverable, is_closed);
            let world = app.world();
            // What the scene lacks is known one frame after it has been built.
            let is_missing = seconds > 0.0 && seconds < slow;
            world.resource::<Missing>().set(3 * usize::from(is_missing));
            seconds += FRAME;
        }
    }

    #[test]
    fn a_new_scene_appears_when_nothing_is_missing() {
        let wait = COMPLETE_FRAMES as f32 * FRAME;
        for (slow, expected) in [
            (0.0, wait),
            (1.5, 1.5 + wait),
            // Something may never come.
            (f32::MAX, LONGEST_WAIT_SECS),
        ] {
            let [opens, gone] = time_the_curtain(slow);
            let late = opens - expected;
            assert!((-FRAME..3.0 * FRAME).contains(&late), "{slow}: {opens}");
            let fade = gone - opens;
            assert!((fade - SCENE_FADE_SECS).abs() < 2.0 * FRAME, "{fade}");
        }
    }
}
