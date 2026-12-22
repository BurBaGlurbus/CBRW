//! The list of players, which shows as long as its key is held (`PlayerList`).

use super::Every;
use crate::{
    AppMode,
    lobby::{
        WindowInput,
        art::Picture,
        field::Typing,
        is_in_scene, is_online,
        kit::{
            GAP, Presses, WINDOW, black, button, centered, column, covering, glass, placed, rgb,
            screen, scroll_view, sized,
        },
        name_of,
        pause::Pause,
    },
    settings::ui::SettingsUiState,
    ui::{
        caption::{Caption, Face, Side},
        menu::unit,
    },
};
use bevy::{
    ecs::hierarchy::ChildSpawnerCommands,
    picking::{Pickable, hover::Hovered},
    prelude::*,
    window::PrimaryWindow,
};
use fps_controller::{
    net::{packet::PlayerId, round::Round},
    online::Online,
    settings::GameSettings,
};

const LAYER: i32 = 15;
const WIDTH: f32 = 960.0;
const HEIGHT: f32 = 800.0;
/// Width of everything inside the window.
const INNER: f32 = WIDTH - 2.0 * GAP;
/// Seconds between two looks at the players, and at their number.
const LIST: f32 = 7.0;
const COUNT: f32 = 1.0;
/// Width and height of the window that manages a player.
const MANAGER: [f32; 2] = [190.0, 200.0];

/// The window with the list. The player stands still while it is open.
#[derive(Component)]
pub struct Roster {
    lists: Every,
    counts: Every,
}

/// The content of the list.
#[derive(Component)]
struct Rows;

/// "(5 / 15)".
#[derive(Component)]
struct Count;

/// What the host can do to a player.
#[derive(Component, Debug, Clone, Copy)]
enum Action {
    Manage(PlayerId),
    Kick(PlayerId),
    Ban(PlayerId),
    /// A click beside the small window.
    Dismiss,
}

/// The small window for one player.
#[derive(Component)]
struct Manager;

/// One line of the list.
struct Row {
    player: PlayerId,
    name: String,
    score: &'static str,
    ping: String,
    is_grey: bool,
}

/// Players with a body come first, then the other members of the lobby
/// (`PlayerList.UpdateList` `0x14501D0`).
fn rows(online: &Online, round: &Round, hides_names: bool) -> Vec<Row> {
    let link = online.link();
    let mut members = link.members();
    members.retain(|id| online.lists(*id));
    let players = round.players().filter(|(id, _)| members.contains(id));
    let mut rows: Vec<Row> = players
        .map(|(id, player)| {
            let name = name_of(round, link, id, hides_names);
            Row {
                player: id,
                name: format!("#{} {name}", player.number),
                score: if player.alive { "" } else { "Dead" },
                ping: player.ping.to_string(),
                is_grey: !player.alive,
            }
        })
        .collect();
    let others = members.into_iter().filter(|id| round.player(*id).is_none());
    rows.extend(others.map(|id| Row {
        player: id,
        name: if hides_names {
            String::new()
        } else {
            link.name(id)
        },
        score: "",
        ping: String::new(),
        is_grey: true,
    }));
    rows
}

fn open_or_close(
    mut commands: Commands,
    mode: Res<State<AppMode>>,
    (keys, mouse): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    (settings, windows): (Res<GameSettings>, Res<SettingsUiState>),
    (pause, typing): (Res<Pause>, Res<Typing>),
    online: Res<Online>,
    rosters: Query<Entity, With<Roster>>,
) {
    let is_wanted = settings.keys.inventory.pressed(&keys, &mouse)
        && *pause == Pause::Closed
        && !windows.open
        && typing.0.is_none()
        && online.round().is_some();
    if is_wanted && rosters.is_empty() {
        spawn(&mut commands, *mode.get());
    } else if !is_wanted {
        for roster in &rosters {
            commands.entity(roster).despawn();
        }
    }
}

fn spawn(commands: &mut Commands, scene: AppMode) {
    let window = Node {
        position_type: PositionType::Relative,
        padding: UiRect::all(unit(GAP)),
        ..column(WIDTH, HEIGHT, GAP)
    };
    let roster = Roster {
        lists: Every::at_once(LIST),
        counts: Every::at_once(COUNT),
    };
    commands
        .spawn((roster, DespawnOnExit(scene), screen(LAYER)))
        .with_children(|screen| {
            let mut window = screen.spawn((window, BackgroundColor(WINDOW)));
            window.with_children(spawn_content);
        });
}

