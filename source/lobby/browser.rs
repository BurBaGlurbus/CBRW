//! The server list (`ServerList`): what is open, and the way in through a lobby's number.

use super::{
    Panel, WindowInput,
    art::{Art, Picture},
    field::{Field, Submitted, Typing, spawn_field},
    journey::{self, Travel},
    kit::{
        BLUE, GAP, Presses, WAITING, WINDOW, black, button, centered, close_button, column, placed,
        rgb, screen, scroll_view, shown, sized, tab, tick_box, white,
    },
    notice::Notices,
    service::{Service, ServiceNews},
    waiting::waiting_mark,
};
use crate::{
    map::{MapPickerState, open_map_picker},
    ui::{
        caption::{Caption, Face, Side},
        menu::unit,
    },
};
use bevy::{ecs::hierarchy::ChildSpawnerCommands, picking::hover::Hovered, prelude::*};
use fps_controller::net::{
    lobby::{GAME_VERSION, HostKind, LobbyEvent, LobbyInfo, LobbyState, Search},
    tables::{MAPS, MODES},
};

const LAYER: i32 = 30;
/// The digits of a Steam number and a little room for spaces around them.
const LONGEST_CODE: usize = 24;
const ROW_WIDTH: f32 = 860.0;
const TAB_WIDTH: f32 = 214.8;
const TAB_LETTERS: f32 = 51.6;

const WAITING_LOBBY: Color = rgb(0x53D1FF);
const PLAYING_LOBBY: Color = rgb(0xFF5B53);
const VERSION: Color = rgb(0x59FF53);
const COMPLETE: Color = rgb(0x008740);
const REDUCED: Color = rgb(0x870069);
const CHOICE_ON: Color = rgb(0x5DE8FF);
const CHOICE_OFF: Color = rgb(0xFF5E68);

/// What the player looks for, and what has been found.
#[derive(Resource)]
struct ServerList {
    search: Search,
    is_searching: bool,
    lobbies: Vec<LobbyInfo>,
}

impl Default for ServerList {
    fn default() -> Self {
        Self {
            search: Search {
                nearby: true,
                ..default()
            },
            is_searching: false,
            lobbies: Vec::new(),
        }
    }
}

#[derive(Component, Debug, Clone, Copy)]
enum Action {
    Close,
    Refresh,
    JoinCode,
    Join {
        lobby: u64,
        host: HostKind,
    },
    Switch(Choice),
    /// The list is the only page of this window in the original.
    ShowList,
    /// The maps can also be looked at without a lobby.
    ExploreMaps,
}

/// The boxes to tick.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Nearby,
    Busy,
    NotStarted,
    UnmodifiedHosts,
}

impl Choice {
    fn of(self, search: &mut Search) -> &mut bool {
        match self {
            Self::Nearby => &mut search.nearby,
            Self::Busy => &mut search.busy,
            Self::NotStarted => &mut search.not_started,
            Self::UnmodifiedHosts => &mut search.unmodified_hosts,
        }
    }
}

#[derive(Component)]
struct Searching;

#[derive(Component)]
struct Rows;

#[derive(Component)]
struct CodeField;

/// Says which maps and modes a lobby plays while the pointer is over it.
#[derive(Component)]
struct ChoiceTag {
    lobby: u64,
}

#[derive(Component)]
struct ChoiceInfo;

/// Says how many maps still have to be read from the original's files.
#[derive(Component)]
struct MissingMaps;

fn open(
    mut commands: Commands,
    mut list: ResMut<ServerList>,
    mut service: ResMut<Service>,
    mut art: ResMut<Art>,
    mut notices: ResMut<Notices>,
) {
    art.ask();
    list.lobbies.clear();
    list.is_searching = false;
    match service.connect() {
        Ok(service) => {
            list.is_searching = true;
            service.lock().search(&list.search);
        }
        Err(error) => notices.tell("Steam", error),
    }
    let mut search = list.search;
    commands
        .spawn((DespawnOnExit(Panel::Browser), screen(LAYER)))
        .with_children(|root| {
            let window = Node {
                position_type: PositionType::Relative,
                ..column(960.0, 800.0, 0.0)
            };
            root.spawn((window, BackgroundColor(WINDOW)))
                .with_children(|window| fill_window(window, &mut search));
        });
}

