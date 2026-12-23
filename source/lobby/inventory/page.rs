//! The window with everything that belongs to this player (`GeneralUiInventory`): "Inventory" of
//! the main menu (#924 of `level0`) and of the pause menu in a lobby (#946 of `level2`).
//!
//! All places are measured from the upper left corner of the window. Nothing on this page changes
//! what belongs to the player: the buttons that lead to Steam's market only say so.

use super::{
    super::{
        Panel, WindowInput,
        art::{Art, Good, Picture},
        goods::{rarity_color, specials},
        kit::{
            BLUE, GAP, Group, NeedsPointer, Presses, TAB, WAITING, WINDOW, button, button_colors,
            close_button, covering, placed, rgb, shown, sized, spawn_shade, tinted,
        },
        notice::Notices,
        pause::Pause,
        waiting::waiting_mark,
    },
    belongings::{self, Belongings},
    shelf::{GAME_TABS, MENU_TABS, Order, Shelf, Tab},
};
use crate::{
    AppMode,
    ui::{
        caption::{Caption, Face, OTHER_PAGE, PAGE_HERE, STAR, Side},
        hover::{HoverBgTint, HoverChildImageTint, HoverSfx},
        menu::unit,
    },
};
use bevy::{
    ecs::hierarchy::ChildSpawnerCommands,
    picking::{
        Pickable,
        events::{PointerClick, PointerPress},
        hover::Hovered,
    },
    prelude::*,
};
use fps_controller::net::{
    loot::Loot,
    wardrobe::{Kind, Place, Stack, Wardrobe},
};

/// The same as that of the other windows over the main menu.
pub const LAYER: i32 = 30;
/// The open list of orders lies above the window, and above what closes it.
const BLOCKER_LAYER: i32 = LAYER + 1;
const LIST_LAYER: i32 = LAYER + 2;

const SIZE: [f32; 2] = [938.0, 837.8];
pub const TOP: f32 = 121.1;

/// The `ColorBlock` of the tabs, and how strongly the white of those that are not lit covers the
/// window (`TopNavigate.OnEnable` `0x14D8DE0`).
const TAB_SHADES: [f32; 3] = [0.886, 0.962, 1.0];
const UNLIT: f32 = 0.2;

/// The room for the things, and how they stand in it: their size and the way to the next one.
const GRID: [f32; 2] = [918.0, 652.8];
const TILE: [f32; 2] = [118.8, 135.0];
const COLUMNS: usize = 6;
const MARGIN: f32 = 15.0;
const STEP: [f32; 2] = [153.8, 160.0];

const BEHIND_PICTURE: Color = rgb(0x373737);
const WORN: Color = rgb(0xFFE761);
const QUANTITY: Color = rgb(0xE7E7E7);
const STORE: Color = rgb(0x11CF12);
const CIRCLES: Color = rgb(0x333333);
const MARKET: &str = "Buy / Sell on\nthe market";

/// How large the picture of the thing under the pointer gets (`OnPointerEnter` `0x13E5F20`), which
/// part of the way it goes in a second, and when it stops (`Update` `0x13FF8A0`).
const LARGER: f32 = 1.1;
const GROWTH: f32 = 2.0;
const LARGE_ENOUGH: f32 = 0.01;
/// How strongly the shadow behind that thing shows, and the seconds until it does.
const SHADOW: f32 = 0.8;
const SHADOW_SECONDS: f32 = 0.15;

/// `TMP_Dropdown.m_AlphaFadeSpeed`.
const LIST_SECONDS: f32 = 0.15;
const LIST_ROW: f32 = 20.0;
const LIST_EDGE: f32 = 4.0;

/// The window, in one of two scenes.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Over the main menu, beside the figure.
    Menu,
    /// In place of the pause menu of a lobby.
    Game,
}

impl Page {
    fn tabs(self) -> [Tab; 8] {
        match self {
            Self::Menu => MENU_TABS,
            Self::Game => GAME_TABS,
        }
    }

    /// In a game the original only knows the first seven tabs well enough to light them.
    fn lights(self, tab: usize) -> bool {
        self == Self::Menu || tab < 7
    }

    /// How far the window begins from the middle of the screen.
    pub fn left(self) -> f32 {
        match self {
            Self::Menu => -730.0,
            Self::Game => -469.0,
        }
    }

