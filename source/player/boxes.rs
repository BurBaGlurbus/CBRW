//! The prism of the player's body against a box, by the rules of the original's engine.
//!
//! PhysX looks for the direction between the two nearest places, as Avian (parry) does. It then
//! takes that side of the box and that side of the body which look most into this direction, and
//! pushes along the normal of the better one. Only if the two sides do not cover each other, the
//! push goes askew from place to place.
//!
//! The rules were read from the machine code of PhysX 4.1 (`generateFullContactManifold`
//! 0x13A2B30 and `generatedContacts` 0x13A5F20 of the game's `UnityPlayer.dll`).

use super::body::{HAIR, Hull, Side};
use super::patches::Contact;
use super::triangles::{covers, crossings};
use avian3d::parry::{
    math::Pose, query::details::contact_support_map_support_map, shape::Cuboid, shape::SupportMap,
};
use bevy::prelude::*;

/// Another direction than the normal of a side has to be better by this (metres).
const PREFERRED: f32 = 1.0e-5;
/// So far away parry finds that direction again (metres).
const A_STEP_BACK: f32 = 0.02;

/// A box, relative to the middle of the body.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub half_size: Vec3,
    pub place: Vec3,
    pub turn: Quat,
}

impl SupportMap for Hull {
    fn local_support_point(&self, direction: Vec3) -> Vec3 {
        self.farthest_corner(direction)
    }
}

impl Block {
    /// How far it reaches along the axes.
    pub fn extent(&self) -> Vec3 {
        Mat3::from_quat(self.turn).abs() * self.half_size
    }

    /// How far the body is away from the box in a direction.
    fn gap_along(&self, direction: Vec3, hull: &Hull) -> f32 {
        let extent = (self.turn.inverse() * direction).abs().dot(self.half_size);
        -self.place.dot(direction) - extent - hull.extent(direction)
    }

    /// The normals of all sides that could push the body.
    fn sides(&self, hull: &Hull) -> impl Iterator<Item = Vec3> {
        let own = Vec3::AXES.map(|axis| self.turn * axis);
        let theirs = own.into_iter().flat_map(|axis| [axis, -axis]);
        theirs.chain(hull.sides().map(|out| -out))
    }

    /// The direction between the two nearest places. It is the one in which body and box are
    /// farthest apart.
    ///
    /// Whoever walks along a box touches it with an edge, and the nearest places of both are the
    /// same one. parry then finds any direction between them, or nothing at all, and he would be
    /// thrown off. So its answer has to be as good as that of the best side. If it is not, it is
    /// asked again from a step farther away.
    fn nearest(&self, hull: &Hull, reach: f32) -> Option<Contact> {
        let gap = |normal: Vec3| self.gap_along(normal, hull);
        let square = self
            .sides(hull)
            .max_by(|a, b| gap(*a).total_cmp(&gap(*b)))?;
        let widest = gap(square);
        if widest > reach {
            return None;
        }
        let is_right = |found: &Contact| gap(found.normal) > widest - PREFERRED;
        let found = self.found_by_parry(hull, reach).filter(is_right);
        let found = found.or_else(|| self.found_from_farther(hull, square, reach))?;
        if gap(found.normal) > widest + PREFERRED {
            return Some(found);
        }
        let corner = hull.farthest_corner(-square);
        Contact::new(square, &[(widest, corner - square * widest)])
    }

    fn found_from_farther(&self, hull: &Hull, away: Vec3, reach: f32) -> Option<Contact> {
        let step = away * A_STEP_BACK;
        let farther = Self {
            place: self.place - step,
            ..*self
        };
        let found = farther.found_by_parry(hull, reach + A_STEP_BACK)?;
        let gap = found.gap - step.dot(found.normal);
        Contact::new(found.normal, &[(gap, found.point + step)]).filter(|c| c.gap <= reach)
    }

    fn found_by_parry(&self, hull: &Hull, reach: f32) -> Option<Contact> {
        let pose = Pose::from_parts(self.place, self.turn);
        let block = Cuboid::new(self.half_size);
        let found = contact_support_map_support_map(&pose, hull, &block, reach)?;
        let point = self.place + self.turn * found.point2;
        Contact::new(-found.normal1, &[(found.dist, point)])
    }

    /// The side that looks most into a direction.
    fn side_towards(&self, direction: Vec3) -> Side {
        let direction = self.turn.inverse() * direction;
        let axis = direction.abs().max_position();
        let out = Vec3::AXES[axis] * direction[axis].signum();
        let (a, b) = (Vec3::AXES[(axis + 1) % 3], Vec3::AXES[(axis + 2) % 3]);
        let corners = [-a - b, a - b, a + b, b - a];
        let corner = |corner| self.place + self.turn * ((out + corner) * self.half_size);
        Side {
            corners: corners.map(corner).to_vec(),
            out: self.turn * out,
        }
    }
}

/// Where a side of one shape covers one of another, seen along the normal of the first: each
/// place on the second one with its gap.
fn covered(first: &Side, second: &Side, reach: f32) -> Vec<(f32, Vec3)> {
    let along = first.out;
    let gap = |place: Vec3| (place - first.corners[0]).dot(along);
    let is_covered = |place: &Vec3| covers(&first.corners, *place, along);
    let corners = second.corners.iter().copied().filter(is_covered);
    let crossings = crossings(&second.corners, &first.corners, along);
    let on_the_second = corners.chain(crossings).map(|place| (gap(place), place));
    let below = first.corners.iter().filter_map(|corner| {
        let far = (second.corners[0] - corner).dot(second.out) / along.dot(second.out);
        let is_covered = covers(&second.corners, *corner, along);
        (is_covered && far.is_finite()).then(|| (far, corner + along * far))
    });
    let places = on_the_second.chain(below);
    places.filter(|(gap, _)| *gap <= reach).collect()
}

