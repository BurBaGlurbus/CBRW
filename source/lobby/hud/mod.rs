//! What lies over the picture during a round (`GameUI`): the crosshair, health, the clock,
//! the items, the panel of the mode, and the alerts. All of it only shows what the round says.
//! Places and sizes were read from the canvas of `level2`.

mod alerts;
mod boss;
mod inventory;
mod panels;
pub mod roster;
mod status;

use super::{field::Typing, is_online, kit::placed};
use crate::{AppMode, ui::menu::unit};
use bevy::{picking::Pickable, prelude::*};

pub use panels::countdown;
pub use status::ClockTurned;

/// Above the map and below every window.
const LAYER: i32 = 5;

#[derive(Component)]
struct Hud;

/// Something that the original does again and again after the same pause (`InvokeRepeating`).
pub struct Every {
    period: f32,
    left: f32,
}

impl Every {
    /// For the first time after a whole period.
    pub const fn after(period: f32) -> Self {
        Self {
            period,
            left: period,
        }
    }

    pub const fn at_once(period: f32) -> Self {
        Self { period, left: 0.0 }
    }

    /// Whether it happens now, after so much more time.
    pub fn is_due(&mut self, seconds: f32) -> bool {
        self.left -= seconds;
        let is_due = self.left <= 0.0;
        if is_due {
            self.left = (self.left + self.period).max(0.0);
        }
        is_due
    }
}

/// `Vector3.Lerp(now, goal, rate * deltaTime)`, which the original's interface moves with.
pub fn approach(now: f32, goal: f32, rate: f32, seconds: f32) -> f32 {
    now + (goal - now) * (rate * seconds).clamp(0.0, 1.0)
}

/// A box whose corner is this far from the middle of the screen.
pub fn from_middle(left: f32, top: f32, width: f32, height: f32) -> Node {
    Node {
        left: percent(50),
        top: percent(50),
        margin: UiRect {
            left: unit(left),
            top: unit(top),
            ..default()
        },
        ..placed(0.0, 0.0, width, height)
    }
}

/// A box this far from the right side of the one around it.
fn from_right(right: f32, top: f32, width: f32, height: f32) -> Node {
    Node {
        left: auto(),
        right: unit(right),
        ..placed(0.0, top, width, height)
    }
}

fn spawn(mut commands: Commands, mode: Res<State<AppMode>>) {
    let root = (
        Hud,
        DespawnOnExit(*mode.get()),
        GlobalZIndex(LAYER),
        Pickable::IGNORE,
        super::kit::covering(),
    );
    commands.spawn(root).with_children(|hud| {
        status::spawn(hud);
        inventory::spawn(hud);
        panels::spawn(hud);
        boss::spawn(hud);
        alerts::spawn(hud);
    });
}

/// `GameUI.Update` `0x117F690`: with the left Shift key and U held, I hides everything.
fn hide(
    keys: Res<ButtonInput<KeyCode>>,
    typing: Res<Typing>,
    mut huds: Query<&mut Visibility, With<Hud>>,
) {
    let is_held = keys.all_pressed([KeyCode::ShiftLeft, KeyCode::KeyU]);
    if is_held && keys.just_pressed(KeyCode::KeyI) && typing.0.is_none() {
        for mut visibility in &mut huds {
            visibility.toggle_inherited_hidden();
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, hide);
    for scene in [AppMode::Dorm, AppMode::Map] {
        app.add_systems(OnEnter(scene), spawn.run_if(is_online));
    }
    status::install(app);
    inventory::install(app);
    panels::install(app);
    boss::install(app);
    alerts::install(app);
    roster::install(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_frame_is_not_made_up_for() {
        let mut every = Every::after(1.0);
        assert!(!every.is_due(0.9));
        assert!(every.is_due(0.2));
        assert!(!every.is_due(0.8));
        assert!(every.is_due(5.0));
        // Once more, but not five times.
        assert!(every.is_due(0.0));
        assert!(!every.is_due(0.9));
        assert!(Every::at_once(1.0).is_due(0.0));
    }

    #[test]
    fn things_glide_towards_their_place() {
        assert_eq!(approach(0.0, 10.0, 10.0, 0.05), 5.0);
        assert_eq!(approach(0.0, 10.0, 10.0, 3.0), 10.0);
    }
}