    /// The width of a tab, and the size of its letters if there is room for them.
    fn tab_size(self) -> [f32; 2] {
        match self {
            Self::Menu => [83.0, 24.0],
            Self::Game => [85.0, 32.0],
        }
    }

    /// Where the tabs end.
    fn tab_end(self) -> f32 {
        let [width, _] = self.tab_size();
        GAP + width * self.tabs().len() as f32
    }
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Close,
    Show(Option<Kind>),
    Turn(isize),
    OpenOrders,
    Sort(Order),
    /// `OpenMarket` `0xAE9CF0` and `OpenItemStore` `0xAE9CB0` open pages of Steam.
    Trade,
}

#[derive(Component)]
struct TabButton {
    kind: Option<Kind>,
    can_be_lit: bool,
}

/// The things are in here.
#[derive(Component)]
struct Grid;

/// There is nothing to show yet.
#[derive(Component)]
struct Awaited;

/// One sign for every page.
#[derive(Component)]
struct Circles;

/// How many things belong to the player.
#[derive(Component)]
struct Count;

#[derive(Component)]
struct OrderName;

/// The list of orders. `is_going` when the player has chosen one.
#[derive(Component, Default)]
struct Orders {
    is_going: bool,
}

/// Lies behind the list of orders. A click on it closes the list.
#[derive(Component)]
struct Blocker;

/// One of the things on the page (`MenuUiItemsDisplayDetails`).
#[derive(Component, Debug, Clone)]
pub struct Tile {
    pub stack: Stack,
    /// Where it is worn.
    pub place: Option<Place>,
}

/// Parts of a [`Tile`].
#[derive(Component)]
struct Shadow(Entity);
#[derive(Component)]
struct Ground(Entity);
#[derive(Component)]
struct Icon(Entity);
#[derive(Component)]
struct WornMark;

/// A colour over an opaque one. The original mixes them as they are written.
pub fn over(ground: Color, color: Color, alpha: f32) -> Color {
    let color = color.to_srgba();
    ground.to_srgba().mix(&color, alpha).into()
}

fn grey(shade: f32) -> Color {
    Color::srgb(shade, shade, shade)
}

/// The colours of a tab. The one that was clicked last keeps the brightest until the next click.
fn tab_colors(is_lit: bool, is_selected: bool) -> [Color; 3] {
    let [.., pressed] = TAB_SHADES;
    let shades = if is_selected {
        [pressed; 3]
    } else {
        TAB_SHADES
    };
    shades.map(|shade| {
        if is_lit {
            tinted(TAB, shade)
        } else {
            over(WINDOW, grey(shade), UNLIT)
        }
    })
}

fn window(page: Page) -> impl Bundle {
    let [width, height] = SIZE;
    let place = Node {
        left: percent(50),
        margin: UiRect::left(unit(page.left())),
        ..placed(0.0, TOP, width, height)
    };
    (page, place, BackgroundColor(WINDOW))
}

/// `MenuCamera.Cosmetics` shows the figure at the right side of the window meanwhile.
fn open(mut commands: Commands) {
    commands
        .spawn((
            DespawnOnExit(Panel::Inventory),
            NeedsPointer,
            GlobalZIndex(LAYER),
            window(Page::Menu),
        ))
        .with_children(|window| fill(window, Page::Menu));
}

/// The same window in place of the pause menu of a lobby, over its dark ground.
pub fn spawn_in_pause(root: &mut ChildSpawnerCommands) {
    root.spawn(window(Page::Game))
        .with_children(|window| fill(window, Page::Game));
}

/// Everything but the things themselves.
fn fill(window: &mut ChildSpawnerCommands, page: Page) {
    spawn_tabs(window, page);
    spawn_order(window, page);
    window.spawn((
        placed(888.0, 15.0, 35.0, 35.0),
        children![close_button(Action::Close)],
    ));
    let [width, height] = GRID;
    let room = placed(GAP, 100.0, width, height);
    let grid = Node {
        overflow: Overflow::clip(),
        ..room.clone()
    };
    window.spawn((Grid, grid, BackgroundColor(over(WINDOW, Color::BLACK, 0.2))));
    window.spawn((
        Awaited,
        Pickable::IGNORE,
        Node {
            justify_content: JustifyContent::Center,
            ..room
        },
        children![waiting_mark(50.0, WAITING)],
    ));
    spawn_footer(window);
}

