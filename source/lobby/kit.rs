//! The pieces that the original's windows are made of. Their sizes, colours and `ColorBlock`s
//! come from `level0` and `sharedassets0`; all lengths are in units of its 1920x1080 canvas.

mod drop_down;
mod tabs;
mod word;

pub use drop_down::{ListPlace, ListStyle, OpenLists, Silent, open_list};
pub use tabs::{Tab, over, tab};
pub use word::word;

use super::art::{Picture, StandIn};
use crate::{
    light::finish,
    sound::{MenuAudioHandles, UiSfxCooldown, play_btn_sfx, play_scroll_sfx},
    ui::{
        caption::{self, Caption, Opacity, Side},
        hover::{
            ARROWS, BUTTONS, CLOSE_BUTTONS, HoverBgTint, HoverChildImageTint, HoverSfx,
            HoverSystems, PLAIN, Shades,
        },
        menu::unit,
    },
};
use bevy::{
    ecs::{hierarchy::ChildSpawnerCommands, system::SystemParam},
    input::mouse::{MouseScrollUnit, MouseWheel},
    picking::{
        Pickable,
        events::{PointerClick, PointerDrag, PointerPress},
        hover::Hovered,
        pointer::PointerButton,
    },
    prelude::*,
    ui::RelativeCursorPosition,
    window::PrimaryWindow,
};
use fps_controller::settings::GameSettings;

pub const WINDOW: Color = rgb(0x3D3D52);
pub const BLUE: Color = rgb(0x1779FF);
pub const TAB: Color = rgb(0x3946CC);
pub const PINK: Color = rgb(0xBE0073);
pub const RED: Color = rgb(0xCF1D00);
pub const CLOSE: Color = rgb(0xFF0000);
pub const WAITING: Color = rgb(0x7AF7FF);

/// Room between the edge of a window and its content, and between the parts of the content.
pub const GAP: f32 = 10.0;
/// Height and width of the shaded edges of a button.
const SHADE: [f32; 2] = [12.0, 20.0];
/// Units per step of the wheel in nearly all windows.
const WHEEL_STEP: f32 = 35.0;
/// The column of a scroll bar.
const BAR: f32 = 50.0;
/// The height of a line of Roboto, in font sizes.
const LINE: f32 = 1.171875;
/// Text in the interface is a few entities deep in the button it belongs to.
const DEEPEST_CHILD: usize = 6;

pub const fn rgb(hex: u32) -> Color {
    Color::srgb(
        ((hex >> 16) & 255) as f32 / 255.0,
        ((hex >> 8) & 255) as f32 / 255.0,
        (hex & 255) as f32 / 255.0,
    )
}

/// A translucent colour that covers what is behind it as in the original.
pub fn glass(color: Color, alpha: f32) -> Color {
    let added = color.to_srgba().to_vec3() * alpha;
    let light = finish(added.extend(alpha));
    let [red, green, blue] = (light.truncate() / light.w.max(1e-6)).to_array();
    Color::linear_rgba(red, green, blue, light.w)
}

pub fn black(alpha: f32) -> Color {
    glass(Color::BLACK, alpha)
}

pub fn white(alpha: f32) -> Color {
    glass(Color::WHITE, alpha)
}

/// A box whose content stands in the middle of its height.
pub fn sized(width: f32, height: f32) -> Node {
    Node {
        width: unit(width),
        height: unit(height),
        flex_shrink: 0.0,
        align_items: AlignItems::Center,
        ..default()
    }
}

/// A box whose content stands in its middle.
pub fn centered(width: f32, height: f32) -> Node {
    Node {
        justify_content: JustifyContent::Center,
        ..sized(width, height)
    }
}

/// A box at a fixed place in the one around it.
pub fn placed(left: f32, top: f32, width: f32, height: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: unit(left),
        top: unit(top),
        ..sized(width, height)
    }
}

/// The rectangle that the original fills with a picture whose box is this one. An `Image` leaves
/// the empty edges of a sprite free (`DataUtility.GetPadding`) and draws the whole picture into
/// the rest, so that it gets smaller by them.
pub fn filled(picture: &str, [left, top, width, height]: [f32; 4]) -> [f32; 4] {
    let [start, above, end, below] = match picture {
        "good" | "evil" => [0.0, 0.0314, 1.0, 0.9979],
        "thin_ring" => [0.0302, 0.0302, 0.9678, 0.9678],
        "tick" => [0.0353, 0.1076, 0.9647, 0.8925],
        "drop_down" => [0.2019, 0.3269, 0.7981, 0.7231],
        _ => [0.0, 0.0, 1.0, 1.0],
    };
    [
        left + start * width,
        top + above * height,
        (end - start) * width,
        (below - above) * height,
    ]
}

