//! A player without any sense (`--demo-monkey <minutes>`). It presses keys and buttons at
//! random, goes into lobbies and out of them, opens its own, and plays whatever comes. In
//! the [`demo`](super::demo) everybody else comes and goes meanwhile, hosts vanish or throw
//! the player out, and the line is slow and loses messages.
//!
//! It is there for what no test thinks of: the program must not end early, must not stay on
//! one screen, and must clear away what it has put into the world. For the last one the log
//! counts all things after each change of the screen. The devices are used as a window would
//! use them, but the window itself stays invisible.

use super::{
    Panel, demo,
    field::Field,
    journey::{Journey, Travel},
    kit::NeedsPointer,
    preview::{press_ready, visit, visit_usable},
};
use crate::{AppMode, light::LitMaterial, settings::ui::SettingsUiState};
use bevy::{
    ecs::message::MessageUpdateSystems,
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput, NativeKey},
        mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel},
        touch::TouchPhase,
    },
    picking::{PickingSystems, hover::Hovered},
    prelude::*,
    text::FontAtlasSet,
    window::{CursorMoved, PrimaryWindow, WindowEvent},
};
use fps_controller::{
    controller::FpsSettings,
    online::Online,
    settings::{InputBind, KeyBindings},
};

/// Seconds between two whims, at most.
const LONGEST_PAUSE: f64 = 0.4;
/// How long the monkey stays in a lobby, on average. Some whole games fit into it.
const PATIENCE: f64 = 240.0;
/// How long it looks at a map without a lobby.
const BOREDOM: f64 = 15.0;
/// After so many seconds everything of a screen is there.
const SETTLING: f64 = 3.0;

#[derive(Clone, Copy)]
enum Whim {
    Nothing,
    /// Holds a key of the game for so many seconds, at most.
    Hold(fn(&KeyBindings) -> InputBind, f64),
    Press(KeyCode),
    /// Presses something on the screen, or draws the pointer away from there.
    Click,
    Type,
    Scroll,
    /// Turns the view.
    Turn,
    /// Goes to another player.
    Visit,
    /// Goes to something that can be used, and uses it.
    Use,
    Ready,
    Open(Panel),
    /// A friend's invitation. It can come at any time.
    Invitation,
    /// Gives the window another size. A minimized window has none.
    Resize,
}

use Whim::{
    Click, Hold, Invitation, Nothing, Open, Press, Ready, Resize, Scroll, Turn, Type, Use, Visit,
};

/// How often each whim comes, compared with the others.
type Mood = [(u32, Whim)];

const IN_THE_MENU: &Mood = &[
    (4, Open(Panel::Browser)),
    (4, Open(Panel::Hosting)),
    (4, Open(Panel::Inventory)),
    (1, Invitation),
    (1, Resize),
];
const IN_A_WINDOW: &Mood = &[
    (60, Click),
    (10, Type),
    (10, Scroll),
    (10, Press(KeyCode::Escape)),
    (2, Resize),
];
/// The only button of the loading screen leads out of the lobby.
const ON_THE_WAY: &Mood = &[
    (400, Nothing),
    (1, Click),
    (5, Press(KeyCode::Escape)),
    (1, Invitation),
    (5, Resize),
];
const IN_A_ROUND: &Mood = &[
    (15, Hold(|keys| keys.forward, 3.0)),
    (3, Hold(|keys| keys.backward, 1.0)),
    (4, Hold(|keys| keys.left, 1.0)),
    (4, Hold(|keys| keys.right, 1.0)),
    (8, Hold(|keys| keys.jump, 0.3)),
    (4, Hold(|keys| keys.sprint, 3.0)),
    (4, Hold(|keys| keys.crouch, 2.0)),
    (12, Hold(|keys| keys.left_click, 0.5)),
    (3, Hold(|keys| keys.right_click, 0.5)),
    (3, Hold(|keys| keys.interact, 0.5)),
    (2, Hold(|keys| keys.drop, 0.2)),
    (2, Hold(|keys| keys.inventory, 2.0)),
    (4, Hold(|keys| keys.voip_key, 3.0)),
    (20, Turn),
    (5, Visit),
    (6, Use),
    (3, Ready),
    (2, Scroll),
    (1, Press(KeyCode::Digit1)),
    (1, Press(KeyCode::Digit2)),
    (1, Press(KeyCode::Enter)),
    (1, Press(KeyCode::Escape)),
    (1, Resize),
];