fn spawn_tabs(window: &mut ChildSpawnerCommands, page: Page) {
    let [width, letters] = page.tab_size();
    for (number, (name, kind)) in page.tabs().into_iter().enumerate() {
        let [normal, highlighted, pressed] = tab_colors(false, false);
        window.spawn((
            Action::Show(kind),
            TabButton {
                kind,
                can_be_lit: page.lights(number),
            },
            Node {
                justify_content: JustifyContent::Center,
                ..placed(GAP + width * number as f32, GAP, width, 80.0)
            },
            BackgroundColor(normal),
            HoverBgTint::new(normal, highlighted, pressed),
            HoverSfx::default(),
            Hovered::default(),
            children![Caption::new(name, letters, Color::WHITE).fitting(width - 20.0, 18.0)],
        ));
    }
}

/// "Sort by" and the button that opens the list of orders.
fn spawn_order(window: &mut ChildSpawnerCommands, page: Page) {
    let end = page.tab_end();
    window.spawn((
        Pickable::IGNORE,
        placed(end + 16.4, 4.5, 145.0, 50.0),
        children![Caption::new("Sort by", 18.0, Color::WHITE)],
    ));
    let ground = over(WINDOW, Color::BLACK, 0.502);
    window
        .spawn((
            Action::OpenOrders,
            Hovered::default(),
            HoverSfx::default(),
            placed(end + 13.4, 43.1, 118.2, 35.0),
            BackgroundColor(ground),
        ))
        .with_children(|button| {
            button.spawn((
                Pickable::IGNORE,
                placed(10.0, 7.0, 83.2, 22.0),
                children![(OrderName, Caption::new("", 16.0, Color::WHITE))],
            ));
            button.spawn((
                Picture("drop_down"),
                Pickable::IGNORE,
                placed(92.5, 7.4, 20.0, 20.0),
            ));
        });
}

fn spawn_footer(window: &mut ChildSpawnerCommands) {
    window.spawn((placed(400.5, 781.2, 45.0, 45.0), children![arrow(-1)]));
    window.spawn((placed(495.1, 781.2, 45.0, 45.0), children![arrow(1)]));
    window.spawn((
        Pickable::IGNORE,
        Node {
            justify_content: JustifyContent::Center,
            ..placed(204.0, 736.3, 530.0, 64.0)
        },
        children![(Circles, circles(1, 0))],
    ));
    window.spawn((
        Pickable::IGNORE,
        Node {
            justify_content: JustifyContent::FlexEnd,
            ..placed(711.2, 770.3, 200.0, 50.0)
        },
        children![(
            Count,
            Caption::new("", 21.53, Color::WHITE).side(Side::Right)
        )],
    ));
    let size = [152.5, 51.5];
    window.spawn((
        placed(10.5, 776.5, size[0], size[1]),
        children![button(Action::Trade, MARKET, size, 19.4, BLUE)],
    ));
    window.spawn((
        placed(173.3, 776.5, size[0], size[1]),
        children![button(Action::Trade, "Item Store", size, 27.36, STORE)],
    ));
}

/// Goes to the page before or behind.
fn arrow(step: isize) -> impl Bundle {
    let normal = grey(0.783);
    (
        Action::Turn(step),
        Hovered::default(),
        HoverSfx::default(),
        sized(45.0, 45.0),
        HoverChildImageTint {
            normal,
            highlighted: Color::WHITE,
            pressed: grey(0.632),
            ..HoverChildImageTint::menu_text()
        },
        children![(
            Picture("arrow"),
            Pickable::IGNORE,
            covering(),
            ImageNode {
                color: normal,
                flip_x: step < 0,
                ..default()
            },
        )],
    )
}

/// `UpdateCircles` `0xAF4560`.
fn circles(pages: usize, page: usize) -> Caption {
    let signs = (0..pages).map(|number| {
        if number == page {
            PAGE_HERE
        } else {
            OTHER_PAGE
        }
    });
    Caption::new(signs.collect::<String>(), 18.0, CIRCLES)
        .face(Face::Others)
        .side(Side::Middle)
        .within(530.0, 64.0, 12.0)
}