/// A picture at a fixed place, as large as an `Image` shows it there.
pub fn image(picture: &'static str, place: [f32; 4]) -> (Picture, Node) {
    let [left, top, width, height] = filled(picture, place);
    (Picture(picture), placed(left, top, width, height))
}

/// Covers the box around it.
pub fn covering() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(0),
        top: px(0),
        width: percent(100),
        height: percent(100),
        ..default()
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

/// A black picture over the whole box. The original darkens colours as they are written, and
/// leaves `(1 - darkness)^2.2` of the light behind them. Three layers come close to that.
pub fn spawn_shade(parent: &mut ChildSpawnerCommands, picture: &'static str, darkness: f32) {
    for share in [1.0, 1.0, 0.2] {
        let color = Color::BLACK.with_alpha(share * darkness);
        parent.spawn((
            Picture(picture),
            ImageNode { color, ..default() },
            Pickable::IGNORE,
            covering(),
        ));
    }
}

/// Its content stands one below the other, from the top.
pub fn column(width: f32, height: f32, gap: f32) -> Node {
    Node {
        width: unit(width),
        height: unit(height),
        flex_shrink: 0.0,
        flex_direction: FlexDirection::Column,
        row_gap: unit(gap),
        ..default()
    }
}

/// Everything that moves the pointer from the game to a window has this at its root.
#[derive(Component, Default)]
#[require(Hovered, NeedsKeys)]
pub struct NeedsPointer;

/// As long as something with this exists, the keys do not steer the player.
#[derive(Component, Default)]
pub struct NeedsKeys;

/// Fills the screen, so that nothing behind the window can be pressed.
pub fn screen(layer: i32) -> impl Bundle {
    (
        NeedsPointer,
        GlobalZIndex(layer),
        Node {
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..covering()
        },
    )
}

/// The background of a button, and what the pointer does with it.
pub fn button_colors(shades: Shades) -> impl Bundle {
    (quiet_colors(shades), HoverSfx::default())
}

/// The same for one that makes no sound.
pub fn quiet_colors(shades: Shades) -> impl Bundle {
    let [normal, ..] = shades.0;
    (
        BackgroundColor(normal),
        HoverBgTint::new(shades),
        Hovered::default(),
    )
}

/// `UiButtonKids`: one colour with dark edges and a text that fits into it.
pub fn button(
    action: impl Component,
    text: &str,
    size: [f32; 2],
    letters: f32,
    color: Color,
) -> impl Bundle {
    let colors = button_colors(Shades::new(color, BUTTONS));
    (action, colors, plate(text, size, letters))
}

/// What a button looks like, but for its colour. Text with several lines keeps its size.
pub fn plate(text: &str, [width, height]: [f32; 2], letters: f32) -> impl Bundle {
    let room = width - 8.0;
    let letters = if text.contains('\n') {
        letters
    } else {
        letters.min((height - 6.0) / LINE)
    };
    let caption = Caption::new(text, letters, Color::WHITE).shadowed();
    let caption = if text.contains('\n') {
        caption.side(Side::Middle).wrapped(room)
    } else {
        caption.fitting(room, 12.0)
    };
    (centered(width, height), children![edges(), caption])
}

/// `Gloss`.
fn edges() -> impl Bundle {
    let shade = |flip_x, flip_y| ImageNode {
        color: black(0.357),
        flip_x,
        flip_y,
        ..default()
    };
    let [height, width] = SHADE.map(unit);
    let whole = percent(100);
    let edge = |left, top, width, height| Node {
        position_type: PositionType::Absolute,
        left,
        top,
        width,
        height,
        ..default()
    };
    let right = Node {
        left: auto(),
        right: px(0),
        ..edge(px(0), px(0), width, whole)
    };
    let bottom = Node {
        top: auto(),
        bottom: px(0),
        ..edge(px(0), px(0), whole, height)
    };
    (
        Pickable::IGNORE,
        covering(),
        children![
            (
                Picture("fade_down"),
                shade(false, true),
                Pickable::IGNORE,
                edge(px(0), px(0), whole, height),
            ),
            (
                Picture("fade_down"),
                shade(false, false),
                Pickable::IGNORE,
                bottom,
            ),
            (
                Picture("fade_left"),
                shade(false, false),
                Pickable::IGNORE,
                edge(px(0), px(0), width, whole),
            ),
            (
                Picture("fade_left"),
                shade(true, false),
                Pickable::IGNORE,
                right,
            ),
        ],
    )
}

