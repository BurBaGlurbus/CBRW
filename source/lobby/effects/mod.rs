//! What is heard of a round (music, the sounds of the round itself, of the fights and of the
//! things in the map) and the particle effects that belong to it.

mod crab;
mod fights;
mod maps;
mod music;
mod numbers;
mod rounds;
mod shots;
mod sounds;
mod sparks;
mod steps;

pub use music::{Conductor, WIN_MUSIC};
#[cfg(test)]
pub use sounds::Sources;
pub use sounds::{CHEERS, DROP, Hall, LIGHTS, Speaker};
pub use sparks::Sparks;

use crate::AppMode;
use bevy::prelude::*;

pub fn install(app: &mut App) {
    music::install(app);
    rounds::install(app);
    fights::install(app);
    maps::install(app);
    crab::install(app);
    sparks::install(app);
    shots::install(app);
    numbers::install(app);
    steps::install(app);
    app.init_resource::<sounds::Sources>();
    for scene in [AppMode::Dorm, AppMode::Map, AppMode::WinScreen] {
        app.add_systems(OnExit(scene), sounds::fall_silent);
    }
}