/// The original has a new window in every scene.
fn forget(mut shelf: ResMut<Shelf>) {
    *shelf = Shelf::default();
}

fn has_opened(pages: Query<(), Added<Page>>) -> bool {
    !pages.is_empty()
}

fn begin(mut art: ResMut<Art>, belongings: Res<Belongings>, mut shelf: ResMut<Shelf>) {
    art.ask_for_pictures();
    shelf.open(belongings.stacks(), &art);
}

/// Steam has answered, or the names of things have been read.
fn refresh(art: Res<Art>, belongings: Res<Belongings>, mut shelf: ResMut<Shelf>) {
    shelf.refresh(belongings.stacks(), &art);
}

fn show_tabs(
    shelf: Res<Shelf>,
    mut presses: MessageReader<PointerPress>,
    parents: Query<&ChildOf>,
    mut selected: Local<Option<Entity>>,
    mut tabs: Query<(Entity, &TabButton, &mut HoverBgTint, &mut BackgroundColor)>,
) {
    let mut is_due = shelf.is_changed();
    for press in presses.read() {
        let mut above = std::iter::once(press.entity).chain(parents.iter_ancestors(press.entity));
        *selected = above.find(|&entity| tabs.contains(entity));
        is_due = true;
    }
    if !is_due {
        return;
    }
    for (entity, tab, mut tint, mut color) in &mut tabs {
        let is_lit = tab.can_be_lit && tab.kind == shelf.kind();
        tint.set_colors(tab_colors(is_lit, *selected == Some(entity)));
        color.set_if_neq(BackgroundColor(tint.color()));
    }
}

type OnlyOrderName = (With<OrderName>, Without<Count>, Without<Circles>);

fn show_frame(
    (art, belongings, shelf): (Res<Art>, Res<Belongings>, Res<Shelf>),
    mut signs: Query<&mut Caption, With<Circles>>,
    mut counts: Query<&mut Caption, (With<Count>, Without<Circles>)>,
    mut orders: Query<&mut Caption, OnlyOrderName>,
    mut awaited: Query<&mut Visibility, With<Awaited>>,
) {
    for mut caption in &mut signs {
        *caption = circles(shelf.pages(), shelf.page());
    }
    // All of them, whichever tab is open, but not what this version of the game does not know.
    let known = belongings.stacks().iter();
    let known = known.filter(|stack| art.good(stack.item).is_some());
    let count = format!("{}\nitems", known.count());
    for mut caption in &mut counts {
        Caption::set(&mut caption, &count, over(WINDOW, Color::WHITE, 0.698));
    }
    for mut caption in &mut orders {
        Caption::set(&mut caption, shelf.order().name(), Color::WHITE);
    }
    for mut visibility in &mut awaited {
        visibility.set_if_neq(shown(belongings.is_awaited() || art.is_on_its_way()));
    }
}

/// `UpdatePage` `0xAEAB00`.
fn show_tiles(
    mut commands: Commands,
    art: Res<Art>,
    shelf: Res<Shelf>,
    grids: Query<Entity, With<Grid>>,
) {
    for grid in &grids {
        let mut grid = commands.entity(grid);
        grid.despawn_related::<Children>();
        grid.with_children(|grid| {
            for (number, stack) in shelf.tiles().iter().enumerate() {
                if let Some(good) = art.good(stack.item) {
                    spawn_tile(grid, number, stack, good);
                }
            }
        });
    }
}

