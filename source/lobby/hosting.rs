//! The window for a lobby of one's own (`CreateLobby`): its name and size, the maps and modes
//! to draw from, or one map to practice on.

use super::{
    Panel, WindowInput,
    art::{Art, Picture, thumbnail},
    field::{Field, spawn_field},
    journey::Travel,
    kit::{
        BLUE, GAP, PINK, Presses, Slider, WINDOW, arrow_button, black, button, centered,
        close_button, column, covering, placed, screen, scroll_view, shown, sized, slider, tab,
        tick_box, white,
    },
};
use crate::{
    AppMode,
    ui::{
        caption::{Caption, Face, Side},
        fade::{FadeState, TransitionTarget},
        hover::HoverBgTint,
        menu::unit,
    },
};
use bevy::{
    ecs::hierarchy::ChildSpawnerCommands,
    picking::{Pickable, hover::Hovered},
    prelude::*,
};
use fps_controller::net::{
    host::HostSettings,
    lobby::{MAX_PLAYERS, Visibility as LobbyType},
    tables::{MAPS, MODES},
};

const LAYER: i32 = 30;
/// `LobbyName` in Steam's lobby data has no limit of its own.
const LONGEST_NAME: usize = 60;
const FEWEST_PLAYERS: u32 = 2;
/// `GridLayoutGroup.m_CellSize` of the map pictures.
const TILE: [f32; 2] = [118.8, 66.825];

/// What the player has chosen. It lasts until the program ends, as in the original.
#[derive(Resource)]
pub struct Hosting {
    pub settings: HostSettings,
    visibility: LobbyType,
    practice_map: i32,
    page: Page,
}

impl Hosting {
    pub fn show_maps(&mut self) {
        self.page = Page::Choice;
    }

    pub fn show_practice(&mut self) {
        self.page = Page::Practice;
    }
}

impl Default for Hosting {
    fn default() -> Self {
        Self {
            settings: HostSettings::default(),
            // The original starts with `Public`. Strangers should not end up in the first
            // lobby that somebody opens to try this out.
            visibility: LobbyType::default(),
            practice_map: 0,
            page: Page::Settings,
        }
    }
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Settings,
    Choice,
    Practice,
}

#[derive(Component, Debug, Clone, Copy)]
enum Action {
    Close,
    Turn(Page),
    /// Goes through the kinds of lobbies.
    OtherType(isize),
    VoiceChat,
    Map(usize),
    Mode(usize),
    PracticeMap(usize),
    Create,
    StartPractice,
    /// The dorm without other people, and with everything that only works there.
    PlayAlone,
}

#[derive(Component)]
struct NameField;

#[derive(Component)]
struct TypeText;

#[derive(Component)]
struct PlayersSlider;

#[derive(Component)]
struct PlayersText;

/// What a mark in the window stands for.
#[derive(Component, Debug, Clone, Copy)]
enum Mark {
    VoiceChat,
    /// Lies over the picture of a map that is switched off.
    MapOff(usize),
    Mode(usize),
    /// Lies over the maps that the player does not practice on.
    NotPracticed(usize),
}

impl Mark {
    fn is_shown(self, hosting: &Hosting) -> bool {
        match self {
            Self::VoiceChat => hosting.settings.proximity_chat,
            Self::MapOff(map) => !hosting.settings.maps[map],
            Self::Mode(mode) => hosting.settings.modes[mode],
            Self::NotPracticed(map) => hosting.practice_map != map as i32,
        }
    }
}

fn type_name(visibility: LobbyType) -> &'static str {
    match visibility {
        LobbyType::Private => "LobbyCodeOnly",
        LobbyType::Friends => "Friends",
        LobbyType::Public => "Public",
    }
}

fn next_type(visibility: LobbyType, step: isize) -> LobbyType {
    const TYPES: [LobbyType; 3] = [LobbyType::Private, LobbyType::Friends, LobbyType::Public];
    let place = TYPES.iter().position(|other| *other == visibility);
    let next = place.unwrap_or_default().saturating_add_signed(step);
    TYPES[next.min(TYPES.len() - 1)]
}

fn open(mut commands: Commands, mut art: ResMut<Art>, mut hosting: ResMut<Hosting>) {
    art.ask();
    hosting.set_changed();
    commands
        .spawn((DespawnOnExit(Panel::Hosting), screen(LAYER)))
        .with_children(|root| {
            let window = Node {
                position_type: PositionType::Relative,
                ..column(1000.0, 850.0, 0.0)
            };
            root.spawn((window, BackgroundColor(WINDOW)))
                .with_children(|window| fill_window(window, &hosting));
        });
}

