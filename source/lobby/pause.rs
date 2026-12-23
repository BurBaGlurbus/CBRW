//! The menu that Escape opens in a lobby (`PauseUI`): the lobby's code for friends, the
//! player's things, the settings and the way out. In a practice lobby it also has the list of maps.

use super::{
    WindowInput,
    art::Picture,
    hosting::map_grid,
    inventory, is_in_scene, is_online,
    journey::Travel,
    kit::{
        BLUE, GAP, NeedsPointer, Presses, WINDOW, black, button, centered, close_button, column,
        covering, placed, rgb, scroll_view, shown, sized, spawn_shade,
    },
    monkey,
    service::Service,
};
use crate::{
    settings::ui::{SettingsAppear, SettingsTab, SettingsUiState, open_settings},
    ui::{
        caption::{Caption, Face, Side},
        hover::{HoverChildImageTint, HoverScale, HoverSfx},
        menu::unit,
    },
};
use bevy::{
    clipboard::Clipboard,
    ecs::hierarchy::ChildSpawnerCommands,
    picking::{Pickable, hover::Hovered},
    prelude::*,
};
use fps_controller::{
    net::{packet::PlayerId, tables::ModeKind},
    online::{Online, view::Paused},
};

const LAYER: i32 = 25;
/// The size of the box with the lobby's code.
const CODE_BOX: [f32; 2] = [250.0, 158.8];

#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pause {
    #[default]
    Closed,
    Menu,
    /// Friends who can be invited directly. The original only has the lobby's code: nothing
    /// calls its function for Steam's own window (`SteamManager.OpenFriendOverlayForGameInvite`
    /// `0x114EFE0`).
    Friends,
    /// What belongs to the player.
    Inventory,
}

#[derive(Component)]
struct Root;

/// The buttons and what stands around them ("Menu"). They are gone while the settings are open;
/// only the dark ground stays then.
#[derive(Component)]
struct Menu;

#[derive(Component, Debug, Clone, Copy)]
enum Action {
    Resume,
    Friends,
    Inventory,
    Settings,
    Leave,
    Copy,
    Reveal,
    /// Back from the friends to the menu.
    Back,
    Invite(PlayerId),
    /// Another map to practice on.
    Map(i32),
}

/// Covers the lobby's code until the player wants to see it.
#[derive(Component)]
struct CodeCover;

/// Lies over the maps that are not in the world now.
#[derive(Component)]
struct OtherMap;

/// The text on a button that invites this friend.
#[derive(Component)]
struct InviteText(PlayerId);

fn act(
    (mut presses, mut keys): (Presses<Action>, ResMut<ButtonInput<KeyCode>>),
    (mut pause, mut settings): (ResMut<Pause>, ResMut<SettingsUiState>),
    mut clipboard: ResMut<Clipboard>,
    (service, mut online): (Res<Service>, ResMut<Online>),
    mut wishes: MessageWriter<Travel>,
    mut covers: Query<&mut Visibility, With<CodeCover>>,
    mut invites: Query<(&InviteText, &mut Caption)>,
) {
    if settings.open {
        // That window has its own way back.
        return;
    }
    if keys.clear_just_pressed(KeyCode::Escape) {
        *pause = match *pause {
            Pause::Closed | Pause::Friends | Pause::Inventory => Pause::Menu,
            Pause::Menu => Pause::Closed,
        };
    }
    for action in presses.read() {
        match action {
            Action::Resume => *pause = Pause::Closed,
            Action::Friends => *pause = Pause::Friends,
            Action::Inventory => *pause = Pause::Inventory,
            Action::Back => *pause = Pause::Menu,
            Action::Settings => open_settings(&mut settings, SettingsTab::Gameplay),
            Action::Leave => {
                *pause = Pause::Closed;
                wishes.write(Travel::Leave);
            }
            Action::Copy => {
                // A monkey must not touch what the player has copied elsewhere.
                if let Some(code) = lobby_code(&service)
                    && !monkey::is_wanted()
                {
                    let _ = clipboard.set_text(code);
                }
            }
            Action::Reveal => {
                for mut cover in &mut covers {
                    *cover = Visibility::Hidden;
                }
            }
            Action::Invite(friend) => {
                let is_sent = service
                    .get()
                    .is_some_and(|service| service.lock().invite(friend));
                let answer = if is_sent { "Invited" } else { "Failed" };
                for (_, mut text) in invites.iter_mut().filter(|(text, _)| text.0 == friend) {
                    Caption::set(&mut text, answer, Color::WHITE);
                }
            }
            Action::Map(map) => {
                if let Some(host) = online.host() {
                    host.change_map(map);
                }
            }
        }
    }
}

