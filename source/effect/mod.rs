//! Movement visual effects, smoke bursts, surface-aware audio cues, the particle systems of
//! online play, and what happens to the finished picture.

pub mod curve;
pub mod movement;
pub mod particles;
pub mod picture;

pub use fps_controller::files::game_data;
pub use movement::{Bank as MovementBank, Grass, preview};

use bevy::prelude::*;
use std::io;

pub fn install(app: &mut App) -> io::Result<()> {
    particles::install(app);
    picture::install(app);
    movement::install(app)
}
