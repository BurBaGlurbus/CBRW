//! What comes up beside a thing on the page: a box that describes it when the pointer rests on it
//! (`GeneralUiInventoryItemHover`), and a menu after a click (`GeneralUiInventoryItemClick`). Both
//! belong to "RightClickAndHoverUi" (#30 of `level0`).
//!
//! The menu has all lines of the original. Those that would change what belongs to the player on
//! Steam (open, sell, recycle) are always grey, and there is no code behind them.

use super::{
    super::{
        art::{Art, Good},
        goods::attributes,
        kit::{Group, Presses, black, covering, glass, placed, rgb, sized, spawn_shade, white},
    },
    inspect,
    page::{Page, Tile},
    text,
};
use crate::ui::{
    caption::{Caption, Face},
    hover::HoverSfx,
    menu::unit,
};
use bevy::{
    ecs::{hierarchy::ChildSpawnerCommands, system::SystemParam},
    picking::{
        Pickable,
        hover::Hovered,
        pointer::{PointerId, PointerLocation},
    },
    prelude::*,
    window::PrimaryWindow,
};
use fps_controller::{
    net::{
        loot::Rarity,
        tables::ModeKind,
        wardrobe::{Kind, Place, Stack, Wardrobe},
    },
    online::Online,
};

/// Above the page and below the message boxes.
const LAYER: i32 = 40;

/// Seconds that the pointer rests on a thing before the box comes (`0x15EA250`).
const PATIENCE: f32 = 0.7;
/// Seconds until something is there or gone, and how strongly it shows at the beginning and at the
/// end of that (`Update` `0x15EA170`, `0x146DD20`).
const FADE: f32 = 0.1;
const FAINTEST: f32 = 0.05;

/// The menu opens so far to the right of the pointer and below it (`Show` `0x1460140`).
const AWAY: Vec2 = Vec2::new(5.0, 5.0);
const MENU: [f32; 2] = [200.0, 160.0];
const MENU_EDGE: f32 = 10.0;
const ROW: [f32; 2] = [180.0, 35.0];
/// The dark behind a line, which reaches over the edge of the menu.
const HIGHLIGHT: [f32; 2] = [260.0, 35.0];
const HIGHLIGHT_DARKNESS: f32 = 0.8;
const POSSIBLE: Color = Color::WHITE;
const IMPOSSIBLE: Color = rgb(0x808080);

const DETAILS_WIDTH: f32 = 350.0;
const TEXT_WIDTH: f32 = 310.0;
/// The shadow around it.
const SHADOW: f32 = 15.0;

/// Comes up beside something, as far as there is room on the screen.
#[derive(Component)]
struct Popup {
    /// Where its upper left corner would be, in units from that of the screen.
    corner: Vec2,
    is_going: bool,
}

impl Popup {
    fn at(corner: Vec2) -> impl Bundle {
        let popup = Self {
            corner,
            is_going: false,
        };
        (
            popup,
            Group(FAINTEST),
            GlobalZIndex(LAYER),
            Pickable::IGNORE,
        )
    }
}

#[derive(Component)]
struct Details;

/// The menu for one thing.
#[derive(Component)]
struct Menu(Stack);

/// What a line of the menu does.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum Deed {
    Wear(Place),
    TakeOff(Place),
    Inspect,
}

/// The dark behind a line under the pointer.
#[derive(Component)]
struct Highlight;

/// Where things are on the screen, in units of the canvas.
#[derive(SystemParam)]
struct Canvas<'w, 's> {
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    pointers: Query<'w, 's, (&'static PointerId, &'static PointerLocation)>,
    nodes: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform)>,
}

impl Canvas<'_, '_> {
    fn size(&self) -> Option<Vec2> {
        let size = self.windows.iter().next()?.size();
        Some(size * 1080.0 / size.y.max(1.0))
    }

    fn pointer(&self) -> Option<Vec2> {
        let mut pointers = self.pointers.iter().filter(|(id, _)| id.is_mouse());
        let place = pointers.find_map(|(_, place)| place.location())?.position;
        let height = self.windows.iter().next()?.height();
        Some(place * 1080.0 / height.max(1.0))
    }

