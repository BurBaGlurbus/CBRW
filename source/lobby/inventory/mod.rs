//! What belongs to this player: what of it is worn, and the page to choose from it.

mod belongings;
mod choice;
mod details;
mod inspect;
mod page;
pub mod samples;
mod shelf;
mod text;

use bevy::prelude::*;

pub use choice::ChoiceSystems;
pub use page::spawn_in_pause;
pub use shelf::Shelf;

pub fn install(app: &mut App) {
    choice::install(app);
    page::install(app);
    details::install(app);
    inspect::install(app);
}
