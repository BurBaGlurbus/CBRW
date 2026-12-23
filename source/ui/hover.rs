//! What the pointer does with a button: Unity's four colours, the growing of `ButtonHoverAnim`,
//! and the sounds.
//!
//! Measured directly from the `Button`s of `level0` & `level2` and from `GameAssembly.dll`:
//! - A button has one colour each for "nobody touches it", "under the pointer", "pressed" and
//!   "pressed last" (`ColorBlock`), and takes 0.1 s from one to the next. They are multiplied with
//!   the colour of its picture.
//! - `ButtonHoverAnim` (`0x177D6D0`): `scaleOffset = 0.1`, `lerpRate = 25.0`, `snapEps = 0.02`.

use super::caption::Tint;
use crate::sound::{MenuAudioHandles, UiSfxCooldown, play_hover_sfx};
use bevy::{
    picking::{events::PointerPress, hover::Hovered, pointer::PointerButton},
    prelude::*,
};
use fps_controller::settings::GameSettings;

/// Measured `UnityEngine.UI.Button.m_FadeDuration` (`0.100 s`) across `level0` & `level2`.
pub const BUTTON_COLOR_FADE_SECS: f32 = 0.10;

/// Measured `ButtonHoverAnim` (`0x177D920` / `0x177D6D0`) constants.
pub const HOVER_SCALE_OFFSET: f32 = 0.1;
pub const HOVER_LERP_RATE: f32 = 25.0;
pub const HOVER_SNAP_EPS: f32 = 0.02;

/// What Unity's `ColorBlock` of a button says, in the order of [`State`].
pub type ColorBlock = [u32; 4];

/// The words of the main menu and of the pause menu.
pub const MENU_WORDS: ColorBlock = [0xFFFFFF, 0xFFF5C4, 0xFFFFFF, 0xFFFFFF];
/// `UiButtonKids`, the coloured buttons with dark edges.
pub const BUTTONS: ColorBlock = [0xFFFFFF, 0xBEBEBE, 0x808080, 0xF5F5F5];
/// The names of the pages at the top of a window.
pub const TABS: ColorBlock = [0xE2E2E2, 0xF5F5F5, 0xFFFFFF, 0xFFFFFF];
/// The red cross of a window.
pub const CLOSE_BUTTONS: ColorBlock = [0xFFFFFF, 0xB9B9B9, 0x898989, 0xF5F5F5];
/// The arrows of a setting with a few values.
pub const ARROWS: ColorBlock = [0xFFFFFF, 0xA0A9BE, 0x494E67, 0x959595];
/// What Unity gives to everything that has no colours of its own: rings, sliders, lists.
pub const PLAIN: ColorBlock = [0xFFFFFF, 0xF5F5F5, 0xC8C8C8, 0xF5F5F5];

/// What happens to a button (`Selectable.currentSelectionState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Normal,
    Over,
    Pressed,
    /// It was pressed last. It stays so until the mouse presses something else, and does not
    /// show then that the pointer is over it.
    Selected,
}

/// The colours of a button in each [`State`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shades(pub [Color; 4]);

impl Shades {
    /// Those of a picture with this colour.
    pub fn new(base: Color, block: ColorBlock) -> Self {
        let base = base.to_srgba();
        Self(block.map(|shade| {
            let [_, red, green, blue] = shade.to_be_bytes().map(|value| f32::from(value) / 255.0);
            let color = Vec3::new(red, green, blue) * base.to_vec3();
            Srgba::from_vec3(color).with_alpha(base.alpha).into()
        }))
    }
}

/// On the way from the colour of one state to that of another (`Graphic.CrossFadeColor`).
#[derive(Clone, Copy, Debug)]
struct Fade {
    shades: Shades,
    /// How much of each shade there was at the start.
    from: [f32; 4],
    state: State,
    /// Of the way.
    share: f32,
}

impl Fade {
    fn new(shades: Shades) -> Self {
        Self {
            shades,
            from: [1.0, 0.0, 0.0, 0.0],
            state: State::Normal,
            share: 1.0,
        }
    }

    /// How much of each shade there is now.
    fn parts(&self) -> [f32; 4] {
        let mut parts = self.from.map(|part| part * (1.0 - self.share));
        parts[self.state as usize] += self.share;
        parts
    }

    fn color(&self) -> Color {
        let colors = self.shades.0.iter().zip(self.parts());
        let mixed = colors.map(|(color, part)| part * color.to_srgba().to_vec4());
        Srgba::from_vec4(mixed.sum()).into()
    }

    /// Returns whether the colour is another one now.
    fn go_on(&mut self, state: State, seconds: f32) -> bool {
        if state != self.state {
            (self.from, self.state, self.share) = (self.parts(), state, 0.0);
        }
        let is_moving = self.share < 1.0;
        self.share = (self.share + seconds / BUTTON_COLOR_FADE_SECS).min(1.0);
        is_moving
    }
}