fn fill_window(window: &mut ChildSpawnerCommands, hosting: &Hosting) {
    let tabs = [
        (Page::Settings, "Settings", 32.0),
        (Page::Choice, "Maps & Modes", 25.6),
        (Page::Practice, "Practice", 25.6),
    ];
    window
        .spawn(placed(GAP, GAP, 450.0, 80.0))
        .with_children(|header| {
            for (page, text, letters) in tabs {
                header.spawn(tab(Action::Turn(page), text, 150.0, letters, black(0.2)));
            }
        });
    window.spawn((
        placed(950.0, 15.0, 35.0, 35.0),
        children![close_button(Action::Close)],
    ));
    window
        .spawn((
            Page::Settings,
            placed(GAP, 100.0, 980.0, 675.0),
            BackgroundColor(black(0.2)),
        ))
        .with_children(|page| fill_settings(page, hosting));
    let choice = Node {
        flex_direction: FlexDirection::Column,
        row_gap: unit(GAP),
        ..placed(GAP, 100.0, 980.0, 675.0)
    };
    window
        .spawn((Page::Choice, choice))
        .with_children(fill_choice);
    window
        .spawn((Page::Practice, placed(GAP, 100.0, 980.0, 675.0)))
        .with_children(|page| {
            map_grid(page, 675.0, |map| {
                (Action::PracticeMap(map), Mark::NotPracticed(map))
            });
        });
    let footer = Node {
        column_gap: unit(15.0),
        ..placed(GAP, 785.0, 980.0, 55.0)
    };
    window.spawn((
        footer,
        children![
            (
                Page::Choice,
                Footer,
                button(Action::Create, "Create", [151.9, 55.0], 40.0, BLUE),
            ),
            (
                Page::Practice,
                Footer,
                button(
                    Action::StartPractice,
                    "Start Practice",
                    [279.5, 55.0],
                    39.65,
                    PINK
                ),
            ),
            button(
                Action::PlayAlone,
                "Play Alone in the Dorm",
                [400.0, 55.0],
                34.0,
                WINDOW
            ),
        ],
    ));
}

/// A button at the bottom that belongs to one page, or to all pages but that one.
#[derive(Component)]
struct Footer;

fn row(height: f32) -> impl Bundle {
    (
        Node {
            justify_content: JustifyContent::SpaceBetween,
            padding: UiRect::axes(unit(15.0), unit(5.0)),
            ..sized(900.0, height)
        },
        BackgroundColor(black(0.298)),
    )
}

fn fill_settings(page: &mut ChildSpawnerCommands, hosting: &Hosting) {
    let label = |text: &str| Caption::new(text, 40.0, Color::WHITE);
    let rows = Node {
        padding: UiRect::all(unit(15.0)),
        ..column(930.0, 675.0, 10.0)
    };
    page.spawn(rows).with_children(|rows| {
        rows.spawn(row(50.0)).with_children(|row| {
            row.spawn(label("Server Name"));
            let field = Field::new(&hosting.settings.name, LONGEST_NAME, 24.0, Color::WHITE);
            let place = Node {
                padding: UiRect::axes(unit(10.0), unit(3.0)),
                ..sized(400.0, 40.0)
            };
            spawn_field(row, NameField, field, place, black(0.4));
        });
        rows.spawn(row(50.0)).with_children(|row| {
            row.spawn(label("Lobby Type"));
            row.spawn(sized(404.4, 40.0)).with_children(|place| {
                place.spawn(arrow_button(Action::OtherType(-1), true));
                let text = Caption::new(type_name(hosting.visibility), 40.0, Color::WHITE);
                place.spawn((centered(306.3, 40.0), children![(TypeText, text)]));
                place.spawn(arrow_button(Action::OtherType(1), false));
            });
        });
        rows.spawn(row(118.1)).with_children(|row| {
            let small = "Voice chat uses a lot of bandwidth. If you have a bad internet \
                         connection,\nand experience lag when hosting a server, uncheck this \
                         option.";
            row.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                children![
                    label("Proxmity- / Voice Chat"),
                    Caption::new(small, 20.0, Color::WHITE),
                ],
            ));
            row.spawn((
                Action::VoiceChat,
                Hovered::default(),
                Picture("ring"),
                Node {
                    margin: UiRect::right(unit(10.0)),
                    ..centered(40.0, 40.0)
                },
                children![(Mark::VoiceChat, Picture("disc"), sized(20.0, 20.0))],
            ));
        });
        rows.spawn(row(50.0)).with_children(|row| {
            row.spawn(label("Max Players"));
            let place = Node {
                justify_content: JustifyContent::SpaceBetween,
                ..sized(345.0, 40.0)
            };
            row.spawn(place).with_children(|place| {
                let most = MAX_PLAYERS as f32;
                let players = Slider {
                    value: hosting.settings.max_players as f32,
                    least: FEWEST_PLAYERS as f32,
                    most,
                    step: 1.0,
                };
                slider(place, PlayersSlider, players);
                let number = hosting.settings.max_players.to_string();
                place.spawn((
                    centered(90.0, 40.0),
                    BackgroundColor(black(0.502)),
                    children![(PlayersText, Caption::new(number, 36.0, Color::WHITE))],
                ));
            });
        });
        // Not in the original: other players have to know what kind of program this is.
        let note = "Lobbies of this program are listed for players with modified games, because \
                    it is not the original. Tell your guests before you invite them.";
        rows.spawn(
            Caption::new(note, 20.0, white(0.7))
                .face(Face::Regular)
                .wrapped(900.0),
        );
    });
}