    /// `None` as long as nobody knows how large it is.
    fn rect(&self, entity: Entity) -> Option<Rect> {
        let units = 1080.0 / self.windows.iter().next()?.physical_height().max(1) as f32;
        let (node, place) = self.nodes.get(entity).ok()?;
        let is_known = node.size().min_element() > 0.0;
        is_known.then(|| Rect::from_center_size(place.translation * units, node.size() * units))
    }
}

/// Goes to the left and up as far as it would lie outside of the screen.
fn on_screen(corner: Vec2, size: Vec2, screen: Vec2) -> Vec2 {
    corner - (corner + size - screen).max(Vec2::ZERO)
}

/// What the pointer is over, and the seconds since then while the box can still come.
#[derive(Default)]
struct Rest {
    tile: Option<Entity>,
    seconds: Option<f32>,
}

/// `OnPointerEnter`, `OnPointerExit` and `Show` `0x15E0AF0`.
fn describe(
    mut commands: Commands,
    (time, art, canvas): (Res<Time>, Res<Art>, Canvas),
    mut rest: Local<Rest>,
    pages: Query<Entity, With<Page>>,
    tiles: Query<(Entity, &Tile, &Hovered)>,
    menus: Query<(), With<Menu>>,
    mut details: Query<&mut Popup, With<Details>>,
) {
    let over = tiles.iter().find(|(.., hovered)| hovered.get());
    let entity = over.map(|(entity, ..)| entity);
    if entity != rest.tile {
        *rest = Rest {
            tile: entity,
            seconds: Some(0.0),
        };
        for mut popup in &mut details {
            popup.is_going = true;
        }
    }
    if !menus.is_empty() {
        // Afterwards the pointer has to leave the thing first.
        rest.seconds = None;
    }
    let (Some((entity, tile, _)), Some(seconds)) = (over, &mut rest.seconds) else {
        return;
    };
    *seconds += time.delta_secs();
    if *seconds < PATIENCE {
        return;
    }
    rest.seconds = None;
    let good = art.good(tile.stack.item);
    if let (Some(page), Some(good), Some(place)) = (pages.iter().next(), good, canvas.rect(entity))
    {
        let corner = Vec2::new(place.max.x, place.min.y);
        spawn_details(&mut commands, page, corner, &tile.stack, good);
    }
}

fn spawn_details(commands: &mut Commands, page: Entity, corner: Vec2, stack: &Stack, good: &Good) {
    let node = Node {
        position_type: PositionType::Absolute,
        width: unit(DETAILS_WIDTH),
        padding: UiRect::all(unit(0.5 * (DETAILS_WIDTH - TEXT_WIDTH))),
        flex_direction: FlexDirection::Column,
        row_gap: unit(10.0),
        ..default()
    };
    let line = || {
        (
            Pickable::IGNORE,
            sized(TEXT_WIDTH, 1.0),
            BackgroundColor(white(0.298)),
        )
    };
    let name = Caption::new(&good.name, 28.0, Color::WHITE).shadowed();
    let attributes = attributes(good, stack.item, &stack.tags);
    let attributes = Caption::spans(attributes, 22.0).face(Face::Digits);
    let description = text::read(&good.description, rgb(0xD1D1D1));
    let description = Caption::spans(description, 20.0).face(Face::Regular);
    commands
        .spawn((Details, Popup::at(corner), node, ChildOf(page)))
        .with_children(|parts| {
            parts.spawn((Pickable::IGNORE, covering(), BackgroundColor(black(0.8))));
            let around = Node {
                position_type: PositionType::Absolute,
                left: unit(-SHADOW),
                top: unit(-SHADOW),
                right: unit(-SHADOW),
                bottom: unit(-SHADOW),
                ..default()
            };
            parts
                .spawn((Pickable::IGNORE, around))
                .with_children(|around| spawn_shade(around, "shadow", 1.0));
            parts.spawn(name.wrapped(TEXT_WIDTH));
            parts.spawn(line());
            parts.spawn(attributes.wrapped(TEXT_WIDTH));
            parts.spawn(line());
            parts.spawn(description.wrapped(TEXT_WIDTH));
        });
}

