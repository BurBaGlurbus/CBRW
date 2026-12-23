//! Unified Crab Game UI hover highlight, scale animation (`ButtonHoverAnim`), and hover SFX.
//!
//! Measured directly from `level0` & `level2` Unity `Button` `ColorBlock`s and `GameAssembly.dll`:
//! - Main Menu & Pause text buttons: `m_NormalColor = (1, 1, 1, 1)`,
//!   `m_HighlightedColor = (1.000, 0.960, 0.769, 1.0)` (`#FFF5C4`), `m_FadeDuration = 0.100 s`.
//! - `ScrollSetting` `<`/`>` buttons: `norm = (1, 1, 1)`, `hi = (0.63, 0.66, 0.75)`,
//!   `press = (0.29, 0.31, 0.41)`, `fade = 0.100 s`.
//! - `ButtonHoverAnim` (`0x177D6D0`): `scaleOffset = 0.1`, `lerpRate = 25.0`, `snapEps = 0.02`.

use crate::sound::{MenuAudioHandles, UiSfxCooldown, play_hover_sfx};
use bevy::{picking::hover::Hovered, prelude::*};
use fps_controller::settings::GameSettings;

/// Measured `UnityEngine.UI.Button.m_FadeDuration` (`0.100 s`) across `level0` & `level2`.
pub const BUTTON_COLOR_FADE_SECS: f32 = 0.10;

/// Measured Crab Game Main Menu / Pause Menu text highlight color (`level0` #6343, `level2` #4737).
pub const MENU_TEXT_HIGHLIGHT: Color = Color::srgb(1.0, 0.960, 0.769);

/// Measured Crab Game `ScrollSetting` `<`/`>` arrow hover & press tints (`level0` #5376/#5383).
pub const SCROLL_ARROW_HIGHLIGHT: Color = Color::srgb(0.63, 0.66, 0.75);
pub const SCROLL_ARROW_PRESSED: Color = Color::srgb(0.29, 0.31, 0.41);

/// Measured `ButtonHoverAnim` (`0x177D920` / `0x177D6D0`) constants.
pub const HOVER_SCALE_OFFSET: f32 = 0.1;
pub const HOVER_LERP_RATE: f32 = 25.0;
pub const HOVER_SNAP_EPS: f32 = 0.02;

/// Smooth `0.100 s` `ColorBlock` hover & press tint for any button's `BackgroundColor`.
#[derive(Component, Clone, Copy, Debug)]
pub struct HoverBgTint {
    pub normal: Color,
    pub highlighted: Color,
    pub pressed: Color,
    pub blend: f32,
    pub press_blend: f32,
}

impl HoverBgTint {
    pub fn new(normal: Color, highlighted: Color, pressed: Color) -> Self {
        Self {
            normal,
            highlighted,
            pressed,
            blend: 0.0,
            press_blend: 0.0,
        }
    }

    /// Gives a button other colours. The one that shows now follows at once.
    pub fn set_colors(&mut self, [normal, highlighted, pressed]: [Color; 3]) {
        (self.normal, self.highlighted, self.pressed) = (normal, highlighted, pressed);
    }

    /// What shows now.
    pub fn color(&self) -> Color {
        let highlighted = lerp_srgba(self.normal, self.highlighted, self.blend);
        lerp_srgba(highlighted, self.pressed, self.press_blend)
    }

    /// Derive bright hover & crisp press highlights automatically from a base button fill.
    pub fn auto(normal: Color) -> Self {
        let s = normal.to_srgba();
        let hi = Color::srgba(
            (s.red + 0.14).min(1.0),
            (s.green + 0.15).min(1.0),
            (s.blue + 0.20).min(1.0),
            (s.alpha + 0.16).min(1.0),
        );
        let pr = Color::srgba(
            (s.red * 0.78).max(0.0),
            (s.green * 0.78).max(0.0),
            (s.blue * 0.82).max(0.0),
            (s.alpha + 0.18).min(1.0),
        );
        Self::new(normal, hi, pr)
    }
}