fn fill_window(window: &mut ChildSpawnerCommands, search: &mut Search) {
    window
        .spawn((placed(GAP, GAP, 940.0, 80.0), BackgroundColor(black(0.102))))
        .with_children(|header| {
            let list = tab(
                Action::ShowList,
                "Server List",
                TAB_WIDTH,
                TAB_LETTERS,
                true,
            );
            header.spawn(list);
            // Only here.
            let maps = tab(Action::ExploreMaps, "Explore Maps", TAB_WIDTH, 30.0, false);
            header.spawn(maps);
            header
                .spawn(placed(515.0, 13.6, 293.1, 52.8))
                .with_children(|place| {
                    spawn_choice(place, Choice::UnmodifiedHosts, "Unmodified Hosts", search);
                });
        });
    let close = placed(910.0, 15.0, 35.0, 35.0);
    window.spawn((close, children![close_button(Action::Close)]));

    let refresh = placed(GAP, 102.2, 158.0, 55.6);
    let look = [158.0, 55.6];
    window.spawn((
        refresh,
        children![button(Action::Refresh, "Refresh", look, 36.95, BLUE)],
    ));
    window.spawn((
        Searching,
        shown(true),
        placed(193.0, 105.0, 50.0, 50.0),
        children![waiting_mark(50.0, WAITING)],
    ));
    let label = Caption::new("Join through a lobby code from a friend", 16.0, white(0.8));
    window.spawn((
        Node {
            justify_content: JustifyContent::Center,
            ..placed(464.9, 84.0, 295.3, 50.0)
        },
        children![label.face(Face::Italic)],
    ));
    spawn_field(
        window,
        CodeField,
        Field::new("", LONGEST_CODE, 20.0, rgb(0x323232)).placeholder("Lobby Code"),
        Node {
            padding: UiRect::axes(unit(10.0), unit(4.0)),
            ..placed(467.6, 122.4, 289.8, 32.9)
        },
        white(0.749),
    );
    let look = [150.0, 55.6];
    window.spawn((
        placed(770.0, 102.2, 150.0, 55.6),
        children![button(Action::JoinCode, "Join Lobby", look, 34.95, BLUE)],
    ));

    window
        .spawn((
            placed(GAP, 170.0, 940.0, 550.0),
            BackgroundColor(black(0.102)),
        ))
        .with_children(|place| {
            let content = Node {
                height: auto(),
                padding: UiRect::all(unit(15.0)),
                ..column(890.0, 0.0, 15.0)
            };
            scroll_view(place, [940.0, 550.0], rgb(0x292930), content, |content| {
                content.spawn((
                    Rows,
                    Node {
                        height: auto(),
                        ..column(ROW_WIDTH, 0.0, 15.0)
                    },
                ));
            });
        });

    let choices = [
        (Choice::Nearby, "Close Servers Only"),
        (Choice::Busy, "Min 3 Players"),
        (Choice::NotStarted, "Not Started Games"),
    ];
    for (index, (choice, text)) in choices.into_iter().enumerate() {
        let left = 20.0 + 305.1 * index as f32;
        window
            .spawn(placed(left, 733.6, 293.1, 52.8))
            .with_children(|place| spawn_choice(place, choice, text, search));
    }
    let missing = Caption::new("", 18.0, white(0.7)).face(Face::Italic);
    window.spawn((MissingMaps, missing, placed(20.0, 808.0, 900.0, 24.0)));
}