/// Colours the picture of a button, or its background if it has none.
#[derive(Component, Clone, Copy, Debug)]
pub struct HoverBgTint(Fade);

impl HoverBgTint {
    pub fn new(shades: Shades) -> Self {
        Self(Fade::new(shades))
    }

    /// Gives a button other colours. The one that shows follows at once.
    pub fn set(&mut self, shades: Shades) {
        self.0.shades = shades;
    }
}

/// Colours the pictures and texts right below a button, where those are its `targetGraphic`.
#[derive(Component, Clone, Copy, Debug)]
pub struct HoverChildImageTint(Fade);

impl HoverChildImageTint {
    pub fn new(shades: Shades) -> Self {
        Self(Fade::new(shades))
    }

    pub fn menu_text() -> Self {
        Self::new(Shades::new(Color::WHITE, MENU_WORDS))
    }
}

/// What the mouse has pressed (`EventSystem`).
#[derive(Resource, Debug, Default)]
struct Pressed {
    /// As long as the left button is held, wherever the pointer goes meanwhile.
    held: Option<Entity>,
    /// Until something else is pressed.
    last: Option<Entity>,
}

impl Pressed {
    fn state(&self, button: Entity, is_over: bool) -> State {
        if self.held == Some(button) {
            State::Pressed
        } else if self.last == Some(button) {
            State::Selected
        } else if is_over {
            State::Over
        } else {
            State::Normal
        }
    }
}

type Tinted = Or<(With<HoverBgTint>, With<HoverChildImageTint>)>;

fn notice_presses(
    mut presses: MessageReader<PointerPress>,
    mouse: Res<ButtonInput<MouseButton>>,
    parents: Query<&ChildOf>,
    buttons: Query<(), Tinted>,
    mut pressed: ResMut<Pressed>,
) {
    if mouse.just_pressed(MouseButton::Left) {
        // It may be beside all buttons, and nobody tells about that.
        *pressed = Pressed::default();
    }
    for press in presses.read() {
        let mut above = std::iter::once(press.entity).chain(parents.iter_ancestors(press.entity));
        let button = above.find(|&entity| buttons.contains(entity));
        if press.button == PointerButton::Primary {
            (pressed.held, pressed.last) = (button, button);
        } else if button != pressed.last {
            pressed.last = None;
        }
    }
    if !mouse.pressed(MouseButton::Left) {
        pressed.held = None;
    }
}

/// Crab Game `ButtonHoverAnim` (`0x177D6D0`): smooth scale-up on pointer hover.
#[derive(Component, Clone, Copy, Debug)]
pub struct HoverScale {
    pub offset: f32,
    pub target: f32,
    pub current: f32,
    pub done: bool,
}

impl Default for HoverScale {
    fn default() -> Self {
        Self::with_offset(HOVER_SCALE_OFFSET)
    }
}

impl HoverScale {
    pub fn with_offset(offset: f32) -> Self {
        Self {
            offset,
            target: 0.0,
            current: 1.0,
            done: true,
        }
    }

    pub fn enter(&mut self) {
        self.target = 1.0;
        self.done = false;
    }

    pub fn exit(&mut self) {
        self.target = 0.0;
        self.done = false;
    }

    pub fn step(&mut self, dt: f32) -> f32 {
        if self.done {
            return self.current;
        }
        let goal = 1.0 + self.offset * self.target;
        let alpha = (dt * HOVER_LERP_RATE).clamp(0.0, 1.0);
        self.current += (goal - self.current) * alpha;
        if (goal - self.current).abs()
            < HOVER_SNAP_EPS * (self.offset / HOVER_SCALE_OFFSET).max(0.25)
        {
            self.current = goal;
            self.done = true;
        }
        self.current
    }
}

/// Marker that plays a crisp UI hover tick SFX when pointer enters (`false -> true`).
#[derive(Component, Default, Clone, Copy)]
pub struct HoverSfx {
    was_hovered: bool,
}

/// All of this happens in `Update`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HoverSystems;

pub fn install(app: &mut App) {
    app.init_resource::<Pressed>().add_systems(
        Update,
        (
            sync_hover_sfx,
            sync_hover_scales,
            step_hover_scales,
            notice_presses,
            step_hover_bg_tints,
            step_hover_child_image_tints,
        )
            .chain()
            .in_set(HoverSystems),
    );
}

fn sync_hover_sfx(
    mut commands: Commands,
    time: Res<Time>,
    settings: Res<GameSettings>,
    sfx: Option<Res<MenuAudioHandles>>,
    mut cooldown: ResMut<UiSfxCooldown>,
    mut items: Query<(&Hovered, &mut HoverSfx)>,
) {
    let Some(sfx) = sfx else {
        return;
    };
    let now = time.elapsed_secs_f64();
    let vol = settings.master_volume();
    for (hovered, mut state) in &mut items {
        let cur = hovered.get();
        if cur && !state.was_hovered {
            play_hover_sfx(&mut commands, &sfx, &mut cooldown, now, vol);
        }
        state.was_hovered = cur;
    }
}

