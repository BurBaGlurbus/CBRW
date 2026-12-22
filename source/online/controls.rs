//! The devices, as long as they belong to the game and not to a window in front of it.

use crate::controller::FpsSettings;
use crate::settings::{InputBind, KeyBindings};
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions};

/// Whether the mouse belonged to the game when this frame began. The click that catches the
/// pointer is not an attack.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Pointer(pub bool);

pub(super) fn watch_pointer(
    cursors: Query<&CursorOptions>,
    settings: Res<FpsSettings>,
    mut pointer: ResMut<Pointer>,
) {
    let caught = cursors
        .iter()
        .all(|cursor| cursor.grab_mode != CursorGrabMode::None);
    pointer.0 = caught && !settings.ui_open;
}

#[derive(SystemParam)]
pub(super) struct Controls<'w> {
    keyboard: Res<'w, ButtonInput<KeyCode>>,
    mouse: Res<'w, ButtonInput<MouseButton>>,
    motion: Res<'w, AccumulatedMouseMotion>,
    settings: Res<'w, FpsSettings>,
    pointer: Res<'w, Pointer>,
}

impl Controls<'_> {
    pub fn keys(&self) -> &KeyBindings {
        &self.settings.keys
    }

    pub fn held(&self, bind: InputBind) -> bool {
        self.pointer.0 && bind.pressed(&self.keyboard, &self.mouse)
    }

    /// Pressed in this frame.
    pub fn hit(&self, bind: InputBind) -> bool {
        self.pointer.0 && bind.just_pressed(&self.keyboard, &self.mouse)
    }

    /// How far the mouse went in this frame, in its own counts.
    pub fn motion(&self) -> Vec2 {
        if self.pointer.0 {
            self.motion.delta
        } else {
            Vec2::ZERO
        }
    }
}
