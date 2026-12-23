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
            GAP, Presses, WINDOW, black, button, centered, column, placed, rgb, screen,
            scroll_view, sized,
        },
        pause::Pause,
        portraits::PortraitOf,
    },
    settings::ui::SettingsUiState,
    ui::{
        caption::{Caption, Face, Side},
        menu::unit,
    },
};
use bevy::{
    ecs::hierarchy::ChildSpawnerCommands,
    picking::{
        Pickable,
        hover::Hovered,
        pointer::{PointerId, PointerLocation},
    },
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
/// The original's window is not quite in the middle of the screen.
const OFF_CENTER: [f32; 2] = [-1.465, 1.314];
/// Width of everything inside the window.
const INNER: f32 = WIDTH - 2.0 * GAP;
/// Seconds between two looks at the players, and at their number.
const LIST: f32 = 7.0;
const COUNT: f32 = 1.0;
/// Width and height of the window that manages a player.
const MANAGER: [f32; 2] = [190.0, 200.0];

/// One line of the list (`PlayerListing`), which is as wide as the list without its scroll bar.
/// Its parts stand one behind the other: 15 to the first one, and 10 between two of them.
const LINE: [f32; 2] = [INNER - 80.0, 30.0];
const PICTURE: f32 = 25.0;
const PICTURE_LEFT: f32 = 15.0;
/// Left end and width of the texts, and the left end of the button.
const NAME: [f32; 2] = [PICTURE_LEFT + PICTURE + 10.0, 430.0];
const SCORE: [f32; 2] = [NAME[0] + NAME[1] + 10.0, 195.0];
const PING: [f32; 2] = [SCORE[0] + SCORE[1] + 10.0, 121.74];
const BUTTON_LEFT: f32 = PING[0] + PING[1] + 10.0;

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

/// What somebody can do to another player. Only the host can send them away.
#[derive(Component, Debug, Clone, Copy)]
enum Action {
    Manage(PlayerId),
    Kick(PlayerId),
    Ban(PlayerId),
    /// Only this player does not hear them any more, or hears them again.
    Mute(PlayerId),
}

/// The small window for one player, and its upper left corner.
#[derive(Component)]
struct Manager(Vec2);

impl Manager {
    /// Its lower right corner lies on the middle of the button that opens it
    /// (`ManagePlayerListing.SetPlayer` `0xE048D0`).
    fn beside(button: Vec2) -> Self {
        Self((button - Vec2::from(MANAGER)).max(Vec2::ZERO))
    }

    fn contains(&self, point: Vec2) -> bool {
        Rect::from_corners(self.0, self.0 + Vec2::from(MANAGER)).contains(point)
    }
}

/// One line of the list.
struct Row {
    player: PlayerId,
    name: String,
    score: &'static str,
    ping: String,
    is_grey: bool,
    /// Only players with a body have one (`PlayerListingPrefab.SetPlayer` `0x10CAD90`), and
    /// nobody who only watches (`SetSpectator` `0x10CB020`).
    has_picture: bool,
}

/// Players with a body come first, the last member of the lobby at the top, because
/// `PlayerList.UpdateList` `0x14501D0` moves one after the other there. Then come the others.
fn arrange(members: Vec<PlayerId>, has_body: impl Fn(PlayerId) -> bool) -> Vec<PlayerId> {
    let (mut players, others): (Vec<_>, Vec<_>) = members.into_iter().partition(|id| has_body(*id));
    players.reverse();
    players.extend(others);
    players
}

/// Nobody's name and picture is hidden here, not even in streamer mode
/// (`PlayerManager.SetPlayer` `0xEE08E0`).
fn rows(online: &Online, round: &Round) -> Vec<Row> {
    let link = online.link();
    let mut members = link.members();
    members.retain(|id| online.lists(*id));
    let members = arrange(members, |id| round.player(id).is_some()).into_iter();
    let row = |id| {
        let name = link.name(id);
        match round.player(id) {
            Some(player) => Row {
                player: id,
                name: format!("#{} {name}", player.number),
                score: if player.alive { "" } else { "Dead" },
                ping: player.ping.to_string(),
                is_grey: !player.alive,
                has_picture: true,
            },
            None => Row {
                player: id,
                name,
                score: "",
                ping: String::new(),
                is_grey: true,
                has_picture: false,
            },
        }
    };
    members.map(row).collect()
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
    let [left, top] = OFF_CENTER.map(unit);
    let window = Node {
        position_type: PositionType::Relative,
        left,
        top,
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
fn spawn_row(list: &mut ChildSpawnerCommands, row: &Row, is_other: bool) {
    let grey = rgb(0x808080);
    let [shade, tint] = if row.is_grey {
        [grey, grey]
    } else {
        [Color::BLACK, Color::WHITE]
    };
    let [width, height] = LINE;
    let square = |left| placed(left, (height - PICTURE) / 2.0, PICTURE, PICTURE);
    let place = Node {
        position_type: PositionType::Relative,
        ..sized(width, height)
    };
    list.spawn((place, BackgroundColor(shade)))
        .with_children(|line| {
            if row.has_picture {
                line.spawn((
                    PortraitOf(row.player),
                    ImageNode::solid_color(tint),
                    square(PICTURE_LEFT),
                ));
            }
            for ([left, width], text, size) in [
                (NAME, &*row.name, 26.0),
                (SCORE, row.score, 25.0),
                (PING, &*row.ping, 30.0),
            ] {
                let text = Caption::new(text, size, Color::WHITE);
                let text = text.face(Face::Regular).cut(width);
                line.spawn((placed(left, 0.0, width, height), children![text]));
            }
            // The original offers it for oneself as well, where it does nothing.
            if is_other {
                line.spawn((
                    Action::Manage(row.player),
                    Picture("more"),
                    Hovered::default(),
                    square(BUTTON_LEFT),
                ));
            }
        });
}

fn show(
    mut commands: Commands,
    time: Res<Time<Real>>,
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
            let rows = rows(&online, round);
            commands
                .entity(list)
                .despawn_related::<Children>()
                .with_children(|list| {
                    for row in &rows {
                        spawn_row(list, row, row.player != online.me());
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

/// The window goes as soon as the mouse button is down beside it (`ManagePlayerListing.Update`
/// `0xE0EC70`). On the button of another player its release opens the window for them.
fn dismiss(
    mut commands: Commands,
    mouse: Res<ButtonInput<MouseButton>>,
    pointers: Query<(&PointerId, &PointerLocation)>,
    window: Single<&Window, With<PrimaryWindow>>,
    managers: Query<(Entity, &Manager)>,
) {
    let button = MouseButton::Left;
    if !mouse.pressed(button) && !mouse.just_pressed(button) {
        return;
    }
    let mut pointers = pointers.iter().filter(|(pointer, _)| pointer.is_mouse());
    let Some(place) = pointers.find_map(|(_, place)| place.location()) else {
        return;
    };
    let pointer = place.position * 1080.0 / window.height();
    for (entity, manager) in &managers {
        if !manager.contains(pointer) {
            commands.entity(entity).despawn();
        }
    }
}

fn act(
    mut commands: Commands,
    mut presses: Presses<Action>,
    mut online: ResMut<Online>,
    window: Single<&Window, With<PrimaryWindow>>,
    buttons: Query<(&Action, &UiGlobalTransform)>,
    mut rosters: Query<(Entity, &mut Roster)>,
    managers: Query<(Entity, &Manager)>,
) {
    for action in presses.read() {
        for (manager, _) in &managers {
            commands.entity(manager).despawn();
        }
        match action {
            Action::Manage(player) => {
                let units = 1080.0 / window.physical_height() as f32;
                let of_player =
                    |action: &Action| matches!(action, Action::Manage(other) if *other == player);
                let button = buttons.iter().find(|(action, _)| of_player(action));
                let button = button.map_or(Vec2::ZERO, |(_, place)| place.translation);
                for (roster, _) in &rosters {
                    let manager = Manager::beside(button * units);
                    spawn_manager(&mut commands, roster, &online, player, manager);
                }
            }
            Action::Mute(player) => {
                let voice = online.voice_mut();
                voice.mute(player, !voice.is_muted(player));
                // The window stays and offers the opposite.
                for ((roster, _), (_, manager)) in rosters.iter().zip(&managers) {
                    let manager = Manager(manager.0);
                    spawn_manager(&mut commands, roster, &online, player, manager);
                }
            }
            Action::Kick(player) => {
                if let Some(host) = online.host() {
                    host.kick(player);
                }
                // They leave the list at once, but not after a ban (`0xE045A0`, `0xE044E0`).
                for (_, mut roster) in &mut rosters {
                    roster.lists = Every::at_once(LIST);
                }
            }
            Action::Ban(player) => {
                if let Some(host) = online.host() {
                    host.ban(player);
                }
            }
        }
    }
}

/// `ManagePlayerListing`.
fn spawn_manager(
    commands: &mut Commands,
    roster: Entity,
    online: &Online,
    player: PlayerId,
    manager: Manager,
) {
    let [width, height] = MANAGER;
    let place = Node {
        flex_direction: FlexDirection::Column,
        row_gap: unit(5.0),
        ..placed(manager.0.x, manager.0.y, width, height)
    };
    let title = Caption::new("Manage Player", 24.0, Color::WHITE).face(Face::Italic);
    let name = Caption::new(online.link().name(player), 22.0, Color::WHITE)
        .face(Face::Regular)
        .side(Side::Middle)
        .fitting(150.0, 14.0);
    let background = BackgroundColor(rgb(0x1E1E26));
    commands
        .spawn((manager, ChildOf(roster), place, background))
        .with_children(|window| {
            window.spawn((
                centered(width, 37.0),
                BackgroundColor(Color::BLACK),
                children![title],
            ));
            window.spawn((centered(150.0, 28.0), Pickable::IGNORE, children![name]));
            let mut offer = |action, text, color| {
                window.spawn(button(action, text, [150.0, 32.0], 22.0, color));
            };
            if online.is_host() {
                offer(Action::Kick(player), "Kick", rgb(0xE28E00));
                offer(Action::Ban(player), "Ban", rgb(0xD90B00));
            }
            let is_muted = online.voice().is_muted(player);
            let text = if is_muted { "Unmute" } else { "Mute" };
            offer(Action::Mute(player), text, rgb(0x1779FF));
        });
}

pub fn install(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (open_or_close, dismiss, act)
            .chain()
            .in_set(WindowInput::Windows)
            .run_if(is_online)
            .run_if(is_in_scene),
    )
    .add_systems(Update, show.run_if(is_online));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{camera::NormalizedRenderTarget, ecs::system::RunSystemOnce, picking::pointer};

    #[test]
    fn the_last_member_with_a_body_is_at_the_top() {
        let has_body = |id| id != 3 && id != 5;
        assert_eq!(arrange(vec![1, 2, 3, 4, 5], has_body), [4, 2, 1, 3, 5]);
    }

    #[test]
    fn only_those_with_a_body_have_a_picture_and_that_of_the_dead_is_grey() {
        let row = |player, is_grey, has_picture| Row {
            player,
            name: "Somebody".into(),
            score: "",
            ping: String::new(),
            is_grey,
            has_picture,
        };
        let rows = [row(1, false, true), row(2, true, true), row(3, true, false)];
        let mut world = World::new();
        let spawn = move |mut commands: Commands| {
            commands.spawn(Node::default()).with_children(|list| {
                for row in &rows {
                    spawn_row(list, row, true);
                }
            });
        };
        world.run_system_once(spawn).unwrap();
        let mut pictures = world.query::<(&PortraitOf, &ImageNode)>();
        let pictures: Vec<_> = pictures
            .iter(&world)
            .map(|(portrait, node)| (portrait.0, node.color))
            .collect();
        assert_eq!(pictures, [(1, Color::WHITE), (2, rgb(0x808080))]);
    }

    #[test]
    fn the_small_window_goes_when_the_mouse_is_pressed_beside_it() {
        let mut world = World::new();
        world.init_resource::<ButtonInput<MouseButton>>();
        world.init_resource::<pointer::PointerMap>();
        // Half as large as the interface is laid out.
        let mut window = Window::default();
        window.resolution.set(960.0, 540.0);
        world.spawn((window, PrimaryWindow));
        let manager = Manager::beside(Vec2::new(1200.0, 400.0));
        assert_eq!(manager.0, Vec2::new(1010.0, 200.0));
        let manager = world.spawn(manager).id();
        let point_at = |world: &mut World, position| {
            let target = NormalizedRenderTarget::None {
                width: 960,
                height: 540,
            };
            let location = pointer::Location { target, position };
            let pointer = (PointerId::Mouse, PointerLocation::new(location));
            world.spawn(pointer).id()
        };

        let inside = point_at(&mut world, Vec2::new(550.0, 150.0));
        let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
        mouse.press(MouseButton::Left);
        world.run_system_once(dismiss).unwrap();
        assert!(world.get_entity(manager).is_ok());

        world.despawn(inside);
        point_at(&mut world, Vec2::new(610.0, 150.0));
        let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
        mouse.reset_all();
        world.run_system_once(dismiss).unwrap();
        assert!(world.get_entity(manager).is_ok(), "only pointed at");
        let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
        mouse.press(MouseButton::Left);
        world.run_system_once(dismiss).unwrap();
        assert!(world.get_entity(manager).is_err());
    }
}
