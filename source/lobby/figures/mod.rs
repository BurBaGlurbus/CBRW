//! Everything in a lobby that has a shape and is not part of the map: the other players and
//! what they hold, the items on the ground and in the own hand, and flying snowballs.

mod arms;
mod crab;
mod eyes;
mod hand;
mod held;
mod human;
mod items;
mod models;
mod moves;
mod names;
mod outline;
mod players;
mod skeleton;

pub use crab::CrabHips;
pub use models::{Fx, Workshop};

use super::{Panel, is_online};
use crate::effect::particles::rehearse;
use bevy::prelude::*;
use fps_controller::{online::Online, settings::ManagedGraphicsCamera};

/// The shape of an item with this number, wherever it is.
#[derive(Component, Debug, Clone, Copy)]
pub struct ItemModel(pub i32);

/// Reads the figures as soon as somebody thinks about playing with others.
fn order(mut workshop: ResMut<Workshop>, panel: Res<State<Panel>>, online: Option<Res<Online>>) {
    if online.is_some() || *panel.get() != Panel::Closed {
        workshop.ask();
    }
}

/// A scene begins with a new camera, for which all materials get ready.
fn prepare(
    mut commands: Commands,
    workshop: Res<Workshop>,
    cameras: Query<(), Added<ManagedGraphicsCamera>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut is_due: Local<bool>,
) {
    *is_due |= !cameras.is_empty();
    if let Some(models) = workshop.models().filter(|_| *is_due) {
        rehearse(&mut commands, &mut meshes, models.surfaces());
        *is_due = false;
    }
}

pub fn install(app: &mut App) {
    models::install(app);
    outline::install(app);
    players::install(app);
    names::install(app);
    items::install(app);
    hand::install(app);
    crab::install(app);
    app.add_systems(Update, (order, prepare.run_if(is_online)));
}
