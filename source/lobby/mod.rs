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

use crate::{
    AppMode,
    map::explorer::{MapPickerState, PauseMenuState, close_map_picker},
    settings::ui::{SettingsUiState, close_settings},
};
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
use pause::Pause;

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

/// Every scene of the original has windows of its own, which are closed at the start. An
/// invitation can be accepted while any of them is open, and a lobby can end meanwhile.
fn close_windows(
    mut panel: ResMut<NextState<Panel>>,
    mut pause: ResMut<Pause>,
    mut settings: ResMut<SettingsUiState>,
    (mut maps, mut explorer): (ResMut<MapPickerState>, ResMut<PauseMenuState>),
) {
    panel.set_if_different(Panel::Closed);
    pause.set_if_neq(Pause::Closed);
    if settings.open {
        close_settings(&mut settings);
    }
    if maps.open {
        close_map_picker(&mut maps);
    }
    if explorer.open {
        (explorer.open, explorer.dirty) = (false, true);
    }
}

fn keep_windows_in_their_scenes(app: &mut App) {
    for scene in [AppMode::Menu, AppMode::Dorm, AppMode::Map] {
        app.add_systems(OnExit(scene), close_windows);
    }
}

pub fn install(app: &mut App) {
    app.init_state::<Panel>();
    keep_windows_in_their_scenes(app);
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

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::state::app::StatesPlugin;

    #[test]
    fn no_window_outlives_its_scene() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .init_state::<AppMode>()
            .init_state::<Panel>()
            .init_resource::<Pause>()
            .init_resource::<SettingsUiState>()
            .init_resource::<MapPickerState>()
            .init_resource::<PauseMenuState>();
        keep_windows_in_their_scenes(&mut app);
        let enter = |app: &mut App, scene| {
            let mut next = app.world_mut().resource_mut::<NextState<AppMode>>();
            next.set(scene);
            app.update();
            app.update();
        };
        // The lobby has ended before the scene does, so nobody is online any more.
        for scene in [AppMode::Menu, AppMode::Dorm, AppMode::Map] {
            enter(&mut app, scene);
            let world = app.world_mut();
            world.resource_mut::<NextState<Panel>>().set(Panel::Browser);
            *world.resource_mut::<Pause>() = Pause::Menu;
            world.resource_mut::<SettingsUiState>().open = true;
            world.resource_mut::<MapPickerState>().open = true;
            world.resource_mut::<PauseMenuState>().open = true;
            app.update();
            assert_eq!(app.world().resource::<State<Panel>>(), &Panel::Browser);

            enter(&mut app, AppMode::Loading);
            let world = app.world();
            assert_eq!(world.resource::<State<Panel>>(), &Panel::Closed);
            assert_eq!(*world.resource::<Pause>(), Pause::Closed);
            assert!(!world.resource::<SettingsUiState>().open);
            assert!(!world.resource::<MapPickerState>().open);
            assert!(!world.resource::<PauseMenuState>().open);
        }
    }
}