/// The number that brings others into this lobby.
fn lobby_code(service: &Service) -> Option<String> {
    let number = service.get()?.lock().lobby_id()?;
    Some(number.to_string())
}

fn show(
    mut commands: Commands,
    pause: Res<Pause>,
    service: Res<Service>,
    online: Option<Res<Online>>,
    shown: Query<Entity, With<Root>>,
) {
    for entity in &shown {
        commands.entity(entity).despawn();
    }
    let Some(online) = online.filter(|_| *pause != Pause::Closed) else {
        return;
    };
    let root = (
        Root,
        NeedsPointer,
        GlobalZIndex(LAYER),
        covering(),
        BackgroundColor(black(0.502)),
    );
    commands.spawn(root).with_children(|root| {
        spawn_shade(root, "vignette", 0.251);
        spawn_shade(root, "long_fade_left", 0.894);
        if *pause == Pause::Inventory {
            // The original hides everything else as well ("Menu").
            return inventory::spawn_in_pause(root);
        }
        root.spawn((Menu, Pickable::IGNORE, covering()))
            .with_children(|menu| {
                menu.spawn((
                    Picture("logo"),
                    Pickable::IGNORE,
                    placed(100.0, 60.0, 300.0, 300.0),
                ));
                spawn_menu(menu, lobby_code(&service));
            });
        let mode = online.client().session().map();
        let is_practice = online
            .round()
            .is_some_and(|round| round.mode.kind == ModeKind::Practice);
        if *pause == Pause::Friends {
            let friends = service.get().map(|service| service.lock().friends());
            spawn_friends(root, &friends.unwrap_or_default());
        } else if is_practice
            && online.is_host()
            && let Some((map, _)) = mode
        {
            spawn_maps(root, map);
        }
    });
}

/// `BtnsPanel`: its parts stand around a line 50 units below the middle of the screen.
fn spawn_menu(root: &mut ChildSpawnerCommands, code: Option<String>) {
    let panel = Node {
        justify_content: JustifyContent::Center,
        padding: UiRect::left(unit(100.0)),
        row_gap: unit(GAP),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        ..placed(0.0, 290.0, 500.0, 600.0)
    };
    root.spawn(panel).with_children(|panel| {
        if let Some(code) = code {
            spawn_code(panel, &code);
        }
        for (action, text) in [
            (Action::Resume, "Resume"),
            (Action::Friends, "Invite Friends"),
            (Action::Inventory, "Inventory"),
            (Action::Settings, "Settings"),
            (Action::Leave, "Leave"),
        ] {
            panel.spawn((
                sized(400.0, 60.0),
                children![(
                    action,
                    Caption::new(text, 56.0, Color::WHITE).shadowed(),
                    Pickable::default(),
                    Hovered::default(),
                    HoverSfx::default(),
                    HoverScale::default(),
                    HoverChildImageTint::menu_text(),
                    UiTransform::default(),
                )],
            ));
        }
    });
}

/// `Invite`.
fn spawn_code(panel: &mut ChildSpawnerCommands, code: &str) {
    let [width, height] = CODE_BOX;
    let title = Caption::new("Server Invite Code", 18.0, Color::WHITE).face(Face::Italic);
    let number = Caption::new(code, 21.0, Color::WHITE).face(Face::Regular);
    let note = "Send invite code to friends so they can join easily!";
    let note = Caption::new(note, 18.6, Color::WHITE)
        .side(Side::Middle)
        .wrapped(230.0);
    let middle = |left, top, width, height| Node {
        justify_content: JustifyContent::Center,
        ..placed(left, top, width, height)
    };
    let absolute = |left, top| Node {
        position_type: PositionType::Absolute,
        left: unit(left),
        top: unit(top),
        ..default()
    };
    panel
        .spawn((
            Node {
                position_type: PositionType::Relative,
                ..sized(width, height)
            },
            BackgroundColor(WINDOW),
        ))
        .with_children(|place| {
            place.spawn((middle(15.0, 0.0, 220.0, 32.0), children![title]));
            place.spawn((
                middle(10.0, 27.4, 230.0, 35.0),
                BackgroundColor(black(0.4)),
                children![
                    number.fitting(220.0, 12.0),
                    (
                        CodeCover,
                        placed(16.8, 5.0, 196.3, 25.0),
                        BackgroundColor(Color::BLACK),
                    ),
                ],
            ));
            for (action, text, letters, color, left, width) in [
                (Action::Copy, "Copy to Clipboard", 20.35, BLUE, 9.8, 178.4),
                (Action::Reveal, "Reveal", 14.1, rgb(0xFF4317), 191.0, 50.8),
            ] {
                let button = button(action, text, [width, 29.9], letters, color);
                place.spawn((absolute(left, 69.6), children![button]));
            }
            place.spawn((middle(10.0, 98.8, 230.0, 60.0), children![note]));
        });
}