fn fill_choice(page: &mut ChildSpawnerCommands) {
    let grid = Node {
        flex_wrap: FlexWrap::Wrap,
        align_content: AlignContent::Center,
        padding: UiRect::all(unit(5.0)),
        column_gap: unit(5.0),
        row_gap: unit(5.0),
        ..sized(980.0, 150.0)
    };
    page.spawn((grid, BackgroundColor(black(0.2))))
        .with_children(|grid| {
            for (number, mode) in MODES.iter().enumerate() {
                if mode.kind.is_free_play() {
                    continue;
                }
                let name = Caption::new(mode.name, 16.0, Color::WHITE).face(Face::Regular);
                grid.spawn((
                    Action::Mode(number),
                    Hovered::default(),
                    BackgroundColor(black(0.298)),
                    Node {
                        padding: UiRect::left(unit(5.0)),
                        column_gap: unit(5.0),
                        ..sized(188.0, 30.0)
                    },
                    children![
                        tick_box(Mark::Mode(number), 20.0, 20.0, true),
                        name.fitting(150.0, 10.0),
                    ],
                ));
            }
        });
    map_grid(page, 515.0, |map| (Action::Map(map), Mark::MapOff(map)));
}

/// The pictures of all maps in rows of seven (`CreateLobbyPractice.MakeMapButtons`
/// `0x16041A0`). `parts` says what a click on one does, and when its picture is dark.
pub fn map_grid<A: Component, M: Bundle>(
    parent: &mut ChildSpawnerCommands,
    height: f32,
    parts: impl Fn(usize) -> (A, M),
) {
    let [tile_width, tile_height] = TILE;
    let content = Node {
        flex_wrap: FlexWrap::Wrap,
        width: unit(930.0),
        padding: UiRect::all(unit(15.0)),
        column_gap: unit(10.0),
        row_gap: unit(8.0),
        flex_shrink: 0.0,
        ..default()
    };
    parent
        .spawn((sized(980.0, height), BackgroundColor(black(0.2))))
        .with_children(|place| {
            scroll_view(place, [980.0, height], black(0.2), content, |grid| {
                for (number, map) in MAPS.iter().enumerate() {
                    let (action, mark) = parts(number);
                    let name = Caption::new(map.name.replace("Small", "(S)"), 18.0, Color::WHITE);
                    let bottom = Node {
                        align_items: AlignItems::FlexEnd,
                        justify_content: JustifyContent::Center,
                        ..covering()
                    };
                    grid.spawn((
                        action,
                        Hovered::default(),
                        Picture("thumbnails"),
                        thumbnail(number),
                        HoverBgTint::auto(Color::WHITE),
                        sized(tile_width, tile_height),
                        children![
                            (
                                Pickable::IGNORE,
                                bottom,
                                children![
                                    name.side(Side::Middle)
                                        .shadowed()
                                        .fitting(tile_width - 2.0, 9.0)
                                ],
                            ),
                            (
                                mark,
                                Pickable::IGNORE,
                                BackgroundColor(black(0.4)),
                                covering(),
                            ),
                        ],
                    ));
                }
            });
        });
}

