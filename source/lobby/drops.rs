//! The list at the right side of the win screen with what Steam has given to the players
//! (`WinScreenUiDropAlerts`, `WinScreenUiDropAlert`). It is there as long as the win screen is,
//! also when there is nothing in it.
//!
//! All places and sizes come from `GameUI/DropAlerts` in `level55` and from the prefab
//! `DropAlertPrefab`.

use super::{
    art::{Art, Good, Picture},
    effects::{DROP, Speaker},
    goods::{rarity_color, specials},
    hud::approach,
    is_online,
    kit::{
        WINDOW, black, column, glass, placed, rgb, scroll_handle, scroll_window, sized, spawn_shade,
    },
    service::Service,
    winner::Ceremony,
};
use crate::{
    AppMode,
    ui::{
        caption::{Caption, Face, STAR},
        menu::unit,
    },
};
use bevy::{ecs::hierarchy::ChildSpawnerCommands, picking::Pickable, prelude::*};
use fps_controller::{
    net::{client::News, loot::Loot, round::Effect},
    online::{Online, OnlineNews},
};
use std::collections::VecDeque;

/// The same as that of the chat, which belongs to the same canvas.
const LAYER: i32 = 10;
/// `timeBetweenAlerts`: seconds between two entries.
const PAUSE: f32 = 0.4;
/// `MoveAlert`: an entry comes from so far to the right.
const COMES_FROM: f32 = 350.0;
/// How fast it comes, and when it is there.
const RATE: f32 = 10.0;
const NEARLY: f32 = 0.05;
/// So many entries wait at most. Everybody in the largest lobby can have got two by the end of a
/// game; more come only from a changed host.
const MOST_WAITING: usize = 80;
/// And so many stand in the list.
const MOST_SHOWN: usize = 80;
/// Longer names are cut (`SetItem` `0x11DDA30`).
const LONGEST_NAME: usize = 12;

const OWN: Color = rgb(0x74CFE9);
const FRIEND: Color = rgb(0x68E17F);
const SOMEBODY: Color = Color::WHITE;

const LIST: [f32; 2] = [270.0, 1000.0];
const ENTRY: [f32; 2] = [216.7, 110.0];
const HEADER: f32 = 34.0;
/// The box with the picture, its edge and the picture.
const BOX: [f32; 2] = [78.1, 62.2];
const EDGE: f32 = 1.32;
const PICTURE: f32 = 59.6;
const BEHIND_PICTURE: Color = rgb(0x373737);
/// Size and gap of the bar, which the original shows one and a half times as large.
const BAR: [f32; 2] = [24.0, 948.0];
const BAR_GAP: f32 = 3.16;

/// Something that a player has got.
struct Gift {
    name: String,
    color: Color,
    loot: Loot,
}

/// What is not in the list yet (`dropQueue`).
#[derive(Resource, Default)]
struct Drops {
    waiting: VecDeque<Gift>,
    /// Seconds until the next one may come.
    pause: f32,
}

/// The entries stand below each other in here.
#[derive(Component)]
struct List;

/// An entry on its way to its place.
#[derive(Component)]
struct Arrival(f32);

/// `ClientHandle.ReceiveOtherPlayerDrop` `0xD40540`.
fn hear(
    online: Res<Online>,
    service: Res<Service>,
    mut news: MessageReader<OnlineNews>,
    mut drops: ResMut<Drops>,
) {
    for OnlineNews(item) in news.read() {
        let News::Round(Effect::GotDrop { player, loot }) = item else {
            continue;
        };
        if drops.waiting.len() >= MOST_WAITING {
            continue;
        }
        let player = *player;
        let is_friend = || {
            service
                .get()
                .is_some_and(|steam| steam.lock().knows(player))
        };
        let color = if player == online.me() {
            OWN
        } else if is_friend() {
            FRIEND
        } else {
            SOMEBODY
        };
        drops.waiting.push_back(Gift {
            name: online.link().name(player),
            color,
            loot: loot.clone(),
        });
    }
}

fn spawn_list(mut commands: Commands) {
    let [width, height] = LIST;
    let place = Node {
        left: auto(),
        right: px(0),
        ..placed(0.0, 40.0, width, height)
    };
    let content = Node {
        height: auto(),
        padding: UiRect::vertical(unit(30.0)).with_left(unit(31.65)),
        ..column(width, 0.0, 10.0)
    };
    let list = (
        DespawnOnExit(AppMode::WinScreen),
        GlobalZIndex(LAYER),
        place,
        BackgroundColor(glass(rgb(0x2E3133), 0.251)),
    );
    commands.spawn(list).with_children(|parts| {
        let window = scroll_window(column(width, height, 0.0), 50.0);
        let view = parts.spawn(window).with_child((List, content)).id();
        let [width, height] = BAR;
        parts
            .spawn((
                placed(4.0, 26.0, width, height),
                BackgroundColor(black(0.298)),
            ))
            .with_child(scroll_handle(view, BAR, BAR_GAP, black(0.604)));
    });
}

