//! What lies ahead of a player's eyes: walls, and the parts of the other players' bodies.

use super::map::{MapWorld, Path};
use super::others::{OtherPlayer, OtherPlayerModel};
use super::own::Absent;
use crate::controller::{FpsCamera, FpsController, FpsLook, FpsTuning};
use crate::net::convert::rotation;
use crate::net::packet::PlayerId;
use crate::net::round::{Player, Round};
use avian3d::prelude::Collider;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use std::{array, f32::consts::FRAC_1_SQRT_2};

/// Where weapons can hit a body: a box on one of its bones (`Hurtbox`, layer 13).
pub struct HurtBox {
    pub bone: &'static str,
    /// Its middle, in the axes and units of the bone.
    pub center: Vec3,
    /// In metres, along the axes of the bone.
    pub size: Vec3,
    /// `CombatUtility.HurtboxTagToDamageMultiplier` `0x11BE310`.
    factor: f32,
    /// Its middle at the beginning of the motion "Idle", from the position that is sent and in
    /// the axes of a model that looks along -z. It counts as long as nobody draws a figure.
    pub standing: Vec3,
}

/// Metres per unit of the player's skeleton.
const BONE_SCALE: f32 = 0.34112;
/// Nobody reaches further than this from the position that is sent.
const REACH_OF_A_BODY: f32 = 2.6;

/// Middle and size of its collider as the original has them, and where that is in a body that
/// stands.
const fn hurt_box(
    bone: &'static str,
    [x, y, z]: [f32; 3],
    [width, height, depth]: [f32; 3],
    factor: f32,
    standing: [f32; 3],
) -> HurtBox {
    HurtBox {
        bone,
        center: Vec3::new(x, y, -z),
        size: Vec3::new(width * BONE_SCALE, height * BONE_SCALE, depth * BONE_SCALE),
        factor,
        standing: Vec3::from_array(standing),
    }
}

const UPPER_ARM: [[f32; 3]; 2] = [[0.0099, 0.4573, 0.0], [1.016, 1.8038, 1.0894]];
const LOWER_ARM: [[f32; 3]; 2] = [[0.0, 1.2519, -0.0179], [0.8155, 2.7843, 0.6864]];
const THIGH: [[f32; 3]; 2] = [[0.0, 1.6411, -0.0175], [1.1395, 3.0557, 1.2258]];
const SHIN: [[f32; 3]; 2] = [[0.0, 1.5048, -0.0179], [0.9641, 2.9646, 0.753]];

/// [SA2 #641 to #652]
#[rustfmt::skip]
pub const HURT_BOXES: [HurtBox; 12] = [
    // Hips, upper chest, neck and head stand on each other.
    hurt_box("Hips", [0.0, 0.3865, -0.0526], [2.6705, 2.4549, 1.7851], 1.0, [0.001, 0.274, 0.053]),
    hurt_box("Upper Chest", [0.0, -0.1998, 0.0267], [2.8142, 2.1904, 1.7739], 1.0, [-0.013, 1.034, 0.048]),
    hurt_box("Neck", [0.0, 0.173, 0.0], [1.0348, 0.3527, 1.0], 2.0, [-0.021, 1.404, 0.052]),
    hurt_box("Head", [0.0, 1.0157, 0.0629], [1.6301, 2.4206, 1.9207], 2.0, [-0.014, 1.815, -0.010]),
    // The arms hang down.
    hurt_box("Upper Arm.L", UPPER_ARM[0], UPPER_ARM[1], 1.0, [-0.513, 1.056, 0.090]),
    hurt_box("Upper Arm.R", UPPER_ARM[0], UPPER_ARM[1], 1.0, [0.475, 1.070, 0.121]),
    hurt_box("Lower Arm.L", LOWER_ARM[0], LOWER_ARM[1], 1.0, [-0.575, 0.379, -0.094]),
    hurt_box("Lower Arm.R", LOWER_ARM[0], LOWER_ARM[1], 1.0, [0.577, 0.411, -0.098]),
    hurt_box("Leg.L", THIGH[0], THIGH[1], 0.75, [-0.282, -0.424, -0.078]),
    hurt_box("Leg.R", THIGH[0], THIGH[1], 0.75, [0.305, -0.412, -0.092]),
    // The left shin has the wrong tag in the original.
    hurt_box("Foot.L", SHIN[0], SHIN[1], 1.0, [-0.348, -1.333, -0.062]),
    hurt_box("Foot.R", SHIN[0], SHIN[1], 0.75, [0.404, -1.323, -0.101]),
];

/// The legs come last. Those of a crouching body without a figure: the knees are in front of
/// it, so the thighs lie and the shins stand.
const FIRST_LEG: usize = 8;
const LYING: Quat = Quat::from_xyzw(FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2);
const FOLDED_LEGS: [(Vec3, Quat); 4] = [
    (Vec3::new(-0.25, -0.15, -0.4), LYING),
    (Vec3::new(0.25, -0.15, -0.4), LYING),
    (Vec3::new(-0.306, -0.55, -0.6), Quat::IDENTITY),
    (Vec3::new(0.306, -0.55, -0.6), Quat::IDENTITY),
];

/// The bones of a figure that carry the [`HURT_BOXES`]. Whoever draws the figure puts them
/// beside its [`OtherPlayerModel`]. Then weapons hit what is seen.
#[derive(Component, Debug, Clone, Copy)]
pub struct Bones([Entity; HURT_BOXES.len()]);