/// The red cross at the top right corner of a window.
pub fn close_button(action: impl Component) -> impl Bundle {
    let shades = Shades::new(CLOSE, CLOSE_BUTTONS);
    picture_button(action, ("exit", "X"), 35.0, shades, false)
}

/// The arrows of a setting with a few values.
fn arrow_button(action: impl Component, to_the_left: bool) -> impl Bundle {
    let picture = ("arrow", if to_the_left { "<" } else { ">" });
    let shades = Shades::new(Color::WHITE, ARROWS);
    picture_button(action, picture, 40.0, shades, to_the_left)
}

fn picture_button(
    action: impl Component,
    (picture, letter): (&'static str, &'static str),
    size: f32,
    shades: Shades,
    flip_x: bool,
) -> impl Bundle {
    let [color, ..] = shades.0;
    (
        action,
        sized(size, size),
        Hovered::default(),
        HoverSfx::default(),
        HoverChildImageTint::new(shades),
        children![
            (
                Picture(picture),
                Pickable::IGNORE,
                covering(),
                ImageNode {
                    color,
                    flip_x,
                    ..default()
                },
            ),
            stand_in(picture, letter, 0.9 * size, color),
        ],
    )
}

/// The question of the first start is there before the pictures, and the server list can be. A
/// letter takes the place of those that say something.
fn stand_in(picture: &'static str, letter: &'static str, size: f32, color: Color) -> impl Bundle {
    (
        StandIn(picture),
        Pickable::IGNORE,
        Node {
            display: Display::None,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..covering()
        },
        children![Caption::new(letter, size, color)],
    )
}

/// A setting that is on or off: a ring, in which there is a disc if it is on (`BoolSetting`).
/// `mark` finds the disc again. Only the ring takes the colours of the button.
pub fn ring_button(action: impl Component, mark: impl Component, on: bool) -> impl Bundle {
    let round = |node| Node {
        display: Display::None,
        border_radius: BorderRadius::MAX,
        ..node
    };
    let empty = Node {
        border: UiRect::all(unit(4.0)),
        ..covering()
    };
    (
        action,
        sized(40.0, 40.0),
        Hovered::default(),
        HoverSfx::default(),
        HoverChildImageTint::new(Shades::new(Color::WHITE, PLAIN)),
        children![
            (
                Picture("ring"),
                Pickable::IGNORE,
                covering(),
                children![(
                    mark,
                    Picture("disc"),
                    Pickable::IGNORE,
                    shown(on),
                    placed(10.0, 10.0, 20.0, 20.0),
                    children![(
                        StandIn("disc"),
                        Pickable::IGNORE,
                        round(covering()),
                        BackgroundColor(Color::WHITE),
                    )],
                )],
            ),
            (
                StandIn("ring"),
                Pickable::IGNORE,
                round(empty),
                BorderColor::all(Color::WHITE),
            ),
        ],
    )
}

/// A setting with a few values, one of which stands between two arrows (`ScrollSettings`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chooser {
    pub names: &'static [&'static str],
    pub chosen: usize,
}

impl Chooser {
    /// Goes on by `step` values, but not over the ends.
    pub fn go(&mut self, step: isize) {
        let last = self.names.len() - 1;
        self.chosen = self.chosen.saturating_add_signed(step).min(last);
    }

    /// Whether there is another value before the chosen one, or behind it.
    fn goes_on(self, to_the_left: bool) -> bool {
        if to_the_left {
            self.chosen > 0
        } else {
            self.chosen + 1 < self.names.len()
        }
    }
}

/// The name of the chosen value.
#[derive(Component)]
struct ChosenName;

#[derive(Component)]
struct Arrow {
    to_the_left: bool,
}