fn sync_hover_scales(mut buttons: Query<(&Hovered, &mut HoverScale), Changed<Hovered>>) {
    for (hovered, mut scale) in &mut buttons {
        if hovered.get() {
            scale.enter();
        } else {
            scale.exit();
        }
    }
}

fn step_hover_scales(time: Res<Time>, mut buttons: Query<(&mut HoverScale, &mut UiTransform)>) {
    let dt = time.delta_secs();
    for (mut hover, mut tf) in &mut buttons {
        if hover.done {
            continue;
        }
        let s = hover.step(dt);
        tf.scale = Vec2::splat(s);
    }
}

type Tinting<'a> = (
    Entity,
    &'a Hovered,
    &'a mut HoverBgTint,
    &'a mut BackgroundColor,
    Option<&'a mut ImageNode>,
);

fn step_hover_bg_tints(time: Res<Time>, pressed: Res<Pressed>, mut buttons: Query<Tinting>) {
    for (button, hovered, mut tint, mut ground, picture) in &mut buttons {
        // Somebody may have given it other colours.
        let is_new = tint.is_changed();
        let state = pressed.state(button, hovered.get());
        let fade = &mut tint.bypass_change_detection().0;
        if !fade.go_on(state, time.delta_secs()) && !is_new {
            continue;
        }
        if let Some(mut picture) = picture {
            picture.color = fade.color();
        } else {
            ground.set_if_neq(BackgroundColor(fade.color()));
        }
    }
}

fn step_hover_child_image_tints(
    time: Res<Time>,
    pressed: Res<Pressed>,
    mut buttons: Query<(Entity, &Hovered, &mut HoverChildImageTint, &Children)>,
    mut images: Query<&mut ImageNode>,
    mut texts: Query<&mut Tint>,
) {
    for (button, hovered, mut tint, children) in &mut buttons {
        let is_new = tint.is_changed();
        let state = pressed.state(button, hovered.get());
        let fade = &mut tint.bypass_change_detection().0;
        if !fade.go_on(state, time.delta_secs()) && !is_new {
            continue;
        }
        let color = fade.color();
        for &child in children {
            if let Ok(mut text) = texts.get_mut(child) {
                text.set_if_neq(Tint(color));
            } else if let Ok(mut image) = images.get_mut(child) {
                image.color = color;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color::srgb(0.8, 0.0, 0.0);

    #[test]
    fn a_picture_keeps_its_own_colour_below_that_of_its_button() {
        let Shades([normal, over, ..]) = Shades::new(RED.with_alpha(0.5), BUTTONS);
        assert_eq!(normal, RED.with_alpha(0.5));
        let expected = Srgba::new(0.8 * 190.0 / 255.0, 0.0, 0.0, 0.5);
        assert!((over.to_srgba().red - expected.red).abs() < 1e-6);
        assert_eq!(over.alpha(), expected.alpha);
    }

    #[test]
    fn a_button_takes_a_tenth_of_a_second_to_the_next_colour() {
        let [normal, over, pressed, _] = Shades::new(Color::WHITE, ARROWS).0;
        let mut fade = Fade::new(Shades::new(Color::WHITE, ARROWS));
        assert!(!fade.go_on(State::Normal, 1.0));
        assert_eq!(fade.color(), normal);
        assert!(fade.go_on(State::Over, 0.05));
        let half = normal.to_srgba().mix(&over.to_srgba(), 0.5);
        assert!((fade.color().to_srgba().red - half.red).abs() < 1e-5);
        // From where it is, and not from the colour that it was on its way to.
        assert!(fade.go_on(State::Pressed, 0.0));
        assert!((fade.color().to_srgba().red - half.red).abs() < 1e-5);
        assert!(fade.go_on(State::Pressed, 0.1));
        assert!((fade.color().to_srgba().red - pressed.to_srgba().red).abs() < 1e-5);
        assert!(!fade.go_on(State::Pressed, 0.1));
    }

    #[test]
    fn what_was_pressed_last_stays_selected() {
        let [one, other] = [1, 2].map(|number| Entity::from_raw_u32(number).unwrap());
        let held = Pressed {
            held: Some(one),
            last: Some(one),
        };
        // The pointer may have left it.
        assert_eq!(held.state(one, false), State::Pressed);
        let released = Pressed { held: None, ..held };
        assert_eq!(released.state(one, true), State::Selected);
        assert_eq!(released.state(one, false), State::Selected);
        assert_eq!(released.state(other, true), State::Over);
        assert_eq!(released.state(other, false), State::Normal);
    }
}
