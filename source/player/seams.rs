//! Smooths the seams between floors of the same height that lie side by side.
//!
//! This is not as in the original, on purpose. There the foot stumbles over the edges of boxes
//! whose tops are level: with its engine, sprinting over tiles of 2 m loses almost half of the
//! speed and lifts the player by up to 23 cm. That feels like invisible stones.

use super::contacts::SolidItem;
use super::controller::{FpsController, FpsTuning};
use super::triangles::Contact;
use avian3d::parry::{
    math::Pose,
    query::{Ray, RayCullingMode},
};
use bevy::prelude::*;

/// A floor is level with the foot if it is at most this much higher or lower (metres). What is
/// higher is a step, and nobody walks up steps in the original.
const HIGHER: f32 = 0.002;
const LOWER: f32 = 0.025;
/// Looks for the floor this far behind the edge, from this far above the foot.
const BEHIND: f32 = 0.025;
const ABOVE: f32 = 0.01;
/// The ray has begun inside of something higher if it ends so soon.
const AT_ONCE: f32 = 0.005;
/// Slower players do not stumble.
const SLOW: f32 = 0.2;
/// Nor does anybody who falls or rises faster than this without ground.
const IN_THE_AIR: f32 = 2.5;
/// Normals that are more upright than this belong to a floor already.
const UPRIGHT: f32 = 0.999_999;
/// A floor is at most as steep as 45 degrees.
const WALKABLE: f32 = 0.707;

/// A moving player's foot.
pub struct Foot {
    /// Height of its lowest place.
    height: f32,
    way: Vec2,
}

impl Foot {
    /// Nothing if the player cannot stumble.
    pub fn new(
        middle: Vec3,
        velocity: Vec3,
        controller: &FpsController,
        tuning: &FpsTuning,
    ) -> Option<Self> {
        let way = velocity.xz();
        let is_flying = !controller.grounded && velocity.y.abs() > IN_THE_AIR;
        let (ball, radius) = tuning.foot_ball(controller.stance);
        (way.length() >= SLOW && !is_flying).then_some(Self {
            height: middle.y + ball - radius,
            way,
        })
    }

    /// Makes the contact with an edge in the player's way one with the floor behind it, if that
    /// floor is level.
    pub fn smooth(&self, contact: &mut Contact, solid: &SolidItem) {
        let normal = contact.normal;
        let is_floor_or_ceiling = normal.y >= UPRIGHT || normal.y < -0.1;
        // Walls and steps go on above the foot.
        let is_higher = contact.top > self.height + HIGHER;
        if is_floor_or_ceiling || is_higher || normal.xz().dot(self.way) >= 0.0 {
            return;
        }
        let Some((over_the_foot, up)) = self.floor_behind(contact, solid) else {
            return;
        };
        let is_level = (-LOWER..=HIGHER).contains(&over_the_foot);
        let is_flatter = up.y > WALKABLE && up.y > normal.y + 1.0e-6;
        if is_level && is_flatter {
            contact.normal = up.normalize_or(Vec3::Y);
            contact.gap = contact.gap.max(-over_the_foot);
        }
    }

    /// How far the floor behind the edge is above the foot, and its normal.
    fn floor_behind(&self, contact: &Contact, solid: &SolidItem) -> Option<(f32, Vec3)> {
        let behind = contact.point.xz() - contact.normal.xz().normalize_or_zero() * BEHIND;
        let from = Vec3::new(behind.x, self.height + ABOVE, behind.y);
        let ray = Ray::new(from, Vec3::NEG_Y);
        let place = Pose::from_parts(solid.position.0, solid.rotation.0);
        let shape = solid.collider.shape_scaled();
        let far = ABOVE + LOWER;
        let hit = match shape.as_trimesh() {
            // The bottom of a hollow wall is no floor.
            Some(mesh) => {
                mesh.cast_ray_with_culling(&place, &ray, far, RayCullingMode::IgnoreBackfaces)
            }
            None => shape.cast_ray_and_get_normal(&place, &ray, far, true),
        }?;
        (hit.time_of_impact > AT_ONCE).then_some((ABOVE - hit.time_of_impact, hit.normal))
    }
}