/// The lines of the menu and what they do (`Show` `0x1460140`). Those without a deed are grey.
fn rows(
    stack: &Stack,
    good: &Good,
    wardrobe: &Wardrobe,
    page: Page,
    may_change: bool,
) -> [(String, Option<Deed>); 4] {
    let place = good.kind.place();
    let first = match place {
        // What everybody has only goes when something else takes its place.
        Some(place) if wardrobe.is_worn(place, stack.id) => {
            let can_go = may_change && stack.id != 0;
            ("Unequip", can_go.then_some(Deed::TakeOff(place)))
        }
        Some(place) => ("Equip", may_change.then_some(Deed::Wear(place))),
        None if good.kind == Kind::Box => ("Open", None),
        None => ("Equip", None),
    };
    // `0x146C3F0`. The original can only recycle things in its main menu.
    let rags = match good.rarity {
        Rarity::Common => Some(1),
        Rarity::Uncommon => Some(3),
        Rarity::Rare => Some(6),
        _ => None,
    };
    let rags = rags.filter(|_| page == Page::Menu && place.is_some());
    let recycle = rags.map_or("Recycle".into(), |rags| format!("Recycle [{rags} Rags]"));
    [
        (first.0.into(), first.1),
        ("Sell on Market".into(), None),
        ("Inspect".into(), Some(Deed::Inspect)),
        (recycle, None),
    ]
}

/// In a lobby nobody can change clothes after the game has begun.
fn may_change(page: Page, mode: Option<ModeKind>) -> bool {
    page == Page::Menu || mode == Some(ModeKind::Waiting)
}

/// `ClickedItem` `0xAEBB70`: a click does nothing while a menu is open.
fn open_menu(
    mut commands: Commands,
    mut presses: Presses<Tile>,
    (art, wardrobe, online): (Res<Art>, Res<Wardrobe>, Option<Res<Online>>),
    canvas: Canvas,
    pages: Query<(Entity, &Page)>,
    menus: Query<(), With<Menu>>,
    mut details: Query<&mut Popup, With<Details>>,
) {
    let Some(Tile { stack, .. }) = presses.read().pop() else {
        return;
    };
    let good = art.good(stack.item).filter(|_| menus.is_empty());
    let (Some((window, &page)), Some(good)) = (pages.iter().next(), good) else {
        return;
    };
    for mut popup in &mut details {
        popup.is_going = true;
    }
    let round = online.as_deref().and_then(Online::round);
    let may_change = may_change(page, round.map(|round| round.mode.kind));
    let rows = rows(&stack, good, &wardrobe, page, may_change);
    let corner = canvas.pointer().unwrap_or_default() + AWAY;
    let [width, height] = MENU;
    let node = Node {
        position_type: PositionType::Absolute,
        width: unit(width),
        height: unit(height),
        padding: UiRect::all(unit(MENU_EDGE)),
        flex_direction: FlexDirection::Column,
        ..default()
    };
    commands
        .spawn((Menu(stack), Popup::at(corner), node, ChildOf(window)))
        .with_children(|menu| {
            menu.spawn((Pickable::IGNORE, placed(-14.9, -10.0, 229.9, 185.0)))
                .with_children(|shadow| spawn_shade(shadow, "shadow", 0.902));
            menu.spawn((
                Pickable::IGNORE,
                covering(),
                BackgroundColor(glass(rgb(0x2B2B2B), 0.851)),
            ));
            for (text, deed) in rows {
                spawn_row(menu, &text, deed);
            }
        });
}

fn spawn_row(menu: &mut ChildSpawnerCommands, text: &str, deed: Option<Deed>) {
    let color = if deed.is_some() { POSSIBLE } else { IMPOSSIBLE };
    let text = Caption::new(text, 18.0, color).face(Face::Digits);
    let [width, height] = ROW;
    let mut row = menu.spawn((
        Node {
            padding: UiRect::left(unit(5.0)),
            ..sized(width, height)
        },
        Pickable::default(),
    ));
    if let Some(deed) = deed {
        row.insert((deed, Hovered::default(), HoverSfx::default()));
        row.with_children(|row| {
            let [width, height] = HIGHLIGHT;
            row.spawn((
                Highlight,
                Group(0.0),
                Pickable::IGNORE,
                placed(0.0, 0.0, width, height),
            ))
            .with_children(|row| spawn_shade(row, "long_fade_left", HIGHLIGHT_DARKNESS));
        });
    }
    row.with_child(text);
}

