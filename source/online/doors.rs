//! The swinging doors of the two saloons. In the original only Unity's physics moves them: they
//! have no script that would send anything, so every player's computer lets its own doors swing,
//! and the bodies of all players push them open.

use super::level::Shape;
use super::loose::FASTEST_SPIN;
use crate::controller::{ITEMS, OBJECTS, PLAYERS};
use avian3d::dynamics::solver::solver_body::{SolverBodies, SolverBodyIndex};
use avian3d::prelude::*;
use bevy::prelude::*;
use serde::Deserialize;

/// Unity's layer "Object", but without the map: a door hangs in the wall of its saloon, and a
/// joint keeps the two bodies that it connects from colliding. Nothing else is in its way.
pub(super) const DOORS: CollisionLayers = CollisionLayers::from_bits(
    OBJECTS.memberships.0,
    PLAYERS.memberships.0 | ITEMS.memberships.0 | OBJECTS.memberships.0,
);

/// What a hinge leaves free.
const SWINGING: LockedAxes = LockedAxes::ALL_LOCKED.unlock_rotation_y();

/// The numbers of a door's `Rigidbody` and `HingeJoint`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Door {
    /// A point of the upright hinge, seen from the part.
    hinge: Vec3,
    /// In kg.
    mass: f32,
    /// `Rigidbody.angularDrag`.
    drag: f32,
    /// Pulls the door shut, in N·m for each radian.
    spring: f32,
    /// Slows it down, in N·m for each radian per second.
    damper: f32,
    /// How far it opens to each side, in degrees.
    limit: f32,
    /// The share of its speed that a door keeps when it jumps back from there...
    bounce: f32,
    /// ...unless it is slower than this, in radians per second.
    slowest_bounce: f32,
}

/// A door in the world.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct Hanging {
    door: Door,
    /// How it is turned when it is closed.
    closed: Quat,
    /// The moment of inertia around the hinge, in kg·m².
    inertia: f32,
    /// The share of it that the door has around its own middle. Unity's drag of rotation only
    /// slows down that one.
    own_share: f32,
    /// Whether it was as far open as it can be in the last physics step.
    is_wide_open: bool,
}

impl Door {
    /// Everything that lets a door with these colliders swing.
    pub(super) fn hang(self, closed: Quat, shapes: &[Shape]) -> impl Bundle {
        let mut body: MassProperties3d = shapes.iter().map(Shape::mass_properties).sum();
        body.set_mass(self.mass, true);
        let around = |offset| body.shifted_angular_inertia_tensor(offset).m11;
        let inertia = around(self.hinge - body.center_of_mass);
        (
            RigidBody::Dynamic,
            (Mass(self.mass), NoAutoMass),
            (CenterOfMass(self.hinge), NoAutoCenterOfMass),
            (
                AngularInertia::new(Vec3::splat(inertia)),
                NoAutoAngularInertia,
            ),
            SWINGING,
            GravityScale(0.0),
            MaxAngularSpeed(FASTEST_SPIN),
            SleepingDisabled,
            TransformInterpolation,
            Hanging {
                door: self,
                closed,
                inertia,
                own_share: around(Vec3::ZERO) / inertia,
                is_wide_open: false,
            },
        )
    }
}

impl Hanging {
    /// How far the door is open, in radians.
    fn angle(&self, rotation: Quat) -> f32 {
        let turn = rotation * self.closed.inverse();
        let turn = if turn.w < 0.0 { -turn } else { turn };
        2.0 * turn.y.atan2(turn.w)
    }

    /// How strongly the spring pulls the door back, in N·m. PhysX makes a drive out of it
    /// (`HingeJoint::ReleaseAndCreateJoint`), whose pull grows with the sine of half the angle.
    fn pull(&self, angle: f32) -> f32 {
        self.door.spring * 2.0 * (angle / 2.0).sin()
    }

