//! What a player touches, and what that does to him, by the rules of the original's engine.
//!
//! Crab Game runs on PhysX 4.1 (Unity 2020.3.21f1). For a body that cannot turn and has no
//! friction its rules are short enough to be written down here. Avian finds out what is near and
//! moves the body. This file decides which contacts count and what speed they leave. Avian's own
//! solver is made for piles of bodies and differs just where players notice it: it forgets the
//! ground at once when somebody jumps, so that the stronger gravity of the air begins a tick too
//! early and every jump is 18 cm too low, and it slows a falling player one tick before the
//! ground.

use super::body::Hull;
use super::controller::{DT, FpsController, FpsTuning};
use super::seams::Foot;
use super::triangles::{Contact, Near, ball_contacts, hull_contacts};
use avian3d::collision::collider::{EnlargedAabb, contact_query::contact_manifolds};
use avian3d::prelude::*;
use bevy::ecs::{query::QueryData, system::SystemParam};
use bevy::prelude::*;

/// `m_DefaultContactOffset` of the game's PhysicsManager, once for each of the two shapes.
const CONTACT_OFFSET: f32 = 2.0 * 0.0001;
/// `m_DefaultSolverIterations` and `m_DefaultSolverVelocityIterations`.
const ITERATIONS: usize = 6;
const LAST_ITERATIONS: usize = 1;
/// The part of a gap or of an overlap that PhysX closes within one tick.
const CLOSED_PER_TICK: f32 = 0.8;
/// `m_DefaultMaxDepenetrationVelocity`.
const MAX_WAY_OUT: f32 = 10.0;
/// Avian's solver finds nothing to do at contacts that are this far apart.
const FAR_APART: f32 = 1.0e6;

/// The two colliders of a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The prism.
    Body,
    /// The ball at the foot.
    Foot,
}

/// A contact, as `OnCollisionEnter` and `OnCollisionStay` are told about it.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    /// The own collider and that of the other thing. Unity calls both functions once for each
    /// such pair: whoever slides down a wall and reaches the ground lands there, also if wall
    /// and ground are the same mesh.
    pub pair: (Part, Entity),
    /// Points to the player.
    pub normal: Vec3,
    pub point: Vec3,
}

/// The contacts of a player's last tick. Those of the same pair follow each other.
#[derive(Component, Clone, Debug, Default)]
pub struct Touches {
    pub all: Vec<Touch>,
    /// How far away a contact can be.
    reach: f32,
}

impl Touches {
    /// Contacts reach as far as the body gets in one tick, in every direction, with the speed
    /// that it has before the forces of the tick (`Sc::BodySim::updateContactDistance`,
    /// `UnityPlayer.dll` 0x1293280, for "continuous speculative" bodies).
    pub fn expect(&mut self, velocity: Vec3) {
        self.reach = velocity.length() * DT + CONTACT_OFFSET;
    }
}

pub struct ContactsPlugin;

impl Plugin for ContactsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PhysicsSchedule,
            (
                widen_boxes
                    .after(PhysicsStepSystems::First)
                    .before(PhysicsStepSystems::BroadPhase),
                solve_contacts
                    .after(PhysicsStepSystems::NarrowPhase)
                    .before(PhysicsStepSystems::Solver),
            ),
        );
    }
}

/// Avian's boxes follow the way of a body. A player's box reaches to every side.
fn widen_boxes(
    mut players: Query<(
        &Touches,
        &mut Position,
        &mut EnlargedAabb,
        &mut ColliderAabbMargin,
    )>,
) {
    for (touches, mut position, mut enlarged, mut margin) in &mut players {
        margin.0 = touches.reach.max(ColliderAabbMargin::MAX);
        // An empty box of something that has moved is made anew by the broad phase.
        *enlarged = EnlargedAabb::new(ColliderAabb::INVALID);
        position.set_changed();
    }
}

#[derive(QueryData)]
pub struct Solid {
    pub collider: &'static Collider,
    pub position: &'static Position,
    pub rotation: &'static Rotation,
}

/// The body that a solid belongs to.
#[derive(QueryData)]
struct Carrier {
    kind: &'static RigidBody,
    position: &'static Position,
    rotation: &'static Rotation,
    middle: &'static ComputedCenterOfMass,
    velocity: &'static LinearVelocity,
    spin: &'static AngularVelocity,
}

impl CarrierItem<'_, '_> {
    fn velocity_at(&self, place: Vec3) -> Vec3 {
        let middle = self.position.0 + self.rotation.0 * self.middle.0;
        self.velocity.0 + self.spin.0.cross(place - middle)
    }
}

