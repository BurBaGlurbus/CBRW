//! What lies ahead of a player's eyes: walls, and the parts of the other players' bodies.

use super::map::{MapWorld, Path};
use super::others::OtherPlayer;
use super::own::Absent;
use crate::controller::{FpsCamera, FpsController, FpsLook, FpsTuning};
use crate::net::convert::rotation;
use crate::net::packet::PlayerId;
use crate::net::round::Round;
use avian3d::prelude::Collider;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

/// Where weapons can hit a body: a box on one of its bones (`Hurtbox`, layer 13).
struct Part {
    /// From the position that is sent, in the axes of a model that looks along -z.
    center: Vec3,
    size: Vec3,
    /// `CombatUtility.HurtboxTagToDamageMultiplier` `0x11BE310`.
    factor: f32,
}

/// Metres per unit of the player's skeleton.
const BONE_SCALE: f32 = 0.34112;
/// Nobody reaches further than this from the position that is sent.
const REACH_OF_A_BODY: f32 = 2.6;

const fn part(center: [f32; 3], size: [f32; 3], factor: f32) -> Part {
    Part {
        center: Vec3::from_array(center),
        size: Vec3::new(
            size[0] * BONE_SCALE,
            size[1] * BONE_SCALE,
            size[2] * BONE_SCALE,
        ),
        factor,
    }
}

const TRUNK: [Part; 8] = [
    // Hips, upper chest, neck and head stand on each other.
    part([0.0, 0.229, 0.025], [2.6705, 2.4549, 1.7851], 1.0),
    part([0.0, 0.989, -0.007], [2.8142, 2.1904, 1.7739], 1.0),
    part([0.0, 1.359, 0.006], [1.0348, 0.3527, 1.0], 2.0),
    part([0.0, 1.775, -0.006], [1.6301, 2.4206, 1.9207], 2.0),
    // The arms hang down.
    part([-0.5, 1.02, 0.05], [1.016, 1.8038, 1.0894], 1.0),
    part([0.5, 1.02, 0.05], [1.016, 1.8038, 1.0894], 1.0),
    part([-0.56, 0.36, 0.0], [0.8155, 2.7843, 0.6864], 1.0),
    part([0.56, 0.36, 0.0], [0.8155, 2.7843, 0.6864], 1.0),
];

const LEGS: [Part; 4] = [
    part([-0.25, -0.479, -0.01], [1.1395, 3.0557, 1.2258], 0.75),
    part([0.25, -0.479, -0.01], [1.1395, 3.0557, 1.2258], 0.75),
    // The left shin has the wrong tag in the original.
    part([-0.306, -1.408, -0.034], [0.9641, 2.9646, 0.753], 1.0),
    part([0.306, -1.408, -0.034], [0.9641, 2.9646, 0.753], 0.75),
];

/// Knees in front of the body.
const FOLDED_LEGS: [Part; 4] = [
    part([-0.25, -0.15, -0.4], [1.1395, 1.2258, 3.0557], 0.75),
    part([0.25, -0.15, -0.4], [1.1395, 1.2258, 3.0557], 0.75),
    part([-0.306, -0.55, -0.6], [0.9641, 2.9646, 0.753], 1.0),
    part([0.306, -0.55, -0.6], [0.9641, 2.9646, 0.753], 0.75),
];