/// The arrows send `before` and `after`. The letters get smaller where a name has no room.
pub fn chooser<'a, A: Component>(
    parent: &'a mut ChildSpawnerCommands,
    chooser: Chooser,
    [before, after]: [A; 2],
    width: f32,
    letters: f32,
) -> EntityCommands<'a> {
    let arrow = |place: &mut ChildSpawnerCommands, action, to_the_left| {
        let is_shown = shown(chooser.goes_on(to_the_left));
        place.spawn((
            Arrow { to_the_left },
            is_shown,
            arrow_button(action, to_the_left),
        ));
    };
    let name = Caption::new(chooser.names[chooser.chosen], letters, Color::WHITE);
    let mut place = parent.spawn((chooser, sized(width, 40.0)));
    place.with_children(|place| {
        arrow(place, before, true);
        place.spawn((
            centered(width - 80.0, 40.0),
            children![(ChosenName, name.fitting(width - 80.0, 18.0))],
        ));
        arrow(place, after, false);
    });
    place
}

/// `ScrollSettings` `0x103A940`: there is no arrow where the values end.
fn show_choosers(
    choosers: Query<(Entity, &Chooser), Changed<Chooser>>,
    children: Query<&Children>,
    mut arrows: Query<(&Arrow, &mut Visibility)>,
    mut names: Query<&mut Caption, With<ChosenName>>,
) {
    for (entity, chooser) in &choosers {
        for child in children.iter_descendants(entity) {
            if let Ok((arrow, mut visibility)) = arrows.get_mut(child) {
                visibility.set_if_neq(shown(chooser.goes_on(arrow.to_the_left)));
            }
            if let Ok(mut name) = names.get_mut(child) {
                Caption::set(&mut name, chooser.names[chooser.chosen], Color::WHITE);
            }
        }
    }
}

/// A white box with a black tick in it. `mark` finds the tick again.
pub fn tick_box(mark: impl Component, size: f32, tick: f32, on: bool) -> impl Bundle {
    (
        Pickable::IGNORE,
        centered(size, size),
        BackgroundColor(Color::WHITE),
        children![(
            mark,
            Picture("tick"),
            Pickable::IGNORE,
            shown(on),
            sized(tick, tick),
            ImageNode {
                color: Color::BLACK,
                ..default()
            },
            children![stand_in("tick", "X", tick, Color::BLACK)],
        )],
    )
}

/// Whether something of a window is visible while the window is.
pub fn shown(on: bool) -> Visibility {
    if on {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    }
}

/// A number that the player drags.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Slider {
    pub value: f32,
    pub least: f32,
    pub most: f32,
    /// The value is a multiple of this.
    pub step: f32,
}

const SLIDER: [f32; 2] = [230.0, 40.0];
/// The bar that shows how large the value is.
const SLIDER_BAR: [f32; 2] = [225.11, 10.0];
/// The way of the handle's middle begins `GAP` behind the left end.
const SLIDER_WAY: f32 = 210.0;
const SLIDER_HANDLE: f32 = 15.0;

impl Slider {
    fn share(&self) -> f32 {
        ((self.value - self.least) / (self.most - self.least)).clamp(0.0, 1.0)
    }

    fn move_to(&mut self, share: f32) {
        let value = self.least + share.clamp(0.0, 1.0) * (self.most - self.least);
        self.value = (value / self.step).round() * self.step;
    }
}

/// The coloured part of the track, up to the handle.
#[derive(Component)]
struct SliderFill;

#[derive(Component)]
struct SliderHandle;

/// `mark` finds it again. `ground` is the colour of the bar where the value does not reach.
pub fn slider(
    parent: &mut ChildSpawnerCommands,
    mark: impl Component,
    slider: Slider,
    ground: Color,
) {
    let [width, height] = SLIDER;
    let [length, thickness] = SLIDER_BAR;
    let bar = |length| placed(0.0, 0.5 * (height - thickness), length, thickness);
    parent.spawn((
        mark,
        slider,
        Hovered::default(),
        HoverChildImageTint::new(Shades::new(Color::WHITE, PLAIN)),
        RelativeCursorPosition::default(),
        sized(width, height),
        children![
            (Pickable::IGNORE, bar(length), BackgroundColor(ground)),
            (SliderFill, Pickable::IGNORE, bar(0.0), BackgroundColor(TAB)),
            // The pointer over it makes a sound, and the colours of the slider are only its.
            (
                SliderHandle,
                Hovered::default(),
                HoverSfx::default(),
                placed(0.0, 0.0, SLIDER_HANDLE, height),
                // By itself it would stay a square.
                ImageNode::solid_color(Color::WHITE).with_mode(NodeImageMode::Stretch),
            ),
        ],
    ));
}

