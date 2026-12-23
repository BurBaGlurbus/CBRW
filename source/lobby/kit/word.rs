//! The words of the main menu and of the pause menu, which grow under the pointer (`UiBtn`
//! `0x177D6D0`).

use super::{centered, placed};
use crate::ui::{
    caption::Caption,
    hover::{HoverChildImageTint, HoverScale, HoverSfx},
};
use bevy::{picking::hover::Hovered, prelude::*};

const SIZE: [f32; 2] = [400.0, 60.0];
const LETTERS: f32 = 56.0;

/// `corner` is that of its box, which counts as the word for the pointer. The text stands in the
/// middle of it, and both grow around that point. In the original's menus the boxes lie so that
/// all texts begin one below the other.
pub fn word(action: impl Component, text: &str, [left, top]: [f32; 2]) -> impl Bundle {
    let [width, height] = SIZE;
    let place = Node {
        justify_content: centered(width, height).justify_content,
        ..placed(left, top, width, height)
    };
    (
        action,
        place,
        Hovered::default(),
        HoverSfx::default(),
        HoverScale::default(),
        HoverChildImageTint::menu_text(),
        UiTransform::default(),
        children![Caption::new(text, LETTERS, Color::WHITE).shadowed()],
    )
}