/// What something that flies has met first.
#[derive(Debug, Clone, Copy)]
pub(super) struct Strike {
    pub distance: f32,
    /// The point where they touch.
    pub place: Vec3,
    /// Points out of what was hit.
    pub normal: Vec3,
    pub target: Target,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Target {
    Wall(Entity),
    /// Somebody else, and how much the part of the body counts.
    Player(PlayerId, f32),
}

/// Everything that a weapon can hit.
#[derive(SystemParam)]
pub(super) struct Sight<'w, 's> {
    pub world: MapWorld<'w, 's>,
    bodies: Query<'w, 's, (Entity, &'static OtherPlayer, &'static Transform)>,
    own: Query<'w, 's, Entity, (With<FpsController>, Without<Absent>)>,
}

impl Sight<'_, '_> {
    /// The first wall or living player on the way, except the attacker. This player's own
    /// body is only hit as a whole, because the attacker decides what that means.
    pub fn first(&self, round: &Round, path: Path, attacker: PlayerId) -> Option<Strike> {
        let wall = self.world.obstacle(path).map(|wall| Strike {
            distance: wall.distance,
            place: touching(path, wall.distance, wall.normal),
            normal: wall.normal,
            target: Target::Wall(wall.entity),
        });
        let body = self.first_part(round, path, attacker);
        let me = round.me();
        let own_body = self.own.iter().next().filter(|_| attacker != me);
        let own = own_body.and_then(|own| {
            let hit = self.world.first(path, &|entity| entity == own)?;
            Some(Strike {
                distance: hit.distance,
                place: touching(path, hit.distance, hit.normal),
                normal: hit.normal,
                target: Target::Player(me, 1.0),
            })
        });
        [body, own, wall]
            .into_iter()
            .flatten()
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    /// The first part of a living player's body on the way, also behind walls. It is neither
    /// the attacker's nor this player's own.
    pub fn first_part(&self, round: &Round, path: Path, attacker: PlayerId) -> Option<Strike> {
        self.bodies
            .iter()
            .filter(|(_, other, _)| other.0 != attacker)
            .filter_map(|(_, other, body)| hit_body(round, other.0, body.translation, path))
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    /// The first body on the way, through walls and wherever it is touched
    /// (`PunchPlayers.Punch` `0xCEB020` only looks at the players' layer).
    pub fn first_body(&self, path: Path) -> Option<PlayerId> {
        let of = |entity| self.bodies.get(entity).ok().map(|(_, other, _)| other.0);
        let hit = self.world.first(path, &|entity| of(entity).is_some())?;
        of(hit.entity)
    }
}

fn touching(path: Path, distance: f32, normal: Vec3) -> Vec3 {
    path.from + path.direction * distance - normal * path.thickness
}

fn hit_body(round: &Round, id: PlayerId, position: Vec3, path: Path) -> Option<Strike> {
    let player = round.player(id).filter(|player| player.alive)?;
    let along = (position - path.from)
        .dot(*path.direction)
        .clamp(0.0, path.length);
    let gap = (path.from + path.direction * along).distance(position);
    if gap > REACH_OF_A_BODY + path.thickness {
        return None;
    }
    let turn = rotation(player.body.rotation);
    let legs = if player.crouching {
        &FOLDED_LEGS
    } else {
        &LEGS
    };
    TRUNK
        .iter()
        .chain(legs)
        .filter_map(|part| {
            // A ball meets a box where its middle meets the box with rounded edges.
            let Vec3 { x, y, z } = part.size;
            let shape = if path.thickness > 0.0 {
                Collider::round_cuboid(x, y, z, path.thickness)
            } else {
                Collider::cuboid(x, y, z)
            };
            let center = position + turn * part.center;
            let (distance, normal) =
                shape.cast_ray(center, turn, path.from, *path.direction, path.length, true)?;
            let target = Target::Player(id, part.factor);
            if distance > 0.0 {
                return Some(Strike {
                    distance,
                    place: touching(path, distance, normal),
                    normal,
                    target,
                });
            }
            path.is_body.then(|| Strike {
                distance: 0.0,
                place: path.from,
                normal: -*path.direction,
                target,
            })
        })
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
}

/// This player's eyes, as long as there is a body.
#[derive(SystemParam)]
pub(super) struct Eyes<'w, 's> {
    players: Query<
        'w,
        's,
        (
            &'static Transform,
            &'static FpsLook,
            &'static FpsController,
            &'static FpsTuning,
        ),
        Without<Absent>,
    >,
    cameras: Query<'w, 's, &'static FpsCamera>,
}

impl Eyes<'_, '_> {
    /// The camera without its shakes, which never spoil the aim.
    pub fn view(&self) -> Option<Transform> {
        let (body, look, controller, tuning) = self.players.iter().next()?;
        let camera = self.cameras.iter().next()?;
        Some(camera.eyes(body, look, controller, tuning))
    }

    /// The same as the recoil of earlier shots has turned it. Items are aimed with it.
    pub fn aim(&self) -> Option<Transform> {
        let recoil = self.cameras.iter().next()?.recoil;
        let view = self.view()?;
        Some(view.with_rotation(view.rotation * recoil))
    }
}