    /// The speed of rotation after one physics step without anybody at the door. PhysX solves
    /// the pull together with the speed that comes out, which takes a little of the swing away.
    fn swing(&self, angle: f32, speed: f32, step: f32) -> f32 {
        let door = &self.door;
        let speed = speed * (1.0 - door.drag * self.own_share * step);
        let resistance = step * (door.damper + step * door.spring);
        (speed - step * self.pull(angle) / self.inertia) / (1.0 + resistance / self.inertia)
    }

    /// Whether everybody around this door pushes it against its limit, stronger than the spring
    /// pulls it back. Then it stands like a wall: PhysX solves the limit after each touch, and
    /// again and again, so whoever leans against the light door does not get through.
    fn is_held(&self, angle: f32, push: f32, step: f32) -> bool {
        self.is_wide_open && push * angle.signum() > step * self.pull(angle).abs()
    }

    /// Where a door that is farther open than it can be stands, and its speed after that.
    fn stop(&self, angle: f32, speed: f32) -> Option<(f32, f32)> {
        let limit = self.door.limit.to_radians();
        if angle.abs() <= limit {
            return None;
        }
        let is_opening = angle * speed > 0.0;
        let speed = match is_opening {
            true if speed.abs() > self.door.slowest_bounce => -speed * self.door.bounce,
            true => 0.0,
            false => speed,
        };
        Some((limit.copysign(angle), speed))
    }
}

/// The push that a body got around the upright axis through its centre of mass in the last
/// physics step, in N·m·s.
fn push_on(body: Entity, colliders: &RigidBodyColliders, collisions: &Collisions) -> f32 {
    let mut push = 0.0;
    for pair in colliders
        .iter()
        .flat_map(|own| collisions.collisions_with(own))
    {
        let is_first = pair.body1 == Some(body);
        for manifold in &pair.manifolds {
            for point in &manifold.points {
                // The normal points from the first body to the second one.
                let (arm, way) = match is_first {
                    true => (point.anchor1, -manifold.normal),
                    false => (point.anchor2, manifold.normal),
                };
                push += arm.cross(way).y * point.normal_impulse;
            }
        }
    }
    push
}

/// One physics step of all doors.
pub(super) fn swing(
    time: Res<Time>,
    collisions: Collisions,
    mut doors: Query<(
        Entity,
        &mut Hanging,
        &RigidBodyColliders,
        &Rotation,
        &mut AngularVelocity,
        &mut LockedAxes,
    )>,
) {
    let step = time.delta_secs();
    for (body, mut door, colliders, rotation, mut spin, mut locked) in &mut doors {
        let angle = door.angle(rotation.0);
        door.is_wide_open = door.is_held(angle, push_on(body, colliders, &collisions), step);
        (spin.0.y, *locked) = match door.is_wide_open {
            true => (0.0, LockedAxes::ALL_LOCKED),
            false => (door.swing(angle, spin.y, step), SWINGING),
        };
    }
}

