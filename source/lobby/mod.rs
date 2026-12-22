//! Online play as the player sees it: the server list, a lobby of one's own, the way from
//! map to map, and everything that lies over the picture during a round. The rules and the
//! messages are in the library (`net` and `online`).

mod art;
mod browser;
mod chat;
mod demo;
mod effects;
mod field;
mod figures;
mod hosting;
mod hud;
mod journey;
pub mod kit;
mod loading;
mod notice;
mod pause;
mod preview;
mod service;
mod signs;
mod winner;

use crate::{AppMode, settings::ui::SettingsUiState};
use bevy::{
    input::InputSystems,
    picking::PickingSystems,
    prelude::*,
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};
use fps_controller::{
    net::{
        packet::PlayerId,
        round::{Player, Round},
        transport::Link,
    },
    online::{Online, OnlineSystems},
};
use kit::NeedsPointer;

/// The window that is open over the main menu.
#[derive(States, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Panel {
    #[default]
    Closed,
    /// The lobbies of other players.
    Browser,
    /// The settings of a lobby of one's own.
    Hosting,
}

/// Somebody plays with others now, or tries out a map alone in a lobby.
pub fn is_online(online: Option<Res<Online>>) -> bool {
    online.is_some()
}

/// The player stands in one of the places of a lobby.
pub fn is_in_scene(mode: Res<State<AppMode>>) -> bool {
    matches!(mode.get(), AppMode::Dorm | AppMode::Map)
}

/// Windows read the keys before the game does, and take away the ones that they use. The
/// uppermost window comes first.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowInput {
    Notices,
    Fields,
    Chat,
    Windows,
}

fn set_pointer(cursor: &mut CursorOptions, is_free: bool) {
    let grab_mode = if is_free {
        CursorGrabMode::None
    } else {
        CursorGrabMode::Locked
    };
    if cursor.grab_mode != grab_mode || cursor.visible != is_free {
        (cursor.grab_mode, cursor.visible) = (grab_mode, is_free);
    }
}

/// These screens have buttons and no player who could free the pointer.
fn free_pointer(mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>) {
    set_pointer(&mut cursor, true);
}

/// In a round nobody has to click into the window first.
fn hold_pointer(
    settings: Res<SettingsUiState>,
    windows: Query<(), With<NeedsPointer>>,
    window: Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
) {
    let (window, mut cursor) = window.into_inner();
    if window.focused {
        set_pointer(&mut cursor, settings.open || !windows.is_empty());
    }
}

pub fn install(app: &mut App) {
    app.init_state::<Panel>();
    kit::install(app);
    art::install(app);
    field::install(app);
    service::install(app);
    journey::install(app);
    notice::install(app);
    loading::install(app);
    browser::install(app);
    hosting::install(app);
    pause::install(app);
    chat::install(app);
    hud::install(app);
    signs::install(app);
    figures::install(app);
    effects::install(app);
    winner::install(app);
    if is_automatic() {
        preview::install(app);
    }
    let order = (
        WindowInput::Notices,
        WindowInput::Fields,
        WindowInput::Chat,
        WindowInput::Windows,
    );
    app.configure_sets(
        PreUpdate,
        order
            .chain()
            .after(InputSystems)
            .after(PickingSystems::Last)
            .before(OnlineSystems::Exchange),
    )
    .add_systems(OnEnter(AppMode::Loading), free_pointer)
    .add_systems(OnEnter(AppMode::WinScreen), free_pointer)
    .add_systems(
        PostUpdate,
        hold_pointer
            .run_if(is_online)
            .run_if(is_in_scene)
            // An automatic run must not take the mouse away from the desktop.
            .run_if(|| !is_automatic()),
    );
}

/// The name of a player as it may be shown (`PlayerManager.username`). It is empty if either
/// this player or the one at the computer hides names.
fn name_of(round: &Round, link: &dyn Link, player: PlayerId, hides_names: bool) -> String {
    let is_hidden = |player: &Player| player.streamer_mode || hides_names;
    match round.player(player) {
        Some(player) if is_hidden(player) => String::new(),
        _ => link.name(player),
    }
}

/// The program shows everything by itself and takes pictures of it.
pub fn is_automatic() -> bool {
    std::env::args_os().any(|arg| arg == "--lobby-preview")
}