/// Brings the marks, the texts and the pages of the window in line with the choice.
fn show_choice(
    hosting: Res<Hosting>,
    mut marks: Query<(&Mark, &mut Visibility)>,
    mut pages: Query<(&Page, &mut Node, Has<Footer>)>,
    mut texts: Query<&mut Caption, With<TypeText>>,
    mut numbers: Query<&mut Caption, (With<PlayersText>, Without<TypeText>)>,
) {
    for (mark, mut visibility) in &mut marks {
        visibility.set_if_neq(shown(mark.is_shown(&hosting)));
    }
    for (page, mut node, in_footer) in &mut pages {
        // Both other pages lead to the same button.
        let is_open = if in_footer {
            (*page == Page::Practice) == (hosting.page == Page::Practice)
        } else {
            *page == hosting.page
        };
        let display = if is_open {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for mut text in &mut texts {
        Caption::set(&mut text, type_name(hosting.visibility), Color::WHITE);
    }
    for mut number in &mut numbers {
        let players = hosting.settings.max_players.to_string();
        Caption::set(&mut number, &players, Color::WHITE);
    }
}

/// `MenuUiCreateLobbyGameModesAndMaps` `0xED97F0`: with Shift, only the clicked one stays on.
fn switch(all: &mut [bool], clicked: usize, only_this: bool) {
    if only_this {
        all.fill(false);
    }
    all[clicked] = !all[clicked];
}

#[allow(clippy::type_complexity)]
fn act(
    mut presses: Presses<Action>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut hosting: ResMut<Hosting>,
    mut panel: ResMut<NextState<Panel>>,
    mut wishes: MessageWriter<Travel>,
    mut fade: ResMut<FadeState>,
    (names, sliders): (
        Query<&Field, (With<NameField>, Changed<Field>)>,
        Query<&Slider, (With<PlayersSlider>, Changed<Slider>)>,
    ),
) {
    for name in &names {
        if hosting.settings.name != name.text {
            hosting.settings.name.clone_from(&name.text);
        }
    }
    for slider in &sliders {
        let players = slider.value as u32;
        if hosting.settings.max_players != players {
            hosting.settings.max_players = players;
        }
    }
    let only_this = keys.pressed(KeyCode::ShiftLeft);
    let mut actions = presses.read();
    if keys.clear_just_pressed(KeyCode::Escape) {
        actions.push(Action::Close);
    }
    for action in actions {
        match action {
            Action::Close => panel.set(Panel::Closed),
            Action::Turn(page) => hosting.page = page,
            Action::OtherType(step) => {
                hosting.visibility = next_type(hosting.visibility, step);
            }
            Action::VoiceChat => hosting.settings.proximity_chat ^= true,
            Action::Map(map) => switch(&mut hosting.settings.maps, map, only_this),
            Action::Mode(mode) => {
                // The two modes without a box always count as on.
                switch(&mut hosting.settings.modes, mode, only_this);
                for (on, mode) in hosting.settings.modes.iter_mut().zip(&MODES) {
                    *on |= mode.kind.is_free_play();
                }
            }
            Action::PracticeMap(map) => hosting.practice_map = map as i32,
            Action::Create => {
                panel.set(Panel::Closed);
                wishes.write(Travel::Host {
                    visibility: hosting.visibility,
                    settings: Box::new(hosting.settings.clone()),
                });
            }
            Action::StartPractice => {
                panel.set(Panel::Closed);
                wishes.write(Travel::Practice {
                    map: hosting.practice_map,
                });
            }
            Action::PlayAlone => {
                panel.set(Panel::Closed);
                fade.start_transition(TransitionTarget::Mode(AppMode::Dorm));
            }
        }
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<Hosting>()
        .add_systems(OnEnter(Panel::Hosting), open)
        .add_systems(
            PreUpdate,
            act.in_set(WindowInput::Windows)
                .run_if(in_state(Panel::Hosting)),
        )
        .add_systems(
            Update,
            show_choice
                .run_if(resource_changed::<Hosting>)
                .run_if(in_state(Panel::Hosting)),
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_leaves_only_the_clicked_map_on() {
        let mut maps = [true; 4];
        switch(&mut maps, 1, false);
        assert_eq!(maps, [true, false, true, true]);
        switch(&mut maps, 2, true);
        assert_eq!(maps, [false, false, true, false]);
        switch(&mut maps, 2, false);
        assert_eq!(maps, [false; 4]);
    }

    #[test]
    fn the_kinds_of_lobbies_have_ends() {
        assert_eq!(next_type(LobbyType::Private, -1), LobbyType::Private);
        assert_eq!(next_type(LobbyType::Private, 1), LobbyType::Friends);
        assert_eq!(next_type(LobbyType::Public, 1), LobbyType::Public);
    }
}