/// Lets doors jump back from their limits. In every substep, because a player pushes them in
/// every substep.
pub(super) fn stop_wide_open(
    mut bodies: ResMut<SolverBodies>,
    mut doors: Query<(&mut Hanging, &SolverBodyIndex, &Rotation)>,
) {
    for (mut door, index, start) in &mut doors {
        let Some(body) = bodies.get_mut(*index) else {
            continue;
        };
        let angle = door.angle(body.delta_rotation * start.0);
        if let Some((angle, speed)) = door.stop(angle, body.angular_velocity.y) {
            let rotation = Quat::from_rotation_y(angle) * door.closed;
            body.delta_rotation = rotation * start.0.inverse();
            body.angular_velocity.y = speed;
            door.is_wide_open = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::FIXED_HZ;
    use std::f32::consts::FRAC_PI_2;

    const STEP: f32 = 1.0 / FIXED_HZ as f32;

    /// The door of the Sunny Saloon.
    fn door() -> Hanging {
        // 2.9 m x 0.15 m around its middle, which is 1.45 m from the hinge.
        let own = 2.0 / 12.0 * (2.9_f32.powi(2) + 0.15_f32.powi(2));
        let inertia = own + 2.0 * 1.45_f32.powi(2);
        Hanging {
            door: Door {
                hinge: Vec3::new(1.45, -0.5, 0.0),
                mass: 2.0,
                drag: 0.05,
                spring: 30.0,
                damper: 1.0,
                limit: 90.0,
                bounce: 1.0,
                slowest_bounce: 0.2,
            },
            closed: Quat::IDENTITY,
            inertia,
            own_share: own / inertia,
            is_wide_open: false,
        }
    }

    /// The places where a door that somebody has let go turns round.
    fn turning_points(door: &Hanging, mut angle: f32, seconds: f32) -> Vec<(f32, f32)> {
        let mut speed = 0.0;
        let mut found = Vec::new();
        for step in 0..(seconds / STEP) as usize {
            let before = speed;
            speed = door.swing(angle, speed, STEP);
            angle += speed * STEP;
            if before * speed < 0.0 {
                found.push((step as f32 * STEP, angle));
            }
        }
        found
    }

    /// Without friction it would swing with 2π·√(5.61 / 30) = 2.72 s and lose a part of
    /// 1 / (2·5.61) + 0.05·0.25 / 2 each second; the way in which PhysX counts takes
    /// 30 / 5.61 · 0.02 / 2 more.
    #[test]
    fn a_door_swings_and_comes_to_rest() {
        let points = turning_points(&door(), 0.2, 30.0);
        let (first, second) = (points[0], points[1]);
        assert!((second.0 - first.0 - 1.36).abs() < 0.03, "{points:?}");
        assert!(first.1 < 0.0 && second.1 > 0.0);
        let faded = -(second.1 / 0.2).ln() / second.0;
        assert!((0.14..=0.16).contains(&faded), "{faded} per second");
        let (_, last) = points[points.len() - 1];
        assert!(last.abs() < 0.01, "{last} after half a minute");
    }

    #[test]
    fn the_spring_is_weaker_far_away() {
        let door = door();
        let wide = -door.swing(FRAC_PI_2, 0.0, STEP);
        let narrow = -door.swing(0.01, 0.0, STEP);
        let ratio = wide / narrow * 0.01 / FRAC_PI_2;
        assert!((ratio - 0.9003).abs() < 1e-3, "{ratio}");
    }

    #[test]
    fn a_door_jumps_back_from_its_limit() {
        let door = door();
        assert_eq!(door.stop(1.5, 5.0), None);
        assert_eq!(door.stop(1.6, 5.0), Some((FRAC_PI_2, -5.0)));
        assert_eq!(door.stop(-1.6, -5.0), Some((-FRAC_PI_2, 5.0)));
        assert_eq!(door.stop(1.6, 0.1), Some((FRAC_PI_2, 0.0)));
        // It is on its way back already.
        assert_eq!(door.stop(1.6, -3.0), Some((FRAC_PI_2, -3.0)));
    }

    #[test]
    fn only_whoever_pushes_a_wide_open_door_farther_is_held() {
        let mut door = door();
        // The spring gives 30 · 2·sin(45°) · 0.02 = 0.85 N·m·s in a step.
        assert!(!door.is_held(FRAC_PI_2, 5.0, STEP), "it can still open");
        door.is_wide_open = true;
        assert!(door.is_held(FRAC_PI_2, 0.9, STEP));
        assert!(
            !door.is_held(FRAC_PI_2, 0.8, STEP),
            "the spring is stronger"
        );
        assert!(!door.is_held(FRAC_PI_2, -5.0, STEP), "somebody closes it");
        assert!(door.is_held(-FRAC_PI_2, -0.9, STEP), "to the other side");
    }

    #[test]
    fn the_angle_counts_from_the_closed_door() {
        let mut door = door();
        door.closed = Quat::from_rotation_y(3.1);
        let open = Quat::from_rotation_y(3.1 + 1.2);
        assert!((door.angle(open) - 1.2).abs() < 1e-5);
        assert!((door.angle(-open) - 1.2).abs() < 1e-5);
        assert!(door.angle(door.closed).abs() < 1e-5);
    }
}