impl Bones {
    /// `None` if one of them is missing.
    pub fn find(bone: impl Fn(&str) -> Option<Entity>) -> Option<Self> {
        let mut bones = [Entity::PLACEHOLDER; HURT_BOXES.len()];
        for (place, hurt_box) in bones.iter_mut().zip(&HURT_BOXES) {
            *place = bone(hurt_box.bone)?;
        }
        Some(Self(bones))
    }
}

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
    figures: Query<'w, 's, (&'static OtherPlayerModel, &'static Bones)>,
    bones: Query<'w, 's, &'static GlobalTransform>,
    own: Query<'w, 's, Entity, (With<FpsController>, Without<Absent>)>,
}

impl Sight<'_, '_> {
    /// The first wall or living player on the way, except the attacker.
    ///
    /// Bullets, blades and this player's own snowballs meet the parts of the others' bodies.
    /// (`whatIsHittableBullet` is layers 6, 7 and 13, and this player's own body has nothing on
    /// them. So what others shoot and swing passes through it.) A snowball of somebody else lies
    /// on another layer, which meets whole bodies, also this player's own
    /// (`ThrownSnowball.SetProjectile` `0x172FF00`).
    pub fn first(&self, round: &Round, path: Path, attacker: PlayerId) -> Option<Strike> {
        let wall = self.world.obstacle(path).map(|wall| Strike {
            distance: wall.distance,
            place: touching(path, wall.distance, wall.normal),
            normal: wall.normal,
            target: Target::Wall(wall.entity),
        });
        let body = if path.is_body && attacker != round.me() {
            self.first_whole_body(round, path, attacker)
        } else {
            self.first_part(round, path, attacker)
        };
        [body, wall]
            .into_iter()
            .flatten()
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    fn first_whole_body(&self, round: &Round, path: Path, attacker: PlayerId) -> Option<Strike> {
        let player = |entity| match self.bodies.get(entity) {
            Ok((_, other, _)) => Some(other.0).filter(|&id| id != attacker),
            Err(_) => self.own.contains(entity).then(|| round.me()),
        };
        let hit = self.world.first(path, &|entity| player(entity).is_some())?;
        Some(Strike {
            distance: hit.distance,
            place: touching(path, hit.distance, hit.normal),
            normal: hit.normal,
            target: Target::Player(player(hit.entity)?, 1.0),
        })
    }

    /// The first part of a living player's body on the way, also behind walls. It is neither
    /// the attacker's nor this player's own.
    pub fn first_part(&self, round: &Round, path: Path, attacker: PlayerId) -> Option<Strike> {
        self.bodies
            .iter()
            .filter(|(_, other, _)| other.0 != attacker)
            .filter_map(|(_, other, body)| self.hit_body(round, other.0, body.translation, path))
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    fn hit_body(&self, round: &Round, id: PlayerId, position: Vec3, path: Path) -> Option<Strike> {
        let player = round.player(id).filter(|player| player.alive)?;
        let along = (position - path.from)
            .dot(*path.direction)
            .clamp(0.0, path.length);
        let gap = (path.from + path.direction * along).distance(position);
        if gap > REACH_OF_A_BODY + path.thickness {
            return None;
        }
        let boxes = self.boxes_of(id, player, position);
        let strikes = HURT_BOXES.iter().zip(boxes);
        strikes
            .filter_map(|(hurt_box, (center, turn))| {
                let target = Target::Player(id, hurt_box.factor);
                hit_box(hurt_box.size, center, turn, path, target)
            })
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    /// Where the middle of each of the [`HURT_BOXES`] of a body is, and how it is turned.
    fn boxes_of(
        &self,
        id: PlayerId,
        player: &Player,
        position: Vec3,
    ) -> [(Vec3, Quat); HURT_BOXES.len()] {
        let figure = self.figures.iter().find(|(model, _)| model.0 == id);
        let bones = figure.and_then(|(_, bones)| self.bones.get_many(bones.0).ok());
        // Before its first picture a new figure is nowhere.
        let is_there = |bone: &GlobalTransform| {
            bone.translation().distance_squared(position) < REACH_OF_A_BODY * REACH_OF_A_BODY
        };
        if let Some(bones) = bones.filter(|bones| is_there(bones[0])) {
            return array::from_fn(|at| {
                let center = bones[at].transform_point(HURT_BOXES[at].center);
                (center, bones[at].rotation())
            });
        }
        let turn = rotation(player.body.rotation);
        array::from_fn(|at| {
            let leg = at.checked_sub(FIRST_LEG).filter(|_| player.crouching);
            let standing = (HURT_BOXES[at].standing, Quat::IDENTITY);
            let (center, bent) = leg.map_or(standing, |leg| FOLDED_LEGS[leg]);
            (position + turn * center, turn * bent)
        })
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

fn hit_box(size: Vec3, center: Vec3, turn: Quat, path: Path, target: Target) -> Option<Strike> {
    // A ball meets a box where its middle meets the box with rounded edges.
    let Vec3 { x, y, z } = size;
    let shape = if path.thickness > 0.0 {
        Collider::round_cuboid(x, y, z, path.thickness)
    } else {
        Collider::cuboid(x, y, z)
    };
    let (distance, normal) =
        shape.cast_ray(center, turn, path.from, *path.direction, path.length, true)?;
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
