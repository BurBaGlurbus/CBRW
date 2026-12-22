//! Everything in a lobby that has a shape and is not part of the map: the other players and
//! what they hold, the items on the ground and in the own hand, and flying snowballs.

mod arms;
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

use super::Panel;
use bevy::prelude::*;
use fps_controller::online::Online;
use models::Workshop;

/// The shape of an item with this number, wherever it is.
#[derive(Component, Debug, Clone, Copy)]
pub struct ItemModel(pub i32);

/// Reads the figures as soon as somebody thinks about playing with others.
fn order(mut workshop: ResMut<Workshop>, panel: Res<State<Panel>>, online: Option<Res<Online>>) {
    if online.is_some() || *panel.get() != Panel::Closed {
        workshop.ask();
    }
}

pub fn install(app: &mut App) {
    models::install(app);
    outline::install(app);
    players::install(app);
    names::install(app);
    items::install(app);
    hand::install(app);
    app.add_systems(Update, order);
}