/// `CosmeticItemUi`. All of its parts take the pointer, also where they reach over its edge.
fn spawn_tile(grid: &mut ChildSpawnerCommands, number: usize, stack: &Stack, good: &Good) {
    let [column, row] = [number % COLUMNS, number / COLUMNS].map(|number| number as f32);
    let [width, height] = TILE;
    let place = placed(
        MARGIN + column * STEP[0],
        MARGIN + row * STEP[1],
        width,
        height,
    );
    let color = rarity_color(good.rarity);
    let tile = Tile {
        stack: stack.clone(),
        place: good.kind.place(),
    };
    let mut tile = grid.spawn((tile, Hovered::default(), HoverSfx::default(), place));
    let entity = tile.id();
    tile.with_children(|tile| {
        tile.spawn((
            Shadow(entity),
            Group(0.0),
            placed(-15.0, -13.0, 148.8, 122.5),
        ))
        .with_children(|shadow| spawn_shade(shadow, "shadow", SHADOW));
        tile.spawn((placed(0.4, 0.5, 118.0, 94.0), BackgroundColor(color)))
            .with_children(|frame| spawn_picture(frame, entity, good));
        let name = Caption::new(format!("{}{STAR}", good.name), 17.05, color);
        tile.spawn((
            placed(0.0, 95.1, width, 20.0),
            children![name.shadowed().fitting(width, 12.0)],
        ));
        let tags = Node {
            align_items: AlignItems::FlexStart,
            ..placed(0.0, 112.3, width, 53.0)
        };
        let specials = specials(&Loot::read(stack.item, &stack.tags));
        let mut tags = tile.spawn(tags);
        if !specials.is_empty() {
            let text = Caption::spans(specials, 12.0).face(Face::Item).rimmed();
            let text = text.spaced(Vec2::new(0.0, -0.2));
            tags.with_child(text.within(width, 53.0, 6.0));
        }
        if stack.count > 1 {
            let quantity = Caption::new(stack.count.to_string(), 21.93, QUANTITY);
            tile.spawn((
                Pickable::IGNORE,
                placed(8.3, 4.2, width, 25.7),
                children![quantity.shadowed()],
            ));
        }
    });
}

fn spawn_picture(frame: &mut ChildSpawnerCommands, tile: Entity, good: &Good) {
    let ground = Node {
        overflow: Overflow::clip(),
        ..placed(2.0, 2.0, 114.0, 90.0)
    };
    frame
        .spawn((Ground(tile), ground, BackgroundColor(BEHIND_PICTURE)))
        .with_children(|ground| {
            spawn_shade(ground, "dark_edge", 0.251);
            ground.spawn((
                Icon(tile),
                Picture("goods"),
                good.picture(),
                UiTransform::default(),
                placed(12.0, 0.0, 90.0, 90.0),
            ));
        });
}

/// `IsItemEquipped`: the word stands in front of the pictures of what the player wears.
fn mark_worn(
    mut commands: Commands,
    wardrobe: Res<Wardrobe>,
    tiles: Query<&Tile>,
    grounds: Query<(Entity, Ref<Ground>)>,
    marks: Query<(Entity, &ChildOf), With<WornMark>>,
) {
    for (entity, ground) in &grounds {
        let Ok(tile) = tiles.get(ground.0) else {
            continue;
        };
        if !wardrobe.is_changed() && !ground.is_added() {
            continue;
        }
        let is_worn = |place| wardrobe.is_worn(place, tile.stack.id);
        let is_worn = tile.place.is_some_and(is_worn);
        let mark = marks.iter().find(|(_, above)| above.0 == entity);
        match mark {
            Some((mark, _)) if !is_worn => commands.entity(mark).despawn(),
            None if is_worn => {
                let mark = (WornMark, Pickable::IGNORE, covering(), ChildOf(entity));
                commands.spawn(mark).with_children(spawn_mark);
            }
            _ => {}
        }
    }
}

fn spawn_mark(mark: &mut ChildSpawnerCommands) {
    spawn_shade(mark, "fade_down", 0.824);
    let place = Node {
        justify_content: JustifyContent::Center,
        align_items: AlignItems::FlexEnd,
        ..placed(3.0, 0.0, 111.0, 90.0)
    };
    let word = Caption::new("EQUIPPED", 14.0, WORN).shadowed();
    mark.spawn((Pickable::IGNORE, place, children![word]));
}

/// The thing under the pointer gets a shadow, and its picture grows a little.
fn lift_tiles(
    time: Res<Time>,
    tiles: Query<&Hovered, With<Tile>>,
    mut shadows: Query<(&Shadow, &mut Group)>,
    mut icons: Query<(&Icon, &mut UiTransform)>,
) {
    let seconds = time.delta_secs();
    let is_over = |tile| tiles.get(tile).is_ok_and(Hovered::get);
    for (shadow, mut group) in &mut shadows {
        let goal = if is_over(shadow.0) { SHADOW } else { 0.0 };
        let next = group.fade(goal, seconds, SHADOW_SECONDS / SHADOW);
        group.set_if_neq(next);
    }
    for (icon, mut place) in &mut icons {
        let way = if is_over(icon.0) { LARGER } else { 1.0 } - place.scale.x;
        if way.abs() >= LARGE_ENOUGH {
            place.scale += Vec2::splat(way * (GROWTH * seconds).min(1.0));
        }
    }
}