/// Follows the pointer while the button that was pressed on the slider is held.
fn move_sliders(
    mut presses: MessageReader<PointerPress>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut held: Local<Option<Entity>>,
    parents: Query<&ChildOf>,
    mut sliders: Query<(&mut Slider, &RelativeCursorPosition)>,
) {
    for press in presses.read() {
        let slider = match parents.get(press.entity) {
            Ok(slider) if sliders.contains(slider.parent()) => slider.parent(),
            _ => press.entity,
        };
        if press.button == PointerButton::Primary && sliders.contains(slider) {
            *held = Some(slider);
        }
    }
    if !mouse.pressed(MouseButton::Left) {
        *held = None;
    }
    if let Some(entity) = *held
        && let Ok((mut slider, pointer)) = sliders.get_mut(entity)
        && let Some(place) = pointer.normalized
    {
        let mut moved = *slider;
        // The position is measured from the middle, in widths of the whole node.
        moved.move_to((SLIDER[0] * (place.x + 0.5) - GAP) / SLIDER_WAY);
        slider.set_if_neq(moved);
    }
}

type SliderPart = Or<(With<SliderFill>, With<SliderHandle>)>;

fn show_sliders(
    sliders: Query<(&Slider, &Children), Changed<Slider>>,
    mut parts: Query<(&mut Node, Has<SliderFill>), SliderPart>,
) {
    for (slider, children) in &sliders {
        let share = slider.share();
        let mut parts = parts.iter_many_mut(children);
        while let Some(part) = parts.fetch_next() {
            // The track is a child as well.
            let Ok((mut node, is_fill)) = part else {
                continue;
            };
            if is_fill {
                node.width = unit(share * SLIDER_BAR[0]);
            } else {
                node.left = unit(GAP + share * SLIDER_WAY - 0.5 * SLIDER_HANDLE);
            }
        }
    }
}

/// A view that moves over its content with the wheel, by so many units with each step
/// (`ScrollRect.m_ScrollSensitivity`).
#[derive(Component)]
pub struct Scroll(f32);

/// Shows where a [`Scroll`] stands, and moves it.
#[derive(Component)]
struct Handle {
    view: Entity,
    /// The way from its upper end to its lower one if it fills the bar, and the room that is left
    /// at both ends of that.
    track: f32,
    gap: f32,
}

/// A view onto something that can be higher.
pub fn scroll_window(window: Node, wheel_step: f32) -> impl Bundle {
    (
        Scroll(wheel_step),
        Hovered::default(),
        ScrollPosition::default(),
        Node {
            overflow: Overflow::scroll_y(),
            ..window
        },
    )
}

/// The handle of a bar with this size, for the view that it moves. The original colours a
/// picture that is switched off when the pointer is over it, so its handle always looks the same.
pub fn scroll_handle(
    view: Entity,
    [width, height]: [f32; 2],
    gap: f32,
    color: Color,
) -> impl Bundle {
    let [width, track] = [width, height].map(|side| side - 2.0 * gap);
    (
        Handle { view, track, gap },
        placed(gap, gap, width, track),
        BackgroundColor(color),
    )
}

/// A view of a fixed size onto something that can be higher, with a bar at its right side.
pub fn scroll_view(
    parent: &mut ChildSpawnerCommands,
    [width, height]: [f32; 2],
    bar: Color,
    content: Node,
    fill: impl FnOnce(&mut ChildSpawnerCommands),
) {
    let frame = Node {
        align_items: AlignItems::Stretch,
        ..sized(width, height)
    };
    parent.spawn(frame).with_children(|frame| {
        let window = column(width - BAR, height, 0.0);
        let mut view = frame.spawn(scroll_window(window, WHEEL_STEP));
        view.with_children(|view| {
            view.spawn(content).with_children(fill);
        });
        let handle = scroll_handle(view.id(), [BAR, height], GAP, bar);
        frame.spawn(sized(BAR, height)).with_child(handle);
    });
}