/// Everything that a player can run into.
#[derive(SystemParam)]
struct Surroundings<'w, 's> {
    solids: Query<'w, 's, Solid, Without<FpsController>>,
    carriers: Query<'w, 's, Carrier, Without<FpsController>>,
}

/// A player's shape in this tick.
struct Body<'a> {
    collider: &'a Collider,
    middle: Vec3,
    hull: Hull,
    /// The ball at the foot, relative to the middle.
    ball: Vec3,
    radius: f32,
    reach: f32,
    /// Of a box around all that is in reach.
    half_size: Vec3,
}

impl<'a> Body<'a> {
    fn new(
        collider: &'a Collider,
        middle: Vec3,
        controller: &FpsController,
        tuning: &FpsTuning,
        reach: f32,
    ) -> Self {
        let scale = tuning.scale(controller.stance);
        let (ball, radius) = tuning.foot_ball(controller.stance);
        let hull = scale * Vec3::new(0.5, 1.0, 0.5);
        Self {
            collider,
            middle,
            hull: Hull::new(scale),
            ball: Vec3::Y * ball,
            radius,
            reach,
            half_size: hull.max(Vec3::new(radius, radius - ball, radius)) + reach,
        }
    }

    fn contacts(&self, solid: &SolidItem) -> Vec<(Part, Contact)> {
        if let Some(mesh) = solid.collider.shape_scaled().as_trimesh() {
            let place = solid.position.0 - self.middle;
            let near = Near::all(mesh, place, solid.rotation.0, self.half_size);
            let body = hull_contacts(&self.hull, &near, self.reach).into_iter();
            let foot = ball_contacts(self.ball, self.radius, &near, self.reach).into_iter();
            let in_the_world = |contact: Contact| Contact {
                point: self.middle + contact.point,
                top: self.middle.y + contact.top,
                ..contact
            };
            return (body.map(|contact| (Part::Body, in_the_world(contact))))
                .chain(foot.map(|contact| (Part::Foot, in_the_world(contact))))
                .collect();
        }
        let shape = self.collider.shape_scaled();
        let parts = shape.as_compound().map_or(&[][..], |both| both.shapes());
        [Part::Body, Part::Foot]
            .into_iter()
            .zip(parts)
            .flat_map(|(part, (place, shape))| {
                let place = place.translation + self.middle;
                let contacts = self.found_by_parry(&shape.clone().into(), place, solid);
                contacts.into_iter().map(move |contact| (part, contact))
            })
            .collect()
    }

    /// Boxes and balls that stand straight give the same contacts in PhysX and in parry.
    fn found_by_parry(&self, part: &Collider, place: Vec3, solid: &SolidItem) -> Vec<Contact> {
        let mut found = Vec::new();
        contact_manifolds(
            solid.collider,
            solid.position.0,
            *solid.rotation,
            part,
            place,
            Quat::IDENTITY,
            self.reach,
            &mut found,
        );
        found
            .iter()
            .filter_map(|manifold| {
                let places = manifold.points.iter().map(|point| {
                    // Avian names the middle between both surfaces.
                    let place = point.point + manifold.normal * (0.5 * point.penetration);
                    (-point.penetration, place)
                });
                let near: Vec<_> = places.filter(|(gap, _)| *gap <= self.reach).collect();
                Contact::new(manifold.normal, &near)
            })
            .collect()
    }
}

/// A contact in the solver: along `normal` the player has to be at least this fast.
struct Limit {
    normal: Vec3,
    speed: f32,
    /// The same for the last iterations, which push nobody out of anything.
    last_speed: f32,
    impulse: f32,
}

impl Limit {
    fn new(contact: &Contact, others: Vec3) -> Self {
        let way = -CLOSED_PER_TICK * contact.gap / DT;
        let others = others.dot(contact.normal);
        Self {
            normal: contact.normal,
            speed: others + way.min(MAX_WAY_OUT),
            last_speed: others + way.min(0.0),
            impulse: 0.0,
        }
    }

    fn hold(&mut self, velocity: &mut Vec3, speed: f32) {
        let impulse = (self.impulse + speed - velocity.dot(self.normal)).max(0.0);
        *velocity += self.normal * (impulse - self.impulse);
        self.impulse = impulse;
    }
}

/// PhysX goes through all contacts a few times, one after the other. The body then moves with
/// the speed that brings it out of what it is in (returned), and keeps the one without that.
fn solve(limits: &mut [Limit], velocity: &mut Vec3) -> Vec3 {
    for _ in 0..ITERATIONS {
        for limit in &mut *limits {
            limit.hold(velocity, limit.speed);
        }
    }
    let way = *velocity;
    for _ in 0..LAST_ITERATIONS {
        for limit in &mut *limits {
            limit.hold(velocity, limit.last_speed);
        }
    }
    way
}