/// Smooth `0.100 s` `ColorBlock` hover & press tint applied to child `ImageNode` glyphs/icons
/// (matching Unity `Button.targetGraphic = Text (TMP)`).
#[derive(Component, Clone, Copy, Debug)]
pub struct HoverChildImageTint {
    pub normal: Color,
    pub highlighted: Color,
    pub pressed: Color,
    pub blend: f32,
    pub press_blend: f32,
}

impl HoverChildImageTint {
    pub fn menu_text() -> Self {
        Self {
            normal: Color::WHITE,
            highlighted: MENU_TEXT_HIGHLIGHT,
            pressed: Color::srgb(0.92, 0.88, 0.72),
            blend: 0.0,
            press_blend: 0.0,
        }
    }

    pub fn scroll_arrow() -> Self {
        Self {
            normal: Color::WHITE,
            highlighted: SCROLL_ARROW_HIGHLIGHT,
            pressed: SCROLL_ARROW_PRESSED,
            blend: 0.0,
            press_blend: 0.0,
        }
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

pub fn install(app: &mut App) {
    app.add_systems(
        Update,
        (
            sync_hover_sfx,
            sync_hover_scales,
            step_hover_scales,
            step_hover_bg_tints,
            step_hover_child_image_tints,
        )
            .chain(),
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

fn step_hover_bg_tints(
    time: Res<Time>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut buttons: Query<(&Hovered, &mut HoverBgTint, &mut BackgroundColor)>,
) {
    let rate = time.delta_secs() / BUTTON_COLOR_FADE_SECS;
    let lmb = mouse.pressed(MouseButton::Left);
    for (hovered, mut tint, mut bg) in &mut buttons {
        let h_target = if hovered.get() { 1.0 } else { 0.0 };
        let p_target = if hovered.get() && lmb { 1.0 } else { 0.0 };
        let next_b = move_toward(tint.blend, h_target, rate);
        let next_p = move_toward(tint.press_blend, p_target, rate * 2.0);
        if (next_b - tint.blend).abs() > 1e-4 || (next_p - tint.press_blend).abs() > 1e-4 {
            tint.blend = next_b;
            tint.press_blend = next_p;
            bg.0 = tint.color();
        }
    }
}

fn step_hover_child_image_tints(
    time: Res<Time>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut buttons: Query<(&Hovered, &mut HoverChildImageTint, &Children)>,
    mut images: Query<&mut ImageNode>,
) {
    let rate = time.delta_secs() / BUTTON_COLOR_FADE_SECS;
    let lmb = mouse.pressed(MouseButton::Left);
    for (hovered, mut tint, children) in &mut buttons {
        let h_target = if hovered.get() { 1.0 } else { 0.0 };
        let p_target = if hovered.get() && lmb { 1.0 } else { 0.0 };
        let next_b = move_toward(tint.blend, h_target, rate);
        let next_p = move_toward(tint.press_blend, p_target, rate * 2.0);
        if (next_b - tint.blend).abs() > 1e-4 || (next_p - tint.press_blend).abs() > 1e-4 {
            tint.blend = next_b;
            tint.press_blend = next_p;
            let hi = lerp_srgba(tint.normal, tint.highlighted, tint.blend);
            let final_col = lerp_srgba(hi, tint.pressed, tint.press_blend);
            for child in children.iter() {
                if let Ok(mut img) = images.get_mut(child) {
                    img.color = final_col;
                }
            }
        }
    }
}

#[inline]
fn move_toward(cur: f32, target: f32, max_delta: f32) -> f32 {
    if (target - cur).abs() <= max_delta {
        target
    } else {
        cur + (target - cur).signum() * max_delta
    }
}

#[inline]
fn lerp_srgba(a: Color, b: Color, t: f32) -> Color {
    let sa = a.to_srgba();
    let sb = b.to_srgba();
    let t = t.clamp(0.0, 1.0);
    Color::srgba(
        sa.red + (sb.red - sa.red) * t,
        sa.green + (sb.green - sa.green) * t,
        sa.blue + (sb.blue - sa.blue) * t,
        sa.alpha + (sb.alpha - sa.alpha) * t,
    )
}