/// Covers the whole screen, wherever on it the node is that has it.
pub fn everywhere() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: vw(-100),
        top: vh(-100),
        width: vw(300),
        height: vh(300),
        ..default()
    }
}

/// The list below the button "Sort by".
fn spawn_orders(commands: &mut Commands, window: Entity, page: Page, chosen: Order) {
    let blocker = (Blocker, GlobalZIndex(BLOCKER_LAYER), everywhere());
    commands.spawn((blocker, ChildOf(window)));
    let place = Node {
        flex_direction: FlexDirection::Column,
        padding: UiRect::vertical(unit(LIST_EDGE)),
        ..placed(page.tab_end() + 13.4, 78.1, 118.2, 48.0)
    };
    let list = (
        Orders::default(),
        Group(0.0),
        GlobalZIndex(LIST_LAYER),
        place,
        BackgroundColor(Color::WHITE),
        ChildOf(window),
    );
    commands.spawn(list).with_children(|list| {
        for (order, name) in Order::ALL {
            list.spawn((
                Action::Sort(order),
                sized(118.2, LIST_ROW),
                button_colors(rgb(0xF5F5F5), 0.961, 0.784),
                children![
                    (
                        Picture("tick"),
                        Pickable::IGNORE,
                        shown(order == chosen),
                        placed(3.5, 3.5, 13.0, 13.0),
                        ImageNode {
                            color: rgb(0x484848),
                            ..default()
                        },
                    ),
                    (
                        Pickable::IGNORE,
                        placed(LIST_ROW, 2.0, 88.2, 17.0),
                        children![Caption::new(name, 14.0, rgb(0x323232))],
                    ),
                ],
            ));
        }
    });
}

fn fade_orders(
    mut commands: Commands,
    time: Res<Time>,
    mut lists: Query<(Entity, &Orders, &mut Group)>,
) {
    for (entity, orders, mut group) in &mut lists {
        let goal = if orders.is_going { 0.0 } else { 1.0 };
        let next = group.fade(goal, time.delta_secs(), LIST_SECONDS);
        group.set_if_neq(next);
        if orders.is_going && next.0 == 0.0 {
            commands.entity(entity).despawn();
        }
    }
}

/// A click beside the list of orders only closes it.
fn close_orders(
    mut commands: Commands,
    mut clicks: MessageReader<PointerClick>,
    blockers: Query<Entity, With<Blocker>>,
    mut lists: Query<&mut Orders>,
) {
    for click in clicks.read() {
        if blockers.contains(click.entity) {
            dismiss_orders(&mut commands, &blockers, &mut lists);
        }
    }
}

fn dismiss_orders(
    commands: &mut Commands,
    blockers: &Query<Entity, With<Blocker>>,
    lists: &mut Query<&mut Orders>,
) {
    for blocker in blockers {
        commands.entity(blocker).despawn();
    }
    for mut orders in lists {
        orders.is_going = true;
    }
}

