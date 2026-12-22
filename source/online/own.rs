//! This player's own body: the controller moves it, and the lobby says when it exists.

use super::view::View;
use super::{Online, OnlineNews};
use crate::controller::{
    FpsCamera, FpsController, FpsInput, FpsLook, FpsTuning, Landed, Stance, push_player,
    reset_player,
};
use crate::net::client::News;
use crate::net::convert::vector;
use crate::net::round::Effect;
use crate::net::tables::ModeKind;
use avian3d::prelude::*;
use bevy::ecs::query::QueryData;
use bevy::prelude::*;

/// The body is a child of the object that appears at the host's position, a little above it
/// (`StartPlayer.Start` `0xBE58C0`).
const SPAWN_LIFT: f32 = 0.17;

/// This player has no body in the world: the map is still loading, or the player is dead or
/// only watches. Keeps the view direction for a player who comes back.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct Absent {
    yaw: f32,
    pitch: f32,
}

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct OwnPlayer {
    entity: Entity,
    position: &'static mut Position,
    transform: &'static mut Transform,
    velocity: &'static mut LinearVelocity,
    controller: &'static mut FpsController,
    look: &'static mut FpsLook,
    input: &'static mut FpsInput,
    tuning: &'static FpsTuning,
    absent: Option<&'static Absent>,
}

/// Every map comes with a player for playing alone. In a lobby it waits until the host has
/// found a place for it.
pub(super) fn park_new_player(
    added: On<Add<FpsController>>,
    online: Option<Res<Online>>,
    mut commands: Commands,
    mut players: Query<&mut FpsController>,
) {
    if online.is_none() {
        return;
    }
    if let Ok(mut controller) = players.get_mut(added.entity) {
        rest(&mut controller);
    }
    leave_world(&mut commands, added.entity, Absent::default());
}

/// The controller stops, also its gravity, so the body stays where it is. (Avian 0.8 loses
/// track of a body that is spawned together with `RigidBodyDisabled`.)
fn rest(controller: &mut FpsController) {
    controller.dead = true;
    controller.use_gravity = false;
}

fn leave_world(commands: &mut Commands, player: Entity, absent: Absent) {
    commands.entity(player).insert((absent, ColliderDisabled));
}

impl OwnPlayerItem<'_, '_> {
    /// Stands at this place from now on, with nothing left of its old movement.
    fn appear(&mut self, commands: &mut Commands, place: Vec3) {
        *self.controller = FpsController::new(self.tuning);
        reset_player(&mut self.velocity, &mut self.controller);
        self.position.0 = place;
        self.transform.translation = place;
        commands
            .entity(self.entity)
            .insert(self.tuning.collider(Stance::Standing))
            .remove::<(Absent, ColliderDisabled)>();
    }

    fn die(&mut self, commands: &mut Commands) {
        self.velocity.0 = Vec3::ZERO;
        rest(&mut self.controller);
        let absent = Absent {
            yaw: self.look.yaw,
            pitch: self.look.pitch,
        };
        leave_world(commands, self.entity, absent);
    }
}

/// Does to this player what the lobby says.
pub(super) fn follow(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    online: Res<Online>,
    mut view: ResMut<View>,
    cameras: Query<&Transform, (With<FpsCamera>, Without<FpsController>)>,
    mut players: Query<OwnPlayer>,
) {
    let me = online.me();
    let mut own = players.iter_mut().next();
    for OnlineNews(item) in news.read() {
        let (News::Round(effect), Some(own)) = (item, &mut own) else {
            continue;
        };
        match *effect {
            Effect::Spawned { position } => {
                *own.look = FpsLook::default();
                own.appear(&mut commands, vector(position) + Vec3::Y * SPAWN_LIFT);
                view.spawned();
            }
            Effect::Respawned { player, position } if player == me => {
                if let Some(absent) = own.absent {
                    (own.look.yaw, own.look.pitch) = (absent.yaw, absent.pitch);
                }
                own.appear(&mut commands, vector(position));
                *view = View::Eyes;
            }
            Effect::Died { player, .. } if player == me => {
                own.die(&mut commands);
                if let Some(camera) = cameras.iter().next() {
                    *view = View::death(own.transform.translation, camera);
                }
            }
            Effect::Pushed { velocity } => {
                push_player(&mut own.velocity, &mut own.controller, vector(velocity));
            }
            Effect::Watching => view.start_watching(),
            _ => {}
        }
    }
    if let Some(own) = &mut own {
        own.input.frozen = !online.client().can_act();
    }
}

/// A hard landing hurts, and only the player's own game notices it
/// (`PlayerMovement.OnCollisionEnter` `0x17BEBF0`).
pub(super) fn report_falls(mut falls: MessageReader<Landed>, mut online: ResMut<Online>) {
    for fall in falls.read() {
        let cushioned = online
            .round()
            .is_none_or(|round| round.mode.kind == ModeKind::DeathFromAbove);
        if let Some(damage) = fall.damage.filter(|_| !cushioned) {
            online.act(|client, link| client.hurt_by_world(link, damage));
        }
    }
}
