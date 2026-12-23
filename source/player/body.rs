//! The shape of a player's body.
//!
//! The own player and all others carry Unity's built-in cylinder as a convex MeshCollider
//! (`Resources/unity default resources`, 10206). The CapsuleCollider beside it is switched off.
//! The mesh has two rings of 20 corners, and PhysX makes a prism of them: 0.6 m from the middle
//! to a corner, 7 mm less to the middle of a flat side.

use avian3d::prelude::*;
use bevy::prelude::*;
use std::f32::consts::TAU;

/// Corners of each ring.
const SIDES: usize = 20;

/// The upright prism around its middle.
#[derive(Clone, Copy, Debug)]
pub struct Hull {
    /// One of the corners is in the direction of x, another one in that of z.
    rim: [Vec2; SIDES],
    half_height: f32,
}

impl Hull {
    /// Before the object is scaled, the mesh is 1 m wide and 2 m high.
    pub fn new(scale: Vec3) -> Self {
        let corner = |side: usize| Vec2::from_angle(side as f32 * TAU / SIDES as f32);
        Self {
            rim: std::array::from_fn(|side| corner(side) * Vec2::new(scale.x, scale.z) * 0.5),
            half_height: scale.y,
        }
    }

    pub fn collider(&self) -> Collider {
        let corners = [self.ring(-1.0), self.ring(1.0)].concat();
        Collider::convex_hull(&corners).expect("a prism is convex")
    }

    /// The corners of the lower (-1) or of the upper (1) ring.
    fn ring(&self, end: f32) -> Vec<Vec3> {
        let y = self.half_height * end;
        self.rim.iter().map(|c| Vec3::new(c.x, y, c.y)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.6 m to a corner, 0.5926 m to a flat side, and 1.9 m to both ends.
    #[test]
    fn the_body_is_a_prism() {
        let hull = Hull::new(Vec3::new(1.2, 1.9, 1.2)).collider();
        let shape = hull.shape_scaled();
        let shape = shape.as_convex_polyhedron().unwrap();
        assert_eq!(shape.points().len(), 2 * SIDES);
        for (degrees, distance) in [(0.0, 0.6), (9.0, 0.5926), (18.0, 0.6), (90.0, 0.6)] {
            let out = Vec2::from_angle(f32::to_radians(degrees));
            let from = Vec3::new(out.x, 0.0, out.y) * 2.0;
            let hit = hull.cast_ray(Vec3::ZERO, Quat::IDENTITY, from, -from / 2.0, 3.0, true);
            let (way, _) = hit.unwrap();
            assert!((2.0 - way - distance).abs() < 1.0e-4, "{degrees}: {way}");
        }
        let bounds = hull.aabb(Vec3::ZERO, Quat::IDENTITY, 0.0);
        assert!((bounds.max.y - 1.9).abs() < 1.0e-5 && (bounds.min.y + 1.9).abs() < 1.0e-5);
    }
}