/// The sizes of the window. Half of the time it has the usual one.
const SIZES: [[u32; 2]; 6] = [
    [1920, 1080],
    [1920, 1080],
    [1920, 1080],
    [2560, 1080],
    [640, 720],
    [0, 0],
];

/// Nobody has to stay on a screen for so many seconds, unless the program is so slow that
/// there were only few whims in them.
fn longest_stay(screen: AppMode) -> f64 {
    match screen {
        AppMode::Menu | AppMode::WinScreen => 60.0,
        AppMode::Loading => 120.0,
        _ => 400.0,
    }
}

#[derive(Default)]
struct Monkey {
    now: f64,
    screen: AppMode,
    /// When it came to this screen.
    since: f64,
    /// How many whims it has had there.
    whims: u32,
    is_counted: bool,
    /// When it leaves the lobby.
    leaves: Option<f64>,
    next: f64,
    /// What it holds, and until when.
    held: Vec<(f64, InputBind)>,
    /// How the view turns, in counts of the mouse per second.
    turning: Vec2,
    pointer: Vec2,
    /// Since when the window has a size.
    sized: Option<f64>,
    /// How many times it has seen the main menu and a map.
    visits: [u32; 2],
}

pub fn is_wanted() -> bool {
    demo::option("--demo-monkey").is_some()
}

fn draw(mood: &Mood) -> Whim {
    let all: u32 = mood.iter().map(|(share, _)| share).sum();
    let mut left = fastrand::u32(..all);
    for &(share, whim) in mood {
        match left.checked_sub(share) {
            Some(rest) => left = rest,
            None => return whim,
        }
    }
    Nothing
}

/// Says it like a window, which sends everything twice.
fn send<M: Message + Clone + Into<WindowEvent>>(world: &mut World, message: M) {
    world.write_message::<WindowEvent>(message.clone().into());
    world.write_message(message);
}

fn window(world: &mut World) -> Option<Entity> {
    let mut windows = world.query_filtered::<Entity, With<PrimaryWindow>>();
    windows.single(world).ok()
}

/// Moves the pointer of the program, not that of the computer.
pub(super) fn point_at(world: &mut World, position: Vec2) {
    if let Some(window) = window(world) {
        send(
            world,
            CursorMoved {
                window,
                position,
                delta: None,
            },
        );
    }
}

/// Turns the wheel of the mouse, upwards if `steps` is positive.
pub(super) fn turn_wheel(world: &mut World, steps: f32) {
    if let Some(window) = window(world) {
        send(
            world,
            MouseWheel {
                unit: MouseScrollUnit::Line,
                x: 0.0,
                y: steps,
                window,
                phase: TouchPhase::Moved,
            },
        );
    }
}

pub(super) fn hold(world: &mut World, bind: InputBind, state: ButtonState) {
    let Some(window) = window(world) else {
        return;
    };
    match bind {
        InputBind::Mouse(button) => send(
            world,
            MouseButtonInput {
                button,
                state,
                window,
            },
        ),
        InputBind::Key(key_code) => send(
            world,
            KeyboardInput {
                key_code,
                logical_key: match key_code {
                    KeyCode::Enter => Key::Enter,
                    KeyCode::Escape => Key::Escape,
                    _ => Key::Unidentified(NativeKey::Unidentified),
                },
                state,
                text: None,
                repeat: false,
                window,
            },
        ),
    }
}

fn type_letters(world: &mut World) {
    let Some(window) = window(world) else {
        return;
    };
    for _ in 0..fastrand::usize(1..12) {
        let text = fastrand::choice(["a", "7", "ß", " ", "<b>", "\u{1F980}", "9775241"]);
        let text = text.unwrap_or_default();
        send(
            world,
            KeyboardInput {
                key_code: KeyCode::KeyA,
                logical_key: Key::Character(text.into()),
                state: ButtonState::Pressed,
                text: Some(text.into()),
                repeat: false,
                window,
            },
        );
    }
}

/// The middle of something that can be pressed, and half of its size.
fn find_button(world: &mut World, is_field: bool) -> Option<(Vec2, Vec2)> {
    let window = window(world)?;
    let scale = world.get::<Window>(window)?.scale_factor();
    let mut nodes = world.query_filtered::<(
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
        Has<Field>,
    ), With<Hovered>>();
    let nodes = nodes.iter(world).filter(|(node, _, visibility, field)| {
        visibility.get() && node.size().min_element() > 0.0 && *field == is_field
    });
    let places = nodes.map(|(node, place, ..)| {
        let half = node.size() / 2.0 / scale;
        (place.translation / scale, half)
    });
    fastrand::choice(places.collect::<Vec<_>>())
}