fn act(
    mut commands: Commands,
    (mut presses, mut keys): (Presses<Action>, ResMut<ButtonInput<KeyCode>>),
    (mut panel, mut pause): (ResMut<NextState<Panel>>, ResMut<Pause>),
    (art, belongings, mut shelf): (Res<Art>, Res<Belongings>, ResMut<Shelf>),
    mut notices: ResMut<Notices>,
    pages: Query<(Entity, &Page)>,
    (blockers, mut lists): (Query<Entity, With<Blocker>>, Query<&mut Orders>),
) {
    let mut actions = presses.read();
    let Some((window, &page)) = pages.iter().next() else {
        return;
    };
    // In a lobby the pause menu knows what Escape does.
    if page == Page::Menu && keys.just_pressed(KeyCode::Escape) {
        keys.clear_just_pressed(KeyCode::Escape);
        actions.push(Action::Close);
    }
    for action in actions {
        match action {
            Action::Close => match page {
                Page::Menu => panel.set(Panel::Closed),
                Page::Game => *pause = Pause::Menu,
            },
            Action::Show(kind) if kind != shelf.kind() => {
                shelf.show(kind, belongings.stacks(), &art);
            }
            Action::Turn(step) if shelf.goes_on(step) => shelf.turn(step),
            Action::Show(_) | Action::Turn(_) => {}
            Action::OpenOrders => spawn_orders(&mut commands, window, page, shelf.order()),
            Action::Sort(order) => {
                if order != shelf.order() {
                    shelf.sort_by(order, &art);
                }
                dismiss_orders(&mut commands, &blockers, &mut lists);
            }
            Action::Trade => notices.tell(
                "Steam",
                "This program does not change what belongs to you. You can buy and sell things \
                 in Steam or in the original Crab Game.",
            ),
        }
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<Shelf>()
        .init_resource::<Belongings>()
        .add_systems(OnEnter(Panel::Inventory), open);
    for scene in [AppMode::Menu, AppMode::Dorm, AppMode::Map] {
        app.add_systems(OnExit(scene), forget);
    }
    let is_open = any_with_component::<Page>;
    let is_new = resource_changed::<Belongings>.or_eager(resource_changed::<Art>);
    let is_shown = has_opened.or_eager(resource_changed::<Shelf>);
    let has_changed = has_opened
        .or_eager(resource_changed::<Shelf>)
        .or_eager(resource_changed::<Belongings>)
        .or_eager(resource_changed::<Art>);
    app.add_systems(
        PreUpdate,
        (act, close_orders)
            .chain()
            .in_set(WindowInput::Windows)
            .run_if(is_open),
    )
    .add_systems(
        Update,
        (
            belongings::hear,
            (begin, belongings::ask).chain().run_if(has_opened),
            (
                refresh.run_if(is_new),
                show_tabs,
                show_frame.run_if(has_changed),
                show_tiles.run_if(is_shown),
                mark_worn,
                lift_tiles,
                fade_orders,
            )
                .chain()
                .run_if(is_open),
        )
            .chain(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use fps_controller::net::loot::Rarity;

    /// Two caps, twelve crates, and something that nobody knows.
    const OWNED: [(u64, i32, u32); 4] = [(1, 200, 1), (2, 200, 1), (3, 1000, 12), (4, 5000, 1)];

    /// The page without its buttons and without Steam.
    struct Window(App);

    impl Window {
        fn new(page: Page) -> Self {
            let stacks = OWNED.map(|(id, item, count)| Stack {
                id,
                item,
                count,
                tags: String::new(),
            });
            let goods = [
                (200, Good::of_kind(Kind::Hat, "Cap", Rarity::Common)),
                (1000, Good::of_kind(Kind::Box, "Crate", Rarity::Common)),
            ];
            let open = move |mut commands: Commands| {
                let mut window = commands.spawn(window(page));
                window.with_children(|window| fill(window, page));
            };
            let show = (refresh, show_tabs, show_frame, show_tiles, mark_worn);
            let is_new = resource_changed::<Belongings>.or_eager(resource_changed::<Shelf>);
            let mut app = App::new();
            app.insert_resource(Art::with_goods(goods))
                .insert_resource(Belongings::known(stacks.to_vec()))
                .init_resource::<Shelf>()
                .init_resource::<Wardrobe>()
                .add_message::<PointerPress>()
                .add_systems(Startup, open)
                .add_systems(
                    Update,
                    (
                        show.0.run_if(resource_changed::<Belongings>),
                        show.1,
                        (show.2, show.3).run_if(is_new),
                        show.4,
                    )
                        .chain(),
                );
            app.update();
            Self(app)
        }

        fn show(&mut self, kind: Option<Kind>) {
            let show = move |mut shelf: ResMut<Shelf>, art: Res<Art>, owned: Res<Belongings>| {
                shelf.show(kind, owned.stacks(), &art);
            };
            self.0.world_mut().run_system_once(show).unwrap();
            self.0.update();
        }

        fn wear(&mut self, id: Option<u64>) {
            let mut wardrobe = self.0.world_mut().resource_mut::<Wardrobe>();
            if let Some(id) = id {
                wardrobe.wear(Place::Hat, &Stack { id, ..default() });
            } else {
                wardrobe.take_off(Place::Hat);
            }
            self.0.update();
        }

        /// How many texts are exactly these words.
        fn count(&mut self, words: &str) -> usize {
            let world = self.0.world_mut();
            let mut captions = world.query::<&Caption>();
            let texts = captions.iter(world).map(|caption| {
                let texts = caption.spans.iter().map(|(text, _)| text.as_str());
                texts.collect::<String>()
            });
            texts.filter(|text| text == words).count()
        }

        /// The copies that are marked as worn.
        fn marked(&mut self) -> Vec<u64> {
            let world = self.0.world_mut();
            let mut marks = world.query_filtered::<&ChildOf, With<WornMark>>();
            let grounds: Vec<Entity> = marks.iter(world).map(|above| above.0).collect();
            let tiles = grounds.into_iter().map(|ground| {
                let tile = world.get::<Ground>(ground).unwrap().0;
                world.get::<Tile>(tile).unwrap().stack.id
            });
            tiles.collect()
        }

        /// What the tabs that are lit show.
        fn lit(&mut self) -> Vec<Option<Kind>> {
            let world = self.0.world_mut();
            let [color, ..] = tab_colors(true, false);
            let mut tabs = world.query::<(&TabButton, &BackgroundColor)>();
            let tabs = tabs.iter(world);
            let lit = tabs.filter(|(_, ground)| ground.0 == color);
            lit.map(|(tab, _)| tab.kind).collect()
        }
    }

    #[test]
    fn the_page_shows_what_belongs_to_the_player() {
        let mut window = Window::new(Page::Menu);
        let [cap, crate_] = ["Cap", "Crate"].map(|name| format!("{name}{STAR}"));
        assert_eq!((window.count(&cap), window.count(&crate_)), (2, 1));
        // Only one of them is a stack.
        assert_eq!((window.count("12"), window.count("1")), (1, 0));
        window.show(Some(Kind::Box));
        assert_eq!((window.count(&cap), window.count(&crate_)), (0, 1));
        // That stays the number of all things that have a name.
        assert_eq!(window.count("3\nitems"), 1);
        window.show(Some(Kind::Hair));
        assert_eq!((window.count(&cap), window.count(&crate_)), (0, 0));
    }

    #[test]
    fn what_is_worn_is_marked() {
        let mut window = Window::new(Page::Menu);
        assert!(window.marked().is_empty());
        window.wear(Some(1));
        assert_eq!(window.marked(), [1]);
        window.wear(Some(2));
        assert_eq!(window.marked(), [2]);
        // Other tiles for the same things.
        window.show(Some(Kind::Box));
        assert!(window.marked().is_empty());
        window.show(None);
        assert_eq!(window.marked(), [2]);
        assert_eq!(window.count("EQUIPPED"), 1);
        window.wear(None);
        assert!(window.marked().is_empty());
    }

    #[test]
    fn the_open_tab_is_lit() {
        let mut menu = Window::new(Page::Menu);
        assert_eq!(menu.lit(), [None]);
        for kind in [Kind::Box, Kind::Top, Kind::Backpack] {
            menu.show(Some(kind));
            assert_eq!(menu.lit(), [Some(kind)]);
        }
        let mut game = Window::new(Page::Game);
        game.show(Some(Kind::Top));
        assert_eq!(game.lit(), [Some(Kind::Top)]);
        // The original has forgotten this one.
        game.show(Some(Kind::Backpack));
        assert!(game.lit().is_empty());
    }

    #[test]
    fn colours_are_mixed_as_they_are_written() {
        // White at 0.2 over the window, as a painting program would do it.
        let [normal, _, pressed] = tab_colors(false, false);
        assert_eq!(normal.to_srgba().to_hex(), "#5E5E6F");
        assert_eq!(pressed.to_srgba().to_hex(), "#646475");
        assert_eq!(tab_colors(false, true), [pressed; 3]);
        let [lit, ..] = tab_colors(true, false);
        assert_eq!(lit.to_srgba().to_hex(), "#333EB5");
    }
}
