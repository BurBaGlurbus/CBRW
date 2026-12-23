//! The names of the pages at the top of a window (`TopNavigate`).

use super::{TAB, WINDOW, button_colors, centered, rgb};
use crate::ui::{
    caption::{Caption, Side},
    hover::{HoverBgTint, Shades, TABS},
};
use bevy::prelude::*;

/// How strongly the white of a tab that is not lit covers the window (`TopNavigate.OnEnable`
/// `0x14D8DE0`).
const UNLIT: f32 = 0.2;
const HEIGHT: f32 = 80.0;
/// Its text has so much less room at every side.
const EDGE: f32 = 10.0;
const SMALLEST_LETTERS: f32 = 18.0;

/// A button for one of the pages.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tab {
    /// Its page is open.
    pub is_lit: bool,
}

/// A colour over an opaque one. The original mixes them as they are written.
pub fn over(ground: Color, color: Color, alpha: f32) -> Color {
    ground.to_srgba().mix(&color.to_srgba(), alpha).into()
}

fn shades(is_lit: bool) -> Shades {
    if is_lit {
        Shades::new(TAB, TABS)
    } else {
        Shades(TABS.map(|shade| over(WINDOW, rgb(shade), UNLIT)))
    }
}

/// `letters` is the size of its letters if they have room.
pub fn tab(
    action: impl Component,
    text: &str,
    width: f32,
    letters: f32,
    is_lit: bool,
) -> impl Bundle {
    let room = [width, HEIGHT].map(|side| side - 2.0 * EDGE);
    let text = Caption::new(text, letters, Color::WHITE).side(Side::Middle);
    (
        action,
        Tab { is_lit },
        centered(width, HEIGHT),
        button_colors(shades(is_lit)),
        children![text.within(room[0], room[1], SMALLEST_LETTERS)],
    )
}

pub(super) fn show_tabs(mut tabs: Query<(&Tab, &mut HoverBgTint), Changed<Tab>>) {
    for (tab, mut tint) in &mut tabs {
        tint.set(shades(tab.is_lit));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_mixed_as_they_are_written() {
        // White at 0.2 over the window, as a painting program would do it.
        let hex = |shades: Shades| shades.0.map(|color| color.to_srgba().to_hex());
        let [normal, _, pressed, selected] = hex(shades(false));
        assert_eq!([normal, pressed], ["#5E5E6F", "#646475"]);
        // The one that was clicked last keeps the brightest until the next click.
        assert_eq!(selected, "#646475");
        let [lit, _, _, selected] = hex(shades(true));
        assert_eq!([lit, selected], ["#333EB5", "#3946CC"]);
    }
}