/// Something whose place is no number stays away for good, and so does what follows it. The
/// answer names its parts.
fn find_nonsense(world: &mut World) -> Option<String> {
    let mut places = world.query::<(Entity, &Transform)>();
    let mut nodes = world.query::<(Entity, &ComputedNode, &UiGlobalTransform)>();
    let place = places.iter(world).find(|(_, place)| !place.is_finite());
    let node = nodes
        .iter(world)
        .find(|(_, node, place)| !node.size().is_finite() || !place.is_finite());
    let entity = place
        .map(|(entity, _)| entity)
        .or(node.map(|(entity, ..)| entity))?;
    let parts = world.inspect_entity(entity).ok()?;
    let names = parts.map(|(_, part)| part.name().shortname().to_string());
    Some(format!(
        "{entity}: {}",
        names.collect::<Vec<_>>().join(", ")
    ))
}

fn is_window_open(world: &mut World) -> bool {
    let mut windows = world.query_filtered::<(), With<NeedsPointer>>();
    windows.iter(world).next().is_some()
}

fn count<A: Asset>(world: &World) -> usize {
    world.resource::<Assets<A>>().len()
}

/// Bevy's pictures of letters, which it never gives up.
fn letters(world: &World) -> usize {
    let fonts = world.resource::<FontAtlasSet>();
    fonts.values().map(Vec::len).sum()
}

impl Monkey {
    fn move_pointer(&mut self, world: &mut World, position: Vec2) {
        self.pointer = position;
        point_at(world, position);
    }

    fn hold(&mut self, world: &mut World, bind: InputBind, longest: f64) {
        if self.held.iter().all(|(_, held)| *held != bind) {
            hold(world, bind, ButtonState::Pressed);
            let until = self.now + longest * fastrand::f64();
            self.held.push((until, bind));
        }
    }

    fn let_go(&mut self, world: &mut World) {
        let now = self.now;
        for (_, bind) in self.held.extract_if(.., |(until, _)| *until <= now) {
            hold(world, bind, ButtonState::Released);
        }
    }

    fn click(&mut self, world: &mut World, is_field: bool) {
        let Some((middle, half)) = find_button(world, is_field) else {
            return;
        };
        let beside = Vec2::new(fastrand::f32(), fastrand::f32()) * 1.6 - 0.8;
        self.move_pointer(world, middle + beside * half);
        self.hold(world, InputBind::Mouse(MouseButton::Left), 0.2);
    }

