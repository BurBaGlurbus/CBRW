//! Movement visual effects, smoke bursts, surface-aware audio cues, and the particle systems of
//! online play.

pub mod curve;
pub mod movement;
pub mod particles;

pub use movement::{Bank as MovementBank, Grass, game_data, preview};

use bevy::prelude::*;
use std::io;

pub fn install(app: &mut App) -> io::Result<()> {
    particles::install(app);
    movement::install(app)
}