fn spawn_choice(
    parent: &mut ChildSpawnerCommands,
    choice: Choice,
    text: &str,
    search: &mut Search,
) {
    let box_node = Node {
        padding: UiRect::left(unit(10.0)),
        column_gap: unit(14.7),
        ..sized(293.1, 52.8)
    };
    parent.spawn((
        Action::Switch(choice),
        Hovered::default(),
        box_node,
        BackgroundColor(black(0.384)),
        children![
            tick_box(choice, 30.0, 25.0, *choice.of(search)),
            Caption::new(text, 26.0, Color::WHITE),
        ],
    ));
}

fn show_choices(list: Res<ServerList>, mut ticks: Query<(&Choice, &mut Visibility)>) {
    let mut search = list.search;
    for (choice, mut visibility) in &mut ticks {
        visibility.set_if_neq(shown(*choice.of(&mut search)));
    }
}

fn hear(mut news: MessageReader<ServiceNews>, mut list: ResMut<ServerList>) {
    for ServiceNews(event) in news.read() {
        if let LobbyEvent::Found(found) = event {
            list.is_searching = false;
            if found.is_none() {
                warn!("Steam has not answered the search for lobbies");
            }
            let found = found.clone().unwrap_or_default();
            list.lobbies = list.search.arrange(found);
        }
    }
}

fn show_rows(
    mut commands: Commands,
    list: Res<ServerList>,
    rows: Single<(Entity, Ref<Rows>)>,
    mut searching: Single<&mut Visibility, With<Searching>>,
) {
    let (rows, is_new) = (rows.0, rows.1.is_added());
    if !list.is_changed() && !is_new {
        return;
    }
    searching.set_if_neq(shown(list.is_searching));
    commands
        .entity(rows)
        .despawn_children()
        .with_children(|rows| {
            for lobby in &list.lobbies {
                spawn_row(rows, lobby);
            }
            if list.lobbies.is_empty() && !list.is_searching {
                let text = if list.search.unmodified_hosts {
                    "No lobbies found."
                } else {
                    "No lobbies of modified hosts found. This game is not the original, so \
                     lobbies of unmodified hosts are hidden: tick \"Unmodified Hosts\" and \
                     press \"Refresh\" to see them, and join one only if its host agrees."
                };
                let text = Caption::new(text, 24.0, white(0.8)).face(Face::Regular);
                rows.spawn(text.wrapped(ROW_WIDTH));
            }
        });
}

/// `SerevrUIPrefab.SetUI` `0x147BB70`.
fn spawn_row(rows: &mut ChildSpawnerCommands, lobby: &LobbyInfo) {
    let right_version = lobby.version == GAME_VERSION;
    rows.spawn((
        Node {
            position_type: PositionType::Relative,
            ..sized(ROW_WIDTH, 80.0)
        },
        BackgroundColor(black(0.298)),
    ))
    .with_children(|row| {
        row.spawn((
            Picture("player"),
            ImageNode::default(),
            placed(14.0, 10.0, 60.0, 60.0),
        ));
        let count = format!("({}/{})", lobby.players, lobby.max_players);
        let count = Caption::new(count, 26.0, Color::WHITE).face(Face::Regular);
        row.spawn((
            Node {
                justify_content: JustifyContent::FlexEnd,
                ..placed(97.0, 0.0, 72.5, 50.0)
            },
            // The original breaks a line like "(100/250)", which needs more room, into two.
            children![count.side(Side::Right).fitting(72.5, 16.0)],
        ));
        let microphone = if lobby.voice_chat {
            "microphone"
        } else {
            "no_microphone"
        };
        row.spawn((Picture(microphone), placed(170.0, 7.0, 35.0, 35.0)));
        let (state, color) = match lobby.state {
            LobbyState::Waiting => ("Lobby", WAITING_LOBBY),
            LobbyState::Playing => ("Playing", PLAYING_LOBBY),
            LobbyState::Strange => ("HACKED LOBBY", PLAYING_LOBBY),
        };
        row.spawn((
            placed(205.0, 0.0, 113.8, 50.0),
            children![Caption::new(state, 26.0, color).within(113.8, 50.0, 18.0)],
        ));
        spawn_tag(row, lobby);
        let version = lobby.shown_version();
        let (version, color) = if right_version {
            (version, VERSION)
        } else {
            let text = "(Wrong version, try updating your game)";
            (format!("{version} {text}"), Color::srgb(1.0, 0.0, 0.0))
        };
        let version = Caption::new(version, 21.0, color).face(Face::Italic);
        row.spawn((
            placed(405.0, 0.0, 317.8, 50.0),
            children![version.fitting(317.8, 14.0)],
        ));
        let title = Caption::new(&lobby.name, 30.0, Color::WHITE);
        row.spawn((
            Node {
                overflow: Overflow::clip(),
                ..placed(99.0, 33.0, 627.8, 47.0)
            },
            children![title.fitting(620.0, 20.0)],
        ));
        if right_version {
            let action = Action::Join {
                lobby: lobby.id,
                host: lobby.host,
            };
            row.spawn((
                placed(740.0, 7.5, 110.0, 65.0),
                children![button(action, "Join", [110.0, 65.0], 40.0, BLUE)],
            ));
        }
    });
}