    fn mood(&self, world: &mut World) -> &'static Mood {
        if world.resource::<SettingsUiState>().open {
            // These are the settings of the player, who wants to keep them.
            return &[(1, Press(KeyCode::Escape))];
        }
        let is_joining = world.resource::<Journey>().is_joining();
        let panel = *world.resource::<State<Panel>>().get();
        match self.screen {
            AppMode::Menu if is_joining => ON_THE_WAY,
            AppMode::Menu if panel == Panel::Closed => IN_THE_MENU,
            AppMode::Loading | AppMode::WinScreen => ON_THE_WAY,
            AppMode::Menu => IN_A_WINDOW,
            _ if is_window_open(world) => IN_A_WINDOW,
            _ => IN_A_ROUND,
        }
    }

    fn follow(&mut self, world: &mut World, whim: Whim) {
        match whim {
            Nothing => {}
            Hold(key, longest) => {
                let bind = key(&world.resource::<FpsSettings>().keys);
                self.hold(world, bind, longest);
            }
            Press(key) => self.hold(world, InputBind::Key(key), 0.1),
            Click => {
                self.click(world, false);
                if fastrand::u8(..8) == 0 {
                    let way = Vec2::new(fastrand::f32(), fastrand::f32()) - 0.5;
                    self.move_pointer(world, self.pointer + 400.0 * way);
                }
            }
            Type => {
                self.click(world, true);
                type_letters(world);
                if fastrand::bool() {
                    self.hold(world, InputBind::Key(KeyCode::Enter), 0.1);
                }
            }
            Scroll => turn_wheel(world, if fastrand::bool() { 1.0 } else { -1.0 }),
            Turn => {
                let way = Vec2::new(fastrand::f32(), fastrand::f32()) - 0.5;
                self.turning = Vec2::new(3000.0, 600.0) * way;
            }
            Visit => visit(world),
            Use => {
                visit_usable(world, None);
                let bind = world.resource::<FpsSettings>().keys.interact;
                self.hold(world, bind, 0.3);
            }
            Ready => press_ready(world),
            Open(panel) => world.resource_mut::<NextState<Panel>>().set(panel),
            Invitation => {
                world.write_message(Travel::Join {
                    lobby: demo::LOBBY,
                    agreed: false,
                });
            }
            Resize => {
                let window = window(world).and_then(|window| world.get_mut::<Window>(window));
                if let (Some(mut window), Some([width, height])) = (window, fastrand::choice(SIZES))
                {
                    window.resolution.set_physical_resolution(width, height);
                }
            }
        }
    }

    /// Whether everything has had the time to find its place in the window.
    fn sees_clearly(&mut self, world: &mut World) -> bool {
        let window = window(world).and_then(|window| world.get::<Window>(window));
        let has_size = window.is_some_and(|window| window.physical_size().min_element() > 0);
        let now = self.now;
        let since = has_size.then(|| *self.sized.get_or_insert(now));
        self.sized = since;
        since.is_some_and(|since| now - since > 1.0)
    }

    /// Leaves a lobby after a while, or goes from it straight into another one.
    fn lose_patience(&mut self, world: &mut World) {
        if self.screen == AppMode::Menu {
            self.leaves = None;
            return;
        }
        let now = self.now;
        let leaves = *self
            .leaves
            .get_or_insert_with(|| now + demo::some_time(PATIENCE));
        let is_bored = !world.contains_resource::<Online>() && now - self.since > BOREDOM;
        if now > leaves || is_bored {
            (self.leaves, self.since, self.whims) = (None, now, 0);
            info!("The monkey has had enough of this place");
            world.write_message(Travel::Leave);
            if fastrand::bool() {
                self.follow(world, Invitation);
            }
        }
    }

    /// Notes what there is on each screen. Returns whether it stays there for too long.
    fn look_around(&mut self, world: &mut World) -> bool {
        let screen = *world.resource::<State<AppMode>>().get();
        if screen != self.screen {
            (self.screen, self.since, self.is_counted) = (screen, self.now, false);
            self.whims = 0;
        }
        let stay = self.now - self.since;
        if stay > SETTLING && !self.is_counted {
            self.is_counted = true;
            match screen {
                AppMode::Menu => self.visits[0] += 1,
                AppMode::Map => self.visits[1] += 1,
                _ => {}
            }
            info!(
                "The monkey is in {screen:?} (menu {}, map {}): {} things, {} meshes, \
                 {} materials, {} pictures, {} of them with letters, {} sounds",
                self.visits[0],
                self.visits[1],
                world.entities().count_spawned(),
                count::<Mesh>(world),
                count::<LitMaterial>(world),
                count::<Image>(world),
                letters(world),
                world.query::<&bevy::audio::AudioSink>().iter(world).count(),
            );
        }
        stay.min(LONGEST_PAUSE / 2.0 * f64::from(self.whims)) > longest_stay(screen)
    }
}

fn live(world: &mut World, mut monkey: Local<Monkey>) {
    let time = world.resource::<Time<Real>>();
    let (now, step) = (time.elapsed_secs_f64(), time.delta_secs());
    monkey.now = now;
    if monkey.look_around(world) {
        error!("The monkey cannot get out of {:?}", monkey.screen);
        world.write_message(AppExit::error());
    }
    if monkey.sees_clearly(world)
        && let Some(thing) = find_nonsense(world)
    {
        error!(
            "The monkey is in {:?}, and this is nowhere: {thing}",
            monkey.screen
        );
        world.write_message(AppExit::error());
    }
    let minutes = demo::option("--demo-monkey").unwrap_or_default();
    if now > 60.0 * minutes as f64 {
        info!("The monkey has lived for {minutes} minutes");
        world.write_message(AppExit::Success);
    }
    monkey.let_go(world);
    monkey.lose_patience(world);
    let delta = monkey.turning * step;
    if delta != Vec2::ZERO {
        send(world, MouseMotion { delta });
    }
    if now >= monkey.next {
        monkey.next = now + LONGEST_PAUSE * fastrand::f64();
        monkey.whims += 1;
        let mood = monkey.mood(world);
        monkey.follow(world, draw(mood));
    }
}

pub fn install(app: &mut App) {
    app.add_systems(
        First,
        live.after(MessageUpdateSystems)
            .before(PickingSystems::Input),
    );
}
