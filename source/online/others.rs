//! The bodies of the other players (`OnlinePlayerMovement`). They are moving walls for this
//! player: they push, and nothing pushes them.

use super::map::{BODY_HALF_HEIGHT, BODY_RADIUS, MapWorld};
use super::{Online, SceneThing};
use crate::controller::{PLAYERS, PlayerLayer};
use crate::net::convert::{rotation, vector};
use crate::net::packet::PlayerId;
use crate::net::round::Player;
use crate::player::body::Hull;
use avian3d::prelude::*;
use bevy::prelude::*;

/// Height of the crouched collider (`SetAnimation` `0xAE74D0`: 55 % around the same middle).
const CROUCHED_SHARE: f32 = 0.55;
/// The object "CheckGrounded" of the prefab "OnlinePlayer": below the middle of a standing
/// player, and the radius of the ball that looks for ground there.
const SOLES: f32 = 1.9988;
const SOLES_RADIUS: f32 = 0.44;
/// Whoever rises faster than this without ground is jumping.
const JUMP_SPEED: f32 = 0.1;

/// Somebody else in the lobby, dead or alive.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(Footing)]
pub struct OtherPlayer(pub PlayerId);

/// Nobody sends whether they stand. Every client finds it out for its own animations
/// (`FixedUpdate` `0xAE7090`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Footing {
    pub is_grounded: bool,
    pub is_jumping: bool,
}

/// Turns with the player, while the body keeps its axes. Everything that is drawn hangs here.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct OtherPlayerModel(pub PlayerId);

/// What others bump into.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BodyShape {
    Standing,
    Crouched,
    /// Dead, or gliding so fast that it must not push anybody.
    Nothing,
}

impl BodyShape {
    fn of(player: &Player) -> Self {
        if !player.alive || !player.body.solid() {
            Self::Nothing
        } else if player.crouching {
            Self::Crouched
        } else {
            Self::Standing
        }
    }

    fn collider(self) -> Collider {
        let share = if self == Self::Crouched {
            CROUCHED_SHARE
        } else {
            1.0
        };
        let width = 2.0 * BODY_RADIUS;
        Hull::new(Vec3::new(width, BODY_HALF_HEIGHT * share, width)).collider()
    }
}

/// Gives a body to everybody in the round except this player.
pub(super) fn sync_bodies(
    mut commands: Commands,
    online: Res<Online>,
    bodies: Query<(Entity, &OtherPlayer)>,
) {
    let round = online.round();
    for (entity, body) in &bodies {
        if round.and_then(|round| round.player(body.0)).is_none() {
            commands.entity(entity).despawn();
        }
    }
    let Some(round) = round else {
        return;
    };
    for (id, player) in round.players() {
        if id != round.me() && !bodies.iter().any(|(_, body)| body.0 == id) {
            spawn(&mut commands, id, player);
        }
    }
}

fn spawn(commands: &mut Commands, id: PlayerId, player: &Player) {
    let shape = BodyShape::of(player);
    let mut body = commands.spawn((
        Name::new("Other player"),
        OtherPlayer(id),
        SceneThing,
        PlayerLayer,
        PLAYERS,
        Transform::from_translation(vector(player.body.position)),
        Visibility::default(),
        RigidBody::Kinematic,
        shape,
        shape.collider(),
        // The original's "NoFriction" material, like everything in the maps.
        Friction::ZERO.with_combine_rule(CoefficientCombine::Min),
        Restitution::ZERO.with_combine_rule(CoefficientCombine::Min),
        TransformInterpolation,
        children![(
            OtherPlayerModel(id),
            Transform::from_rotation(rotation(player.body.rotation)),
            Visibility::default(),
        )],
    ));
    if shape == BodyShape::Nothing {
        body.insert(ColliderDisabled);
    }
}

/// One physics step. Avian carries each body from its last place to the new one, so that it
/// pushes this player as fast as it moves (`Rigidbody.MovePosition`).
pub(super) fn move_bodies(
    mut commands: Commands,
    time: Res<Time>,
    mut online: ResMut<Online>,
    mut bodies: Query<(
        Entity,
        &OtherPlayer,
        &mut Position,
        &mut LinearVelocity,
        &mut BodyShape,
    )>,
) {
    let seconds = time.delta_secs();
    online.act(|client, _| client.fixed_step(seconds));
    let Some(round) = online.round() else {
        return;
    };
    for (entity, body, mut position, mut velocity, mut shape) in &mut bodies {
        let Some(player) = round.player(body.0) else {
            continue;
        };
        velocity.0 = vector(player.body.velocity);
        position.0 = vector(player.body.position) - velocity.0 * seconds;
        let wanted = BodyShape::of(player);
        if *shape == wanted {
            continue;
        }
        *shape = wanted;
        let mut entity = commands.entity(entity);
        if wanted == BodyShape::Nothing {
            entity.insert(ColliderDisabled);
        } else {
            entity
                .insert(wanted.collider())
                .remove::<ColliderDisabled>();
        }
    }
}

pub(super) fn find_footing(
    world: MapWorld,
    mut bodies: Query<(Entity, &Position, &LinearVelocity, &BodyShape, &mut Footing)>,
) {
    for (entity, position, velocity, shape, mut footing) in &mut bodies {
        let share = if *shape == BodyShape::Crouched {
            CROUCHED_SHARE
        } else {
            1.0
        };
        let soles = position.0 - Vec3::Y * SOLES * share;
        let is_grounded = world.carries(entity, soles, SOLES_RADIUS);
        footing.set_if_neq(Footing {
            is_grounded,
            is_jumping: !is_grounded && velocity.y > JUMP_SPEED,
        });
    }
}

/// One drawn frame: the model looks where the player looks, and the dead are gone.
pub(super) fn turn_models(
    online: Res<Online>,
    mut models: Query<(&OtherPlayerModel, &mut Transform, &mut Visibility)>,
) {
    let Some(round) = online.round() else {
        return;
    };
    for (model, mut transform, mut visibility) in &mut models {
        let Some(player) = round.player(model.0) else {
            continue;
        };
        transform.rotation = rotation(player.body.rotation);
        visibility.set_if_neq(if player.alive {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}