fn spawn_tag(row: &mut ChildSpawnerCommands, lobby: &LobbyInfo) {
    let (text, color) = if lobby.reduced {
        ("Modified", REDUCED)
    } else {
        ("Default", COMPLETE)
    };
    let tag = Node {
        flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::Center,
        ..placed(313.0, 11.0, 80.0, 30.0)
    };
    let mut tag = row.spawn((
        ChoiceTag { lobby: lobby.id },
        Hovered::default(),
        tag,
        BackgroundColor(color),
    ));
    tag.with_children(|tag| {
        let size = if lobby.reduced { 14.0 } else { 18.0 };
        tag.spawn(Caption::new(text, size, Color::WHITE).shadowed());
        if lobby.reduced {
            tag.spawn(Caption::new("(Hover for info)", 9.0, Color::WHITE).shadowed());
        }
    });
}

/// `MenuUiServerListingGameModesAndMapsInfo`: a list beside the window.
fn show_choice_info(
    mut commands: Commands,
    list: Res<ServerList>,
    tags: Query<(&ChoiceTag, &Hovered), Changed<Hovered>>,
    infos: Query<Entity, With<ChoiceInfo>>,
) {
    let mut pointed = None;
    for (tag, hovered) in &tags {
        for info in &infos {
            commands.entity(info).try_despawn();
        }
        if hovered.get() {
            pointed = list.lobbies.iter().find(|lobby| lobby.id == tag.lobby);
        }
    }
    let Some(lobby) = pointed else { return };
    let header = |text: &str| {
        let text = Caption::new(text, 24.0, Color::WHITE).face(Face::Regular);
        (centered(400.0, 30.0), children![text])
    };
    let info = Node {
        padding: UiRect::axes(unit(20.0), unit(10.0)),
        ..column(440.0, 800.0, 4.0)
    };
    commands
        .spawn((
            ChoiceInfo,
            DespawnOnExit(Panel::Browser),
            GlobalZIndex(LAYER + 1),
            placed(1460.0, 140.0, 440.0, 800.0),
        ))
        .with_children(|place| {
            place
                .spawn((info, BackgroundColor(rgb(0x282835))))
                .with_children(|info| {
                    if lobby.maps.is_empty() && lobby.modes.is_empty() {
                        info.spawn(header("All Modes and Maps are active"));
                        return;
                    }
                    let modes = MODES.iter().zip(&lobby.modes);
                    let modes = modes.filter(|(mode, _)| !mode.kind.is_free_play());
                    info.spawn(header("Game Modes"));
                    spawn_names(info, modes.map(|(mode, on)| (mode.name, *on)));
                    info.spawn(header("Maps"));
                    let maps = MAPS.iter().zip(&lobby.maps);
                    spawn_names(info, maps.map(|(map, on)| (map.name, *on)));
                });
        });
}