/// `MakeAlert` `0xDE53D0` and `NextAlert` `0xDEB5E0`. The first one waits until the curtain opens.
fn show_next(
    mut commands: Commands,
    time: Res<Time<Real>>,
    (art, ceremony): (Res<Art>, Option<Res<Ceremony>>),
    mut drops: ResMut<Drops>,
    lists: Query<(Entity, Option<&Children>), With<List>>,
    mut speaker: Speaker,
) {
    let has_begun = |ceremony: Res<Ceremony>| ceremony.seconds().is_some_and(|time| time > 0.0);
    let Ok((list, entries)) = lists.single() else {
        return;
    };
    drops.pause -= time.delta_secs();
    let is_full = entries.is_some_and(|entries| entries.len() >= MOST_SHOWN);
    if drops.pause > 0.0 || is_full || !ceremony.is_some_and(has_begun) {
        return;
    }
    while let Some(gift) = drops.waiting.pop_front() {
        // The original ignores what it does not know, too.
        if let Some(good) = art.good(gift.loot.item) {
            commands
                .entity(list)
                .with_children(|list| spawn_entry(list, &gift, good));
            speaker.play(DROP);
            drops.pause = PAUSE;
            return;
        }
    }
}

fn spawn_entry(list: &mut ChildSpawnerCommands, gift: &Gift, good: &Good) {
    let [width, height] = ENTRY;
    let name: String = gift.name.chars().take(LONGEST_NAME).collect();
    let header = Caption::new(format!("{name} received a drop!"), 20.0, gift.color);
    let entry = (
        Arrival(COMES_FROM),
        Pickable::IGNORE,
        UiTransform::from_xy(unit(COMES_FROM), px(0)),
        column(width, height, 0.0),
        BackgroundColor(WINDOW),
    );
    list.spawn(entry).with_children(|entry| {
        entry.spawn((
            Pickable::IGNORE,
            Node {
                justify_content: JustifyContent::Center,
                ..sized(width, HEADER)
            },
            BackgroundColor(black(0.298)),
            children![header.face(Face::Black).fitting(width, 14.0)],
        ));
        entry
            .spawn((Pickable::IGNORE, sized(width, height - HEADER)))
            .with_children(|body| spawn_good(body, &gift.loot, good));
    });
}

/// `CosmeticItemUi`: the picture of a thing in a box, its name and what is special about it.
fn spawn_good(body: &mut ChildSpawnerCommands, loot: &Loot, good: &Good) {
    let color = rarity_color(good.rarity);
    let [width, height] = BOX;
    let inner = [width, height].map(|side| side - 2.0 * EDGE);
    let edge = (
        Pickable::IGNORE,
        placed(20.0, 6.8, width, height),
        BackgroundColor(color),
    );
    body.spawn(edge).with_children(|edge| {
        let inside = (
            Pickable::IGNORE,
            placed(EDGE, EDGE, inner[0], inner[1]),
            BackgroundColor(BEHIND_PICTURE),
        );
        edge.spawn(inside).with_children(|inside| {
            spawn_shade(inside, "dark_edge", 0.251);
            inside.spawn((
                Picture("goods"),
                good.picture(),
                Pickable::IGNORE,
                placed(0.5 * (inner[0] - PICTURE), 0.0, PICTURE, PICTURE),
            ));
        });
    });
    let name = Caption::new(format!("{}{STAR}", good.name), 17.05, color);
    body.spawn((
        Pickable::IGNORE,
        placed(103.3, 17.8, 105.3, 20.0),
        children![name.shadowed().fitting(105.3, 12.0)],
    ));
    // More than one line runs into the name, as in the original.
    let specials = specials(loot);
    if !specials.is_empty() {
        let text = Caption::spans(specials, 12.0).face(Face::Item).rimmed();
        let text = text.spaced(Vec2::new(0.0, -0.2));
        body.spawn((
            Pickable::IGNORE,
            Node {
                align_items: AlignItems::FlexStart,
                ..placed(103.3, 0.5, 106.7, 53.0)
            },
            children![text.within(106.7, 53.0, 6.0)],
        ));
    }
}

/// `MoveAlert.Update` `0x12D86A0`.
fn move_in(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut entries: Query<(Entity, &mut Arrival, &mut UiTransform)>,
) {
    for (entry, mut arrival, mut place) in &mut entries {
        arrival.0 = approach(arrival.0, 0.0, RATE, time.delta_secs());
        if arrival.0 < NEARLY {
            arrival.0 = 0.0;
            commands.entity(entry).remove::<Arrival>();
        }
        place.translation.x = unit(arrival.0);
    }
}

/// Nobody hears any more about what has not been shown (`OnDestroy` `0xDE56A0`).
fn forget(mut drops: ResMut<Drops>) {
    *drops = Drops::default();
}

pub fn install(app: &mut App) {
    app.init_resource::<Drops>()
        .add_systems(OnEnter(AppMode::WinScreen), spawn_list)
        .add_systems(
            Update,
            (
                hear.run_if(is_online),
                (show_next, move_in)
                    .chain()
                    .run_if(in_state(AppMode::WinScreen)),
                forget.run_if(resource_removed::<Online>),
            )
                .chain(),
        )
        .add_systems(OnExit(AppMode::WinScreen), forget);
}
