//! `--settings-preview`: a picture of every page of the window with the settings, of the list of
//! resolutions, and of the question for a key.

use super::{
    kinds::KeybindSlot,
    ui::{Action, SettingsTab, SettingsUiState, open_settings},
};
use crate::lobby::{art::Art, kit::OpenLists};
use bevy::{
    camera::NormalizedRenderTarget,
    picking::{
        backend::HitData,
        events::{Pointer, PointerClick},
        pointer::{Location, PointerButton, PointerId},
    },
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use std::{fs, path::Path, time::Duration};

/// The name of each, the open page, and what is pressed on it.
const PICTURES: [(&str, SettingsTab, Option<Action>); 7] = [
    ("gameplay", SettingsTab::Gameplay, None),
    ("controls", SettingsTab::Controls, None),
    ("graphics", SettingsTab::Graphics, None),
    ("video", SettingsTab::Video, None),
    (
        "resolutions",
        SettingsTab::Video,
        Some(Action::OpenResolutions),
    ),
    ("audio", SettingsTab::Audio, None),
    (
        "key",
        SettingsTab::Controls,
        Some(Action::Listen(KeybindSlot::Drop)),
    ),
];
/// Seconds from the opening of a page to a press, and to the picture.
const PRESS: f32 = 0.4;
const SHOT: f32 = 1.0;
/// Nobody waits longer than this for the pictures of the buttons, and for a file.
const PATIENCE: f32 = 60.0;

#[derive(Default)]
enum Stage {
    #[default]
    Closed,
    Open,
    Pressed,
    Taken,
}

/// A click of the left mouse button on something.
pub(super) fn click_on(entity: Entity) -> PointerClick {
    let place = Location {
        target: NormalizedRenderTarget::None {
            width: 1920,
            height: 1080,
        },
        position: Vec2::ZERO,
    };
    PointerClick {
        entity,
        pointer: Pointer::new(PointerId::Mouse, place),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
        duration: Duration::ZERO,
        count: 1,
    }
}

fn preview(
    (mut number, mut stage, mut seconds): (Local<usize>, Local<Stage>, Local<f32>),
    mut commands: Commands,
    time: Res<Time>,
    mut art: ResMut<Art>,
    mut state: ResMut<SettingsUiState>,
    buttons: Query<(Entity, &Action)>,
    mut lists: OpenLists,
    mut clicks: MessageWriter<PointerClick>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some((name, tab, press)) = PICTURES.get(*number).copied() else {
        exit.write(AppExit::Success);
        return;
    };
    let file = format!("target/settings-{name}.png");
    *seconds += time.delta_secs();
    let next = match *stage {
        Stage::Closed => {
            art.ask_for_pictures();
            if art.is_on_its_way() && *seconds < PATIENCE {
                return;
            }
            let _ = fs::remove_file(&file);
            lists.dismiss();
            open_settings(&mut state, tab);
            Stage::Open
        }
        Stage::Open if *seconds >= PRESS => {
            let button = buttons.iter().find(|(_, action)| Some(**action) == press);
            if let Some((button, _)) = button {
                clicks.write(click_on(button));
            }
            Stage::Pressed
        }
        Stage::Pressed if *seconds >= SHOT => {
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(file));
            Stage::Taken
        }
        Stage::Taken if Path::new(&file).exists() || *seconds >= PATIENCE => {
            *number += 1;
            Stage::Closed
        }
        _ => return,
    };
    if matches!(next, Stage::Open) {
        *seconds = 0.0;
    }
    *stage = next;
}

pub(super) fn install(app: &mut App) {
    if std::env::args_os().any(|arg| arg == "--settings-preview") {
        app.add_systems(Update, preview);
    }
}