fn spawn_names<'a>(info: &mut ChildSpawnerCommands, names: impl Iterator<Item = (&'a str, bool)>) {
    let grid = Node {
        flex_wrap: FlexWrap::Wrap,
        column_gap: unit(10.0),
        row_gap: unit(1.0),
        width: unit(400.0),
        ..default()
    };
    info.spawn(grid).with_children(|grid| {
        for (name, on) in names {
            let color = if on { CHOICE_ON } else { CHOICE_OFF };
            let name = Caption::new(name, 14.0, color).fitting(190.0, 10.0);
            grid.spawn((sized(190.0, 16.0), children![name]));
        }
    });
}

fn show_missing_maps(art: Res<Art>, mut lines: Query<&mut Caption, With<MissingMaps>>) {
    let text = match (art.missing_maps(), art.unreadable_maps()) {
        (0, 0) => String::new(),
        (0, unreadable) => format!(
            "{unreadable} of Crab Game's maps cannot be read, so rounds on them cannot be \
             played. The console says why."
        ),
        (missing, _) => format!(
            "Reading Crab Game's maps for the first time: {missing} left. Rounds on them start \
             late until then."
        ),
    };
    for mut line in &mut lines {
        Caption::set(&mut line, &text, white(0.7));
    }
}

#[allow(clippy::too_many_arguments)]
fn act(
    mut presses: Presses<Action>,
    mut submitted: MessageReader<Submitted>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut list: ResMut<ServerList>,
    mut panel: ResMut<NextState<Panel>>,
    mut picker: ResMut<MapPickerState>,
    mut service: ResMut<Service>,
    mut notices: ResMut<Notices>,
    mut typing: ResMut<Typing>,
    mut wishes: MessageWriter<Travel>,
    code: Query<(Entity, &Field), With<CodeField>>,
) {
    let mut actions = presses.read();
    if submitted.read().any(|field| code.contains(field.0)) {
        actions.push(Action::JoinCode);
    }
    if keys.clear_just_pressed(KeyCode::Escape) {
        actions.push(Action::Close);
    }
    for action in actions {
        match action {
            Action::Close => panel.set(Panel::Closed),
            Action::ShowList => {}
            Action::ExploreMaps => {
                panel.set(Panel::Closed);
                open_map_picker(&mut picker);
            }
            Action::Refresh => match service.connect() {
                Ok(service) => {
                    list.lobbies.clear();
                    list.is_searching = true;
                    service.lock().search(&list.search);
                }
                Err(error) => notices.tell("Steam", error),
            },
            Action::Switch(choice) => {
                let on = choice.of(&mut list.search);
                *on = !*on;
            }
            Action::Join { lobby, host } => {
                if host == HostKind::Unmodified {
                    notices.show(journey::ask_about_host(lobby));
                } else {
                    wishes.write(Travel::Join {
                        lobby,
                        agreed: false,
                    });
                }
            }
            Action::JoinCode => {
                typing.0 = None;
                let text = code.iter().next().map(|(_, field)| field.text.trim());
                match text.and_then(|text| text.parse().ok()) {
                    Some(lobby) => {
                        wishes.write(Travel::Join {
                            lobby,
                            agreed: false,
                        });
                    }
                    None => notices.tell(
                        "Lobby Error",
                        "Couldn't find lobby. Make sure it's a valid lobbyID from someone",
                    ),
                }
            }
        }
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<ServerList>()
        .add_systems(OnEnter(Panel::Browser), open)
        .add_systems(
            PreUpdate,
            act.in_set(WindowInput::Windows)
                .run_if(in_state(Panel::Browser)),
        )
        .add_systems(
            Update,
            (
                hear,
                (
                    show_choices.run_if(resource_changed::<ServerList>),
                    show_rows,
                    show_choice_info,
                    show_missing_maps,
                )
                    .chain()
                    .run_if(in_state(Panel::Browser)),
            )
                .chain(),
        );
}
