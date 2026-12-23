//! What belongs to this player: what of it is worn, and the page to choose from it.

mod choice;

use bevy::prelude::*;

pub use choice::ChoiceSystems;

pub fn install(app: &mut App) {
    choice::install(app);
}
