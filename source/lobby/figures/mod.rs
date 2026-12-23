//! Everything in a lobby that has a shape and is not part of the map: the other players and
//! what they hold, the items on the ground and in the own hand, and flying snowballs.

mod arms;
mod crab;
mod deaths;
mod eyes;
mod hand;
mod held;
mod human;
mod items;
mod jaw;
mod menu;
mod models;
mod moves;
mod names;
mod outline;
mod players;
mod skeleton;
mod wardrobe;
mod winner;

pub use crab::CrabHips;
pub use hand::{CarryItem, WICK};
pub use menu::MenuStage;
pub use models::{Fx, Models, Workshop};
pub use players::{Doll, PoseDolls};
pub use wardrobe::{Dyes, exhibit};
pub use winner::Dancer;

use super::{Panel, is_online};
use crate::{
    AppMode,
    effect::particles::{Rehearsal, rehearse},
    map::scene::Walls,
};
use bevy::prelude::*;
use fps_controller::{online::Online, settings::ManagedGraphicsCamera};

/// The shape of an item with this number, wherever it is.
#[derive(Component, Debug, Clone, Copy)]
pub struct ItemModel(pub i32);

/// Whatever hangs on this is behind the camera for a moment. The modules put everything there
/// that they draw in their own way, because the renderer would leave it out at first.
#[derive(Component)]
struct Backstage;

/// Metres behind the camera, too far to throw a shadow.
const BACKSTAGE: f32 = 1000.0;

/// Reads the figures as soon as somebody thinks about playing with others.
fn order(mut workshop: ResMut<Workshop>, panel: Res<State<Panel>>, online: Option<Res<Online>>) {
    let opens_a_lobby = matches!(panel.get(), Panel::Browser | Panel::Hosting);
    if online.is_some() || opens_a_lobby {
        workshop.ask();
    }
}

/// A scene begins with a new camera, for which all materials get ready: those of the figures
/// and effects, and those of the walls for what weapons break out of them. The main menu only
/// shows this player ([`menu`]), and the win screen only effects and the winner, who is there at
/// once.
fn prepare(
    mut commands: Commands,
    mode: Res<State<AppMode>>,
    workshop: Res<Workshop>,
    walls: Res<Walls>,
    cameras: Query<(Entity, Ref<ManagedGraphicsCamera>)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut is_due: Local<bool>,
) {
    let Some((camera, settings)) = cameras.iter().next() else {
        return;
    };
    *is_due |= settings.is_added() || walls.is_changed();
    if let Some(models) = workshop.models().filter(|_| *is_due) {
        let surfaces = models.surfaces().iter().chain(walls.surfaces());
        rehearse(&mut commands, &mut meshes, surfaces);
        if *mode.get() != AppMode::WinScreen {
            commands.spawn((
                Backstage,
                Rehearsal::default(),
                Transform::from_xyz(0.0, 0.0, BACKSTAGE),
                ChildOf(camera),
            ));
        }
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
    deaths::install(app);
    winner::install(app);
    menu::install(app);
    let is_in_menu = in_state(AppMode::Menu);
    let prepare = prepare.run_if(is_online).run_if(not(is_in_menu));
    app.add_systems(Update, (order, prepare));
}
