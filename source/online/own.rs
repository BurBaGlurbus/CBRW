//! This player's own body: the controller moves it, and the lobby says when it exists.

use super::view::View;
use super::{Online, OnlineNews};
use crate::controller::{
    FpsCamera, FpsController, FpsInput, FpsLook, FpsTuning, Landed, Stance, push_player,
    reset_player,
};
use crate::net::client::News;
use crate::net::convert::vector;
use crate::net::movement::WORLD_EDGE;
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

/// Not a second `ColliderDisabled` for somebody who is away already, see `set_solid`.
fn leave_world(commands: &mut Commands, player: Entity, absent: Absent) {
    commands
        .entity(player)
        .insert(absent)
        .insert_if_new(ColliderDisabled);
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

/// Where the host wants this player to be, in Bevy's axes.
fn place_of(position: Vec3) -> Vec3 {
    vector(position).clamp_length_max(WORLD_EDGE)
}

/// Everybody begins with a level look towards the middle of the map (`PlayerInput.Awake`
/// `0x105DD40`).
fn first_look(place: Vec3) -> FpsLook {
    FpsLook {
        yaw: place.x.atan2(place.z).to_degrees(),
        pitch: 0.0,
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
                let place = place_of(position);
                *own.look = first_look(place);
                own.appear(&mut commands, place + Vec3::Y * SPAWN_LIFT);
                view.spawned();
            }
            Effect::Respawned { player, position } if player == me => {
                if let Some(absent) = own.absent {
                    (own.look.yaw, own.look.pitch) = (absent.yaw, absent.pitch);
                }
                own.appear(&mut commands, place_of(position));
                *view = View::Eyes;
            }
            Effect::Died { player, killer, .. } if player == me => {
                own.die(&mut commands);
                if let Some(camera) = cameras.iter().next() {
                    let remains = online.round().and_then(|round| round.remains(killer));
                    *view = View::death(own.transform.translation, remains, camera);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_player_looks_towards_the_middle_of_the_map() {
        for place in [
            Vec3::new(-25.0, -17.8, 14.57),
            Vec3::new(3.0, 5.0, -40.0),
            Vec3::new(0.0, 5.0, 12.0),
        ] {
            let look = first_look(place);
            let ahead = Quat::from_rotation_y(look.yaw.to_radians()) * Vec3::NEG_Z;
            let middle = -place.with_y(0.0).normalize();
            assert!(ahead.distance(middle) < 1e-5, "{place}: {ahead}");
        }
        // The recorded start in the dorm.
        let dorm = first_look(Vec3::new(-25.0, -17.8, 14.57));
        assert!((dorm.yaw + 59.6).abs() < 0.3, "{}", dorm.yaw);
        assert_eq!(first_look(Vec3::Y).yaw, 0.0);
    }
}