/// Pixels of the window in a unit.
fn pixels_per_unit(window: &Window) -> f32 {
    window.height() / 1080.0
}

/// How far a view can move, in pixels of the window.
fn range(node: &ComputedNode) -> f32 {
    ((node.content_size.y - node.size.y) * node.inverse_scale_factor).max(0.0)
}

fn scroll_with_wheel(
    mut wheel: MessageReader<MouseWheel>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut views: Query<(&Scroll, &Hovered, &ComputedNode, &mut ScrollPosition)>,
    mut sound: UiSound,
) {
    let (mut steps, mut pixels) = (0.0, 0.0);
    for wheel in wheel.read() {
        match wheel.unit {
            MouseScrollUnit::Line => steps += wheel.y * pixels_per_unit(&window),
            MouseScrollUnit::Pixel => pixels += wheel.y,
        }
    }
    if steps == 0.0 && pixels == 0.0 {
        return;
    }
    for (scroll, hovered, node, mut position) in &mut views {
        if !hovered.get() {
            continue;
        }
        let way = steps * scroll.0 + pixels;
        let next = (position.y - way).clamp(0.0, range(node));
        if next != position.y {
            position.y = next;
            sound.scroll();
        }
    }
}

fn scroll_with_handle(
    mut drags: MessageReader<PointerDrag>,
    handles: Query<&Handle>,
    mut views: Query<(&ComputedNode, &mut ScrollPosition), With<Scroll>>,
) {
    for drag in drags.read() {
        if let Ok(handle) = handles.get(drag.entity)
            && let Ok((node, mut position)) = views.get_mut(handle.view)
        {
            let share = node.content_size.y / node.size.y.max(1.0);
            position.y = (position.y + drag.delta.y * share).clamp(0.0, range(node));
        }
    }
}

fn place_handles(
    mut handles: Query<(&Handle, &mut Node)>,
    views: Query<(&ComputedNode, &ScrollPosition), With<Scroll>>,
) {
    for (handle, mut place) in &mut handles {
        let Ok((node, position)) = views.get(handle.view) else {
            continue;
        };
        let content = (node.content_size.y * node.inverse_scale_factor).max(1.0);
        let height = node.size.y * node.inverse_scale_factor;
        let top = unit(handle.gap + handle.track * position.y / content.max(height));
        let length = unit(handle.track * (height / content).min(1.0));
        if place.top != top || place.height != length {
            (place.top, place.height) = (top, length);
        }
    }
}

/// `CanvasGroup`: how strongly a box shows, with everything in it.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Group(pub f32);

impl Group {
    /// Goes on towards `goal`, as far as it gets in this time when the whole way from one end
    /// to the other takes `whole` seconds.
    pub fn fade(self, goal: f32, seconds: f32, whole: f32) -> Self {
        let step = seconds / whole;
        Self(self.0 + (goal - self.0).clamp(-step, step))
    }
}

/// How strongly the colour and the picture of a part of a [`Group`] show by themselves.
#[derive(Component, Clone, Copy)]
struct Strength([f32; 2]);

type GroupPart<'a> = (
    &'a mut BackgroundColor,
    Option<&'a mut ImageNode>,
    Option<&'a mut Opacity>,
    Option<&'a Strength>,
);

fn show_groups(
    mut commands: Commands,
    groups: Query<(Entity, &Group)>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    mut parts: Query<GroupPart>,
) {
    for (root, group) in &groups {
        let mut ancestors = parents.iter_ancestors(root);
        if ancestors.any(|entity| groups.contains(entity)) {
            // The outer group knows about this one.
            continue;
        }
        let mut open = vec![(root, group.0)];
        while let Some((entity, share)) = open.pop() {
            let Ok((mut color, image, opacity, strength)) = parts.get_mut(entity) else {
                continue;
            };
            if let Some(mut opacity) = opacity {
                // A text fades its letters itself.
                opacity.set_if_neq(Opacity(share));
                continue;
            }
            let strength = strength.copied().unwrap_or_else(|| {
                let image = image.as_ref().map_or(0.0, |image| image.color.alpha());
                let strength = Strength([color.0.alpha(), image]);
                commands.entity(entity).insert(strength);
                strength
            });
            let faded = color.0.with_alpha(strength.0[0] * share);
            color.set_if_neq(BackgroundColor(faded));
            if let Some(mut image) = image {
                let alpha = strength.0[1] * share;
                if image.color.alpha() != alpha {
                    image.color.set_alpha(alpha);
                }
            }
            for &child in children.get(entity).into_iter().flatten() {
                let own = groups.get(child).map_or(1.0, |(_, group)| group.0);
                open.push((child, share * own));
            }
        }
    }
}