fn light_rows(
    time: Res<Time>,
    mouse: Res<ButtonInput<MouseButton>>,
    rows: Query<&Hovered, With<Deed>>,
    mut highlights: Query<(&ChildOf, &mut Group), With<Highlight>>,
) {
    let pressed = 1.0 / HIGHLIGHT_DARKNESS;
    for (row, mut group) in &mut highlights {
        let goal = match rows.get(row.parent()).is_ok_and(Hovered::get) {
            true if mouse.pressed(MouseButton::Left) => pressed,
            true => 1.0,
            false => 0.0,
        };
        let next = group.fade(goal, time.delta_secs(), FADE);
        group.set_if_neq(next);
    }
}

/// `Equip` `0x145FA20` and `Inspect` `0x145FC90`.
fn act(
    mut commands: Commands,
    mut presses: Presses<Deed>,
    (art, mut wardrobe): (Res<Art>, ResMut<Wardrobe>),
    pages: Query<(Entity, &Page)>,
    mut menus: Query<(&Menu, &mut Popup)>,
) {
    for deed in presses.read() {
        let mut open = menus.iter_mut().filter(|(_, popup)| !popup.is_going);
        let Some((menu, mut popup)) = open.next() else {
            continue;
        };
        popup.is_going = true;
        match deed {
            Deed::Wear(place) => wardrobe.wear(place, &menu.0),
            Deed::TakeOff(place) => wardrobe.take_off(place),
            Deed::Inspect => {
                let page = pages.iter().next().map(|(entity, &page)| (entity, page));
                if let (Some(page), Some(good)) = (page, art.good(menu.0.item)) {
                    inspect::open(&mut commands, page, &menu.0, good);
                }
            }
        }
    }
}

/// `0x1465E40`: the menu goes while the mouse button is down beside it.
fn dismiss(
    mouse: Res<ButtonInput<MouseButton>>,
    canvas: Canvas,
    mut menus: Query<(Entity, &mut Popup), With<Menu>>,
) {
    let Some(pointer) = canvas
        .pointer()
        .filter(|_| mouse.pressed(MouseButton::Left))
    else {
        return;
    };
    for (entity, mut popup) in &mut menus {
        let is_beside = canvas
            .rect(entity)
            .is_some_and(|rect| !rect.contains(pointer));
        if is_beside && !popup.is_going {
            popup.is_going = true;
        }
    }
}

fn place_popups(
    canvas: Canvas,
    pages: Query<Entity, With<Page>>,
    mut popups: Query<(Entity, &Popup, &mut Node)>,
) {
    let window = pages.iter().next().and_then(|page| canvas.rect(page));
    let (Some(window), Some(screen)) = (window, canvas.size()) else {
        return;
    };
    for (entity, popup, mut node) in &mut popups {
        let size = canvas.rect(entity).map_or(Vec2::ZERO, |rect| rect.size());
        let corner = on_screen(popup.corner, size, screen) - window.min;
        let [left, top] = corner.to_array().map(unit);
        if node.left != left || node.top != top {
            (node.left, node.top) = (left, top);
        }
    }
}

fn fade_popups(
    mut commands: Commands,
    time: Res<Time>,
    mut popups: Query<(Entity, &Popup, &ComputedNode, &mut Group)>,
) {
    for (entity, popup, node, mut group) in &mut popups {
        if node.size() == Vec2::ZERO {
            // Only the next frame knows whether there is room for it.
            continue;
        }
        let goal = if popup.is_going { 0.0 } else { 1.0 };
        let next = group.fade(goal, time.delta_secs(), FADE);
        if popup.is_going && next.0 <= FAINTEST {
            commands.entity(entity).despawn();
        } else {
            group.set_if_neq(next);
        }
    }
}