fn spawn_content(window: &mut ChildSpawnerCommands) {
    let tab = Caption::new("Players", 32.0, Color::WHITE);
    let count = Caption::new("", 24.0, Color::WHITE);
    window.spawn((
        sized(INNER, 80.0),
        children![
            (
                centered(150.0, 80.0),
                BackgroundColor(black(0.2)),
                children![tab],
            ),
            (Count, count),
        ],
    ));
    // The columns stand over those of the rows below.
    let title = |left, text: &str| {
        let text = Caption::new(text, 30.0, Color::WHITE).face(Face::Light);
        (placed(left, 0.0, 200.0, 50.0), children![text])
    };
    let titles = Node {
        position_type: PositionType::Relative,
        ..sized(INNER, 50.0)
    };
    window.spawn((
        titles,
        children![
            title(70.0, "Name"),
            title(510.0, "Score"),
            title(715.0, "Ping"),
        ],
    ));
    let list = [INNER, 630.0];
    window
        .spawn((sized(list[0], list[1]), BackgroundColor(black(0.2))))
        .with_children(|place| {
            let content = Node {
                padding: UiRect::all(unit(15.0)),
                row_gap: unit(5.0),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                ..default()
            };
            scroll_view(place, list, black(0.2), content, |content| {
                content.spawn((
                    Rows,
                    Node {
                        row_gap: unit(5.0),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ));
            });
        });
}

/// `PlayerListing`.
fn spawn_row(list: &mut ChildSpawnerCommands, row: &Row, can_manage: bool) {
    let shade = if row.is_grey {
        glass(rgb(0x808080), 0.251)
    } else {
        black(0.251)
    };
    let text = |text: &str, size| Caption::new(text, size, Color::WHITE).face(Face::Regular);
    let place = Node {
        position_type: PositionType::Relative,
        ..sized(INNER - 80.0, 30.0)
    };
    list.spawn((place, BackgroundColor(shade)))
        .with_children(|line| {
            let name = text(&row.name, 26.0).fitting(430.0, 14.0);
            line.spawn((placed(55.0, 0.0, 430.0, 30.0), children![name]));
            let score = text(row.score, 25.0);
            line.spawn((placed(495.0, 0.0, 195.0, 30.0), children![score]));
            let ping = text(&row.ping, 30.0);
            line.spawn((placed(700.0, 0.0, 122.0, 30.0), children![ping]));
            if can_manage {
                line.spawn((
                    Action::Manage(row.player),
                    Picture("more"),
                    Hovered::default(),
                    placed(827.0, 2.5, 25.0, 25.0),
                ));
            }
        });
}

fn show(
    mut commands: Commands,
    time: Res<Time<Real>>,
    settings: Res<GameSettings>,
    online: Res<Online>,
    mut rosters: Query<&mut Roster>,
    lists: Query<Entity, With<Rows>>,
    mut counts: Query<&mut Caption, With<Count>>,
) {
    let Some(round) = online.round() else { return };
    for mut roster in &mut rosters {
        // The list itself comes a frame after its window.
        if let Ok(list) = lists.single()
            && roster.lists.is_due(time.delta_secs())
        {
            let rows = rows(&online, round, settings.streamer_mode);
            commands
                .entity(list)
                .despawn_related::<Children>()
                .with_children(|list| {
                    for row in &rows {
                        let is_other = row.player != online.me();
                        spawn_row(list, row, online.is_host() && is_other);
                    }
                });
        }
        if roster.counts.is_due(time.delta_secs()) {
            let limit = round.rules().max_players;
            let text = format!("({} / {limit})", online.link().members().len());
            for mut count in &mut counts {
                Caption::set(&mut count, &text, Color::WHITE);
            }
        }
    }
}

fn act(
    mut commands: Commands,
    mut presses: Presses<Action>,
    mut online: ResMut<Online>,
    window: Single<&Window, With<PrimaryWindow>>,
    rosters: Query<Entity, With<Roster>>,
    managers: Query<Entity, With<Manager>>,
) {
    for action in presses.read() {
        for manager in &managers {
            commands.entity(manager).despawn();
        }
        match action {
            Action::Manage(player) => {
                let units = 1080.0 / window.height();
                let pointer = window.cursor_position().unwrap_or_default() * units;
                let edge = Vec2::new(window.width() * units, 1080.0) - Vec2::from(MANAGER);
                let name = online.link().name(player);
                for roster in &rosters {
                    spawn_manager(&mut commands, roster, player, &name, pointer.min(edge));
                }
            }
            Action::Kick(player) => {
                if let Some(host) = online.host() {
                    host.kick(player);
                }
            }
            Action::Ban(player) => {
                if let Some(host) = online.host() {
                    host.ban(player);
                }
            }
            Action::Dismiss => {}
        }
    }
}

/// `ManagePlayerListing`. The original can also mute a player here, which this program does
/// not need without voice chat.
fn spawn_manager(
    commands: &mut Commands,
    roster: Entity,
    player: PlayerId,
    name: &str,
    corner: Vec2,
) {
    let [width, height] = MANAGER;
    let around = (Manager, ChildOf(roster), Action::Dismiss, covering());
    commands.spawn(around).with_children(|around| {
        let place = Node {
            flex_direction: FlexDirection::Column,
            row_gap: unit(5.0),
            ..placed(corner.x, corner.y, width, height)
        };
        let title = Caption::new("Manage Player", 24.0, Color::WHITE).face(Face::Italic);
        let name = Caption::new(name, 22.0, Color::WHITE)
            .face(Face::Regular)
            .side(Side::Middle)
            .fitting(150.0, 14.0);
        around
            .spawn((place, BackgroundColor(rgb(0x1E1E26))))
            .with_children(|window| {
                window.spawn((
                    centered(width, 37.0),
                    BackgroundColor(Color::BLACK),
                    children![title],
                ));
                window.spawn((centered(150.0, 28.0), Pickable::IGNORE, children![name]));
                for (action, text, color) in [
                    (Action::Kick(player), "Kick", rgb(0xE28E00)),
                    (Action::Ban(player), "Ban", rgb(0xD90B00)),
                ] {
                    window.spawn(button(action, text, [150.0, 32.0], 22.0, color));
                }
            });
    });
}

pub fn install(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (open_or_close, act)
            .chain()
            .in_set(WindowInput::Windows)
            .run_if(is_online)
            .run_if(is_in_scene),
    )
    .add_systems(Update, show.run_if(is_online));
}