/// The sounds of the interface.
#[derive(SystemParam)]
pub struct UiSound<'w, 's> {
    commands: Commands<'w, 's>,
    time: Res<'w, Time>,
    settings: Res<'w, GameSettings>,
    handles: Option<Res<'w, MenuAudioHandles>>,
    cooldown: ResMut<'w, UiSfxCooldown>,
}

impl UiSound<'_, '_> {
    pub fn press(&mut self) {
        if let Some(handles) = &self.handles {
            play_btn_sfx(&mut self.commands, handles, self.settings.master_volume());
        }
    }

    pub fn scroll(&mut self) {
        if let Some(handles) = &self.handles {
            play_scroll_sfx(
                &mut self.commands,
                handles,
                &mut self.cooldown,
                self.time.elapsed_secs_f64(),
                self.settings.master_volume(),
            );
        }
    }
}

/// Which of the buttons with an action `A` has been pressed.
#[derive(SystemParam)]
pub struct Presses<'w, 's, A: Component> {
    clicks: MessageReader<'w, 's, PointerClick>,
    parents: Query<'w, 's, &'static ChildOf>,
    actions: Query<'w, 's, (&'static A, Has<Silent>)>,
    sound: UiSound<'w, 's>,
}

impl<A: Component + Clone> Presses<'_, '_, A> {
    pub fn read(&mut self) -> Vec<A> {
        let clicks = self.clicks.read();
        let clicks = clicks.filter(|click| click.button == PointerButton::Primary);
        let pressed: Vec<(A, bool)> = clicks
            .filter_map(|click| {
                let parents = self.parents.iter_ancestors(click.entity);
                let action = std::iter::once(click.entity)
                    .chain(parents.take(DEEPEST_CHILD))
                    .find_map(|entity| self.actions.get(entity).ok());
                action.map(|(action, is_silent)| (action.clone(), is_silent))
            })
            .collect();
        for _ in pressed.iter().filter(|(_, is_silent)| !is_silent) {
            self.sound.press();
        }
        pressed.into_iter().map(|(action, _)| action).collect()
    }
}

/// What the pieces of a window do in `Update`. The window itself comes in between: it takes
/// what the player has moved, and says what is to be shown.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KitSystems {
    Move,
    Show,
}

pub fn install(app: &mut App) {
    drop_down::install(app);
    app.configure_sets(
        Update,
        (KitSystems::Move, KitSystems::Show)
            .chain()
            .before(HoverSystems),
    )
    .add_systems(
        Update,
        (
            (
                (scroll_with_wheel, scroll_with_handle).chain(),
                move_sliders,
            )
                .in_set(KitSystems::Move),
            (show_choosers, show_sliders, place_handles, tabs::show_tabs).in_set(KitSystems::Show),
        ),
    )
    .add_systems(
        PostUpdate,
        // Texts are drawn after this.
        show_groups.before(caption::CaptionSystems),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the screen shows where a translucent colour lies over a grey, as it is written.
    fn over(ground: f32, color: Color) -> f32 {
        let light = Color::srgb(ground, ground, ground).to_linear().red;
        let color = color.to_linear();
        let mixed = light + (color.red - light) * color.alpha;
        Color::linear_rgb(mixed, mixed, mixed).to_srgba().red
    }

    #[test]
    fn translucent_colours_mix_as_in_the_original() {
        for ground in [0.0, 0.25, 0.5, 1.0] {
            assert!((over(ground, black(0.5)) - 0.5 * ground).abs() < 0.02);
            // Light over a middle grey comes out up to 0.1 darker than in the original.
            let goal = ground + (1.0 - ground) * 0.5;
            assert!((over(ground, white(0.5)) - goal).abs() < 0.1);
        }
        assert_eq!(glass(rgb(0x730000), 0.0).alpha(), 0.0);
    }
}