/// The other side of a pair: its collider and the body that carries it.
fn other_side(pair: &ContactPair, player: Entity) -> Option<(Entity, Option<Entity>)> {
    if !pair.generates_constraints() {
        None
    } else if pair.collider1 == player {
        Some((pair.collider2, pair.body2))
    } else if pair.collider2 == player {
        Some((pair.collider1, pair.body1))
    } else {
        None
    }
}

fn solve_contacts(
    mut graph: ResMut<ContactGraph>,
    around: Surroundings,
    mut players: Query<(
        Entity,
        &Collider,
        &FpsController,
        &FpsTuning,
        &mut Position,
        &mut LinearVelocity,
        &mut Touches,
    )>,
) {
    for (player, collider, controller, tuning, mut position, mut velocity, mut touches) in
        &mut players
    {
        let body = Body::new(collider, position.0, controller, tuning, touches.reach);
        let foot = Foot::new(position.0, velocity.0, controller, tuning);
        touches.all.clear();
        let mut limits = Vec::new();
        for pair in graph.iter_active_mut() {
            let Some((other, carrier)) = other_side(pair, player) else {
                continue;
            };
            let Ok(solid) = around.solids.get(other) else {
                continue;
            };
            let carrier = carrier.and_then(|body| around.carriers.get(body).ok());
            // Two bodies that move each other stay Avian's business.
            let is_avians = carrier.as_ref().is_some_and(|body| body.kind.is_dynamic());
            for (part, mut contact) in body.contacts(&solid) {
                if let Some(foot) = &foot {
                    foot.smooth(&mut contact, &solid);
                }
                touches.all.push(Touch {
                    pair: (part, other),
                    normal: contact.normal,
                    point: contact.point,
                });
                if !is_avians {
                    let others = carrier.as_ref().map(|body| body.velocity_at(contact.point));
                    limits.push(Limit::new(&contact, others.unwrap_or_default()));
                }
            }
            if !is_avians {
                let points = pair.manifolds.iter_mut().flat_map(|m| &mut m.points);
                points.for_each(|point| point.penetration = -FAR_APART);
            }
        }
        let way = solve(&mut limits, &mut velocity.0);
        position.0 += (way - velocity.0) * DT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(gap: f32, speed: f32) -> Limit {
        let contact = Contact {
            normal: Vec3::Y,
            gap,
            point: Vec3::ZERO,
            top: 0.0,
        };
        Limit::new(&contact, Vec3::Y * speed)
    }

    /// The expected numbers of these tests were measured in the engine of the original.
    #[test]
    fn a_tick_closes_four_fifths_of_a_gap() {
        let mut velocity = Vec3::new(3.0, -20.0, 0.0);
        let way = solve(&mut [floor(0.1, 0.0)], &mut velocity);
        assert!(way.distance(Vec3::new(3.0, -4.0, 0.0)) < 1.0e-5, "{way}");
        assert_eq!(velocity, way);
    }

    #[test]
    fn whoever_is_inside_of_something_is_moved_out_but_not_thrown() {
        let mut velocity = Vec3::ZERO;
        let way = solve(&mut [floor(-0.1, 0.0)], &mut velocity);
        assert!((way.y - 4.0).abs() < 1.0e-5, "{way}");
        assert_eq!(velocity, Vec3::ZERO);
        let way = solve(&mut [floor(-3.0, 0.0)], &mut velocity);
        assert!((way.y - MAX_WAY_OUT).abs() < 1.0e-5, "{way}");
        assert_eq!(velocity, Vec3::ZERO);
    }

    #[test]
    fn a_lift_takes_players_with_it_and_a_jump_leaves_the_ground() {
        let mut velocity = Vec3::ZERO;
        solve(&mut [floor(0.0, 2.0)], &mut velocity);
        assert!((velocity.y - 2.0).abs() < 1.0e-5);
        let mut velocity = Vec3::Y * 17.0;
        solve(&mut [floor(0.0, 0.0)], &mut velocity);
        assert_eq!(velocity.y, 17.0);
    }

    /// Contacts reach to every side, also above somebody who falls.
    #[test]
    fn contacts_reach_as_far_as_a_tick_goes() {
        let mut touches = Touches::default();
        touches.expect(Vec3::new(0.0, -10.0, 0.0));
        assert!((touches.reach - 0.2002).abs() < 1.0e-6);
    }
}