fn spawn_friends(root: &mut ChildSpawnerCommands, friends: &[(PlayerId, String)]) {
    let (width, height) = (900.0, 800.0);
    let window = placed(
        0.5 * (1920.0 - width),
        0.5 * (1080.0 - height),
        width,
        height,
    );
    // The canvas gets wider with the window.
    let window = Node {
        left: percent(50),
        margin: UiRect::left(unit(-0.5 * width + 100.0)),
        ..window
    };
    let inner = width - 2.0 * GAP;
    root.spawn((window, BackgroundColor(WINDOW)))
        .with_children(|window| {
            let title = Caption::new("Invite Friends", 32.0, Color::WHITE);
            window.spawn((
                centered_at(GAP, GAP, 260.0, 80.0),
                BackgroundColor(black(0.2)),
                children![title],
            ));
            window.spawn((
                placed(width - 50.0, 15.0, 35.0, 35.0),
                children![close_button(Action::Back)],
            ));
            let list = [inner, height - 110.0];
            let place = placed(GAP, 100.0, list[0], list[1]);
            window
                .spawn((place, BackgroundColor(black(0.2))))
                .with_children(|place| {
                    let content = Node {
                        padding: UiRect::all(unit(15.0)),
                        row_gap: unit(5.0),
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.0,
                        ..default()
                    };
                    scroll_view(place, list, black(0.2), content, |list| {
                        if friends.is_empty() {
                            let text = "None of your Steam friends is online.";
                            list.spawn(Caption::new(text, 26.0, Color::WHITE).face(Face::Regular));
                        }
                        for (friend, name) in friends {
                            spawn_friend(list, *friend, name, inner - 80.0);
                        }
                    });
                });
        });
}

fn centered_at(left: f32, top: f32, width: f32, height: f32) -> Node {
    Node {
        justify_content: JustifyContent::Center,
        ..placed(left, top, width, height)
    }
}

fn spawn_friend(list: &mut ChildSpawnerCommands, friend: PlayerId, name: &str, width: f32) {
    let row = Node {
        justify_content: JustifyContent::SpaceBetween,
        padding: UiRect::axes(unit(15.0), unit(5.0)),
        ..sized(width, 44.0)
    };
    let name = Caption::new(name, 26.0, Color::WHITE).face(Face::Regular);
    list.spawn((row, BackgroundColor(black(0.251))))
        .with_children(|row| {
            row.spawn(name.fitting(width - 180.0, 14.0));
            row.spawn((
                Action::Invite(friend),
                centered(120.0, 32.0),
                BackgroundColor(BLUE),
                Hovered::default(),
                HoverSfx::default(),
                children![(
                    InviteText(friend),
                    Caption::new("Invite", 22.0, Color::WHITE)
                        .shadowed()
                        .fitting(110.0, 12.0),
                )],
            ));
        });
}

/// `MapSelection`.
fn spawn_maps(root: &mut ChildSpawnerCommands, here: i32) {
    let window = Node {
        left: percent(50),
        margin: UiRect::left(unit(-500.0)),
        padding: UiRect::all(unit(GAP)),
        align_items: AlignItems::FlexStart,
        position_type: PositionType::Absolute,
        top: unit(115.0),
        ..column(1000.0, 850.0, GAP)
    };
    root.spawn((window, BackgroundColor(WINDOW)))
        .with_children(|window| {
            window.spawn((
                centered(238.3, 80.0),
                BackgroundColor(black(0.2)),
                children![Caption::new("Map Selection", 32.0, Color::WHITE)],
            ));
            map_grid(window, 740.0, |map| {
                let map = map as i32;
                (Action::Map(map), (OtherMap, shown(map != here)))
            });
        });
}

fn hide_behind_settings(
    settings: Res<SettingsUiState>,
    mut menus: Query<&mut Visibility, With<Menu>>,
) {
    for mut visibility in &mut menus {
        visibility.set_if_neq(shown(!settings.open));
    }
}

/// A watcher's camera waits behind the menu.
fn hold_camera(pause: Res<Pause>, mut paused: ResMut<Paused>) {
    paused.set_if_neq(Paused(*pause != Pause::Closed));
}

pub fn install(app: &mut App) {
    app.init_resource::<Pause>()
        .add_systems(
            PreUpdate,
            act.in_set(WindowInput::Windows)
                .run_if(is_online)
                .run_if(is_in_scene),
        )
        .add_systems(
            Update,
            (
                (show, hold_camera).run_if(resource_changed::<Pause>),
                hide_behind_settings
                    .run_if(resource_changed::<SettingsUiState>)
                    .after(SettingsAppear),
            ),
        );
}