pub fn install(app: &mut App) {
    use super::super::WindowInput;
    let is_open = any_with_component::<Page>;
    app.add_systems(
        PreUpdate,
        (dismiss, act, open_menu)
            .chain()
            .in_set(WindowInput::Windows)
            .run_if(is_open),
    )
    .add_systems(
        Update,
        (describe, light_rows, place_popups, fade_popups)
            .chain()
            .run_if(is_open),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const HAT: u64 = 7;

    fn stack(id: u64) -> Stack {
        Stack { id, ..default() }
    }

    #[test]
    fn popups_stay_on_the_screen() {
        let [screen, size] = [Vec2::new(1920.0, 1080.0), Vec2::new(200.0, 160.0)];
        let corner = |x, y| on_screen(Vec2::new(x, y), size, screen).to_array();
        assert_eq!(corner(100.0, 900.0), [100.0, 900.0]);
        assert_eq!(corner(1800.0, 900.0), [1720.0, 900.0]);
        assert_eq!(corner(1800.0, 1070.0), [1720.0, 920.0]);
    }

    #[test]
    fn clothes_can_be_put_on_and_taken_off_and_nothing_else_can_be_done() {
        let hat = Good::of_kind(Kind::Hat, "Cap", Rarity::Uncommon);
        let mut wardrobe = Wardrobe::default();
        let grey = |text: &str| (text.to_owned(), None);
        let sell = grey("Sell on Market");
        let inspect = ("Inspect".to_owned(), Some(Deed::Inspect));

        let wear = ("Equip".to_owned(), Some(Deed::Wear(Place::Hat)));
        let lines = rows(&stack(HAT), &hat, &wardrobe, Page::Menu, true);
        let recycle = grey("Recycle [3 Rags]");
        assert_eq!(lines, [wear, sell.clone(), inspect.clone(), recycle]);

        wardrobe.wear(Place::Hat, &stack(HAT));
        let take_off = ("Unequip".to_owned(), Some(Deed::TakeOff(Place::Hat)));
        let lines = rows(&stack(HAT), &hat, &wardrobe, Page::Game, true);
        assert_eq!(lines, [take_off, sell, inspect, grey("Recycle")]);
        // Another copy of the same hat is not worn.
        let [other, ..] = rows(&stack(8), &hat, &wardrobe, Page::Game, true);
        assert_eq!(other.0, "Equip");

        let [first, ..] = rows(&stack(HAT), &hat, &wardrobe, Page::Game, false);
        assert_eq!(first, grey("Unequip"));
        let [first, ..] = rows(&stack(8), &hat, &wardrobe, Page::Game, false);
        assert_eq!(first, grey("Equip"));
    }

    #[test]
    fn crates_stay_closed_and_rags_are_no_clothes() {
        for (kind, first) in [(Kind::Box, "Open"), (Kind::Rags, "Equip")] {
            let good = Good::of_kind(kind, "Thing", Rarity::Common);
            let wardrobe = Wardrobe::default();
            let lines = rows(&stack(9), &good, &wardrobe, Page::Menu, true);
            let texts = lines.each_ref().map(|(text, _)| text.as_str());
            assert_eq!(texts, [first, "Sell on Market", "Inspect", "Recycle"]);
            // They can only be looked at.
            let deeds = lines.map(|(_, deed)| deed);
            assert_eq!(deeds, [None, None, Some(Deed::Inspect), None]);
        }
    }

    #[test]
    fn what_everybody_has_cannot_be_taken_off() {
        let hair = Good::of_kind(Kind::Hair, "Jeff Hair", Rarity::Common);
        let mut wardrobe = Wardrobe::default();
        let [first, ..] = rows(&stack(0), &hair, &wardrobe, Page::Menu, true);
        assert_eq!(first, ("Unequip".to_owned(), None));
        wardrobe.wear(Place::Hair, &stack(HAT));
        let [first, ..] = rows(&stack(0), &hair, &wardrobe, Page::Menu, true);
        assert_eq!(first, ("Equip".to_owned(), Some(Deed::Wear(Place::Hair))));
    }

    #[test]
    fn nobody_changes_clothes_during_a_game() {
        assert!(may_change(Page::Menu, None));
        assert!(!may_change(Page::Game, None));
        assert!(may_change(Page::Game, Some(ModeKind::Waiting)));
        for mode in [ModeKind::Practice, ModeKind::Tag] {
            assert!(!may_change(Page::Game, Some(mode)));
        }
    }
}