/// The contact of the prism with a box.
pub fn box_contact(hull: &Hull, block: &Block, reach: f32) -> Option<Contact> {
    let nearest = block.nearest(hull, reach)?;
    let theirs = block.side_towards(nearest.normal);
    // Of two sides that are equally good PhysX takes the one that looks to +x and +z or to -x
    // and -z in Unity's axes (measured).
    let towards = -nearest.normal;
    let leans = Vec3::new(-towards.z, 0.0, -towards.x) * HAIR;
    let own = hull.side_towards(towards + leans);
    let flat = if theirs.out.dot(nearest.normal) >= -own.out.dot(nearest.normal) {
        let places = covered(&theirs, &own, reach).into_iter();
        let on_the_box = places.map(|(gap, place)| (gap, place - theirs.out * gap));
        Contact::new(theirs.out, &on_the_box.collect::<Vec<_>>())
    } else {
        Contact::new(-own.out, &covered(&own, &theirs, reach))
    };
    flat.or(Some(nearest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing() -> Hull {
        Hull::new(Vec3::new(1.2, 1.9, 1.2))
    }

    /// The wall across the map Dodgy Snow. The prism lies on it with an edge.
    #[test]
    fn a_wall_that_is_just_touched_pushes_straight() {
        for i in 0..500 {
            let body = Vec3::new(-20.0 + 0.0713 * i as f32, -22.0 + 0.0317 * i as f32, 1.1);
            let wall = Block {
                half_size: Vec3::new(43.0, 33.6545, 0.5),
                place: -body,
                turn: Quat::IDENTITY,
            };
            let contact = box_contact(&standing(), &wall, 0.3).unwrap();
            let is_straight = contact.normal.distance(Vec3::Z) < 1.0e-3;
            assert!(
                is_straight && contact.gap.abs() < 1.0e-3,
                "{body}: {contact:?}"
            );
        }
    }

    /// Edges and corners of tilted boxes, measured in PhysX 4.1.
    #[test]
    fn edges_push_along_the_better_side() {
        let tilted = |degrees: f32| Quat::from_rotation_x(degrees.to_radians());
        let askew = Quat::from_euler(EulerRot::YXZ, 0.7, 0.4, 0.3);
        let cases = [
            (
                tilted(20.0),
                [2.1118, -3.9147, 2.2870],
                0.1710,
                [0.8910, 0.0, 0.4540],
                0.1159,
            ),
            (
                tilted(20.0),
                [2.1124, -4.3238, 1.7870],
                0.0198,
                [0.9877, 0.0, 0.1564],
                0.0136,
            ),
            (
                tilted(46.0),
                [1.7239, -2.8025, -2.5333],
                0.0924,
                [0.0, -0.6947, -0.7193],
                0.0528,
            ),
            (
                askew,
                [2.7205, -1.3528, -0.9023],
                0.2047,
                [0.7071, 0.0, -0.7071],
                0.0397,
            ),
            (
                askew,
                [-2.5675, -3.6087, -1.0560],
                0.2129,
                [0.0, -1.0, 0.0],
                0.0240,
            ),
        ];
        for (turn, body, reach, normal, gap) in cases {
            let block = Block {
                half_size: Vec3::new(1.5, 2.0, 2.5),
                place: -Vec3::from(body),
                turn,
            };
            let contact = box_contact(&standing(), &block, reach).unwrap();
            let is_the_same = contact.normal.distance(normal.into()) < 1.0e-3;
            assert!(
                is_the_same && (contact.gap - gap).abs() < 3.0e-4,
                "{contact:?}"
            );
        }
    }

    /// Somebody who has walked over a gap of 1.3 m and hangs 4 mm too low at its other side. His
    /// foot is stopped, as in the original, and not lifted.
    #[test]
    fn the_other_side_of_a_gap_is_a_wall() {
        for (height, far) in [(6.8961, 0.6865), (6.9, 0.69), (6.9, 0.699_99)] {
            let other_side = Block {
                half_size: Vec3::new(20.0, 2.5, 29.35),
                place: Vec3::new(0.0, 2.5 - height, -30.65 + far),
                turn: Quat::IDENTITY,
            };
            let contact = box_contact(&standing(), &other_side, 0.0544).unwrap();
            assert!(contact.normal.distance(Vec3::Z) < 1.0e-6, "{contact:?}");
            assert!((contact.gap - (0.7 - far)).abs() < 1.0e-5, "{contact:?}");
        }
    }

    /// Whoever falls past a roof is not above it and not beside it for a moment. Nothing but the
    /// two nearest places can push then.
    #[test]
    fn past_a_rim_the_push_is_askew() {
        let roof = Block {
            half_size: Vec3::splat(1.0),
            place: -Vec3::new(1.63, 2.94, 0.0),
            turn: Quat::IDENTITY,
        };
        let contact = box_contact(&standing(), &roof, 0.1).unwrap();
        assert!((contact.gap - 0.05).abs() < 1.0e-4, "{contact:?}");
        assert!(contact.normal.distance(Vec3::new(0.6, 0.8, 0.0)) < 1.0e-3);
        assert!(box_contact(&standing(), &roof, 0.04).is_none());
    }
}
