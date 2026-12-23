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
use super::boxes::{Block, box_contact};
use super::controller::{DT, FpsController, FpsTuning};
use super::patches::{Contact, in_the_solver};
use super::seams::Foot;
use super::triangles::{Near, ball_contacts, hull_contacts};
use avian3d::collision::collider::{EnlargedAabb, contact_query::contact_manifolds};
use avian3d::parry::{
    bounding_volume::{Aabb, BoundingVolume},
    math::Pose,
    shape::TriMesh,
};
use avian3d::prelude::*;
use bevy::ecs::{query::QueryData, system::SystemParam};
use bevy::prelude::*;
use std::cell::LazyCell;
use std::collections::{BTreeMap, HashMap};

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
/// The margin that PhysX gives to a shape of the size of the prism (metres). A box that is thinner
/// than 0.67 m has a smaller one: this part of half of its smallest size.
const MARGIN: f32 = 0.05;
const MARGIN_OF_A_BOX: f32 = 0.15;
/// The contacts with a mesh stay the same until the prism has moved by more than this along an
/// axis of the mesh, in parts of the margin.
const BODY_STAYS: f32 = 0.2;
/// The same for the ball at the foot, in parts of its radius.
const FOOT_STAYS: f32 = 0.02;
/// The same for a box, where it depends on the number of places that PhysX keeps: 0 to 4.
const AT_A_BOX_STAYS: [f32; 5] = [0.5, 0.125, 0.25, 0.375, 0.375];
/// They are also found anew if the other thing has turned: the cosine of half the angle.
const TURNED: f32 = 0.9998;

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
    /// What was found at the meshes and boxes around.
    kept: HashMap<(Part, Entity), Kept>,
}

impl Touches {
    /// Contacts reach as far as the body gets in one tick, in every direction, with the speed
    /// that it has before the forces of the tick (`Sc::BodySim::updateContactDistance`,
    /// `UnityPlayer.dll` 0x1293280, for "continuous speculative" bodies).
    pub fn expect(&mut self, velocity: Vec3) {
        self.reach = velocity.length() * DT + CONTACT_OFFSET;
    }
}

/// The contacts with a mesh or a box as they were found the last time.
///
/// PhysX looks for them again only after the body has moved a little (`PCMContactConvexMesh`
/// 0x13B4DB0, `pcmContactSphereMesh` 0x13AE470). Until then the old ones go with it, also those
/// that are out of reach by now: whoever runs into a corner and stops there goes on touching all
/// of its sides. All is forgotten when the box around this part of the body no longer reaches
/// the one around the other thing.
#[derive(Clone, Debug)]
struct Kept {
    /// Where the other thing was, relative to the middle of the body.
    place: Vec3,
    turn: Quat,
    /// So far it may move along each axis.
    stays: f32,
    contacts: Vec<Contact>,
}

impl Kept {
    /// A mesh is looked at in its own axes.
    fn is_good_at_a_mesh(&self, place: Vec3, turn: Quat) -> bool {
        let moved = turn.inverse() * place - self.turn.inverse() * self.place;
        moved.abs().max_element() <= self.stays && turn.dot(self.turn) >= TURNED
    }

    /// A box is looked at in those of the body.
    fn is_good_at_a_box(&self, block: &Block) -> bool {
        let moved = (block.place - self.place).abs().max_element();
        let turned = self.turn.angle_between(block.turn);
        moved.max(turned * block.half_size.length()) <= self.stays
    }

    /// The contacts with the other thing at another place.
    fn at(&self, place: Vec3, turn: Quat) -> Vec<Contact> {
        let turned = turn * self.turn.inverse();
        let moved = |contact: &Contact| {
            let normal = turned * contact.normal;
            let point = place + turned * (contact.point - self.place);
            let way = point - contact.point;
            let closer = way.dot(normal);
            Contact {
                normal,
                gap: contact.gap - closer,
                first: contact.first - closer,
                point,
                top: contact.top + way.y,
                places: contact.places,
            }
        };
        self.contacts.iter().map(moved).collect()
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

/// Everything that a player can run into. Avian's list of pairs can also hold what is switched
/// off: whoever does that twice puts the collider back into the tree of Avian 0.8.
#[derive(SystemParam)]
struct Surroundings<'w, 's> {
    solids: Query<'w, 's, Solid, (Without<FpsController>, Without<ColliderDisabled>)>,
    carriers: Query<'w, 's, Carrier, Without<FpsController>>,
}

impl Surroundings<'_, '_> {
    fn moves(&self, body: Entity) -> bool {
        let body = self.carriers.get(body);
        body.is_ok_and(|body| !body.kind.is_static())
    }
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

    /// `kept` is what was found at this solid in the last tick, if it is a mesh.
    fn contacts(&self, solid: &SolidItem, kept: &mut [Option<Kept>; 2]) -> Vec<(Part, Contact)> {
        let shape = solid.collider.shape_scaled();
        let place = solid.position.0 - self.middle;
        let turn = solid.rotation.0;
        let (body, foot) = if let Some(mesh) = shape.as_trimesh() {
            self.found_at_mesh(mesh, place, turn, kept)
        } else if let Some(cuboid) = shape.as_cuboid() {
            let half_size = cuboid.half_extents;
            let block = Block {
                half_size,
                place,
                turn,
            };
            let foot = self.found_by_parry(Part::Foot, solid);
            (self.found_at_box(&block, &mut kept[0]), foot)
        } else {
            let found = |part| self.found_by_parry(part, solid);
            (found(Part::Body), found(Part::Foot))
        };
        let in_the_world = |contact: Contact| Contact {
            point: self.middle + contact.point,
            top: self.middle.y + contact.top,
            ..contact
        };
        let body = body.into_iter().map(|c| (Part::Body, in_the_world(c)));
        let foot = foot.into_iter().map(|c| (Part::Foot, in_the_world(c)));
        body.chain(foot).collect()
    }

    fn found_at_mesh(
        &self,
        mesh: &TriMesh,
        place: Vec3,
        turn: Quat,
        [body, foot]: &mut [Option<Kept>; 2],
    ) -> (Vec<Contact>, Vec<Contact>) {
        let near = LazyCell::new(|| Near::all(mesh, place, turn, self.half_size));
        let around = mesh.aabb(&Pose::from_parts(place, turn));
        let around = around.loosened(self.reach);
        let found = |kept: &mut Option<Kept>, own: Aabb, stays, find: &dyn Fn() -> Vec<Contact>| {
            if !around.intersects(&own) {
                *kept = None;
                return Vec::new();
            }
            kept.take_if(|kept| !kept.is_good_at_a_mesh(place, turn));
            let kept = kept.get_or_insert_with(|| Kept {
                place,
                turn,
                stays,
                contacts: find(),
            });
            kept.at(place, turn)
        };
        let ball = Aabb::from_half_extents(self.ball, Vec3::splat(self.radius));
        let at_the_hull = || hull_contacts(&self.hull, &near, place, self.reach);
        let at_the_ball = || ball_contacts(self.ball, self.radius, &near, self.reach);
        (
            found(body, self.box_around(), BODY_STAYS * MARGIN, &at_the_hull),
            found(foot, ball, FOOT_STAYS * self.radius, &at_the_ball),
        )
    }

    fn box_around(&self) -> Aabb {
        let half_size = Vec3::AXES.map(|axis| self.hull.extent(axis));
        Aabb::from_half_extents(Vec3::ZERO, half_size.into())
    }

    /// The contact of the prism with a box is kept, too, but only counts while it is in reach
    /// (`pcmContactBoxConvex`). Whoever hangs at the far edge of a gap stays there.
    ///
    /// Of somebody who moves by more than this, but by less than 4 cm in a tick, PhysX also takes
    /// the old places into account, with the middle of the old and of the new normal. That is
    /// left out here.
    fn found_at_box(&self, block: &Block, kept: &mut Option<Kept>) -> Vec<Contact> {
        let around = Aabb::from_half_extents(block.place, block.extent() + self.reach);
        if !around.intersects(&self.box_around()) {
            *kept = None;
            return Vec::new();
        }
        kept.take_if(|kept| !kept.is_good_at_a_box(block));
        let kept = kept.get_or_insert_with(|| {
            let contact = box_contact(&self.hull, block, self.reach);
            let places = contact.map_or(0, |contact| contact.places);
            let margin = MARGIN.min(MARGIN_OF_A_BOX * block.half_size.min_element());
            Kept {
                place: block.place,
                turn: block.turn,
                stays: AT_A_BOX_STAYS[places.min(AT_A_BOX_STAYS.len() - 1)] * margin,
                contacts: contact.into_iter().collect(),
            }
        });
        let mut contacts = kept.at(block.place, block.turn);
        contacts.retain(|contact| contact.gap <= self.reach);
        contacts
    }

    /// For the ball at the foot there is only one answer, and with round things, too.
    fn found_by_parry(&self, part: Part, solid: &SolidItem) -> Vec<Contact> {
        let shape = self.collider.shape_scaled();
        let parts = shape.as_compound().map_or(&[][..], |both| both.shapes());
        let Some((place, shape)) = parts.get(part as usize) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        contact_manifolds(
            solid.collider,
            solid.position.0 - self.middle,
            *solid.rotation,
            &shape.clone().into(),
            place.translation,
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

/// What a player touches of one body.
#[derive(Default)]
struct Touched {
    contacts: Vec<Contact>,
    /// How fast each of these places moves.
    velocities: Vec<Vec3>,
}

impl Touched {
    fn limits(&self) -> impl Iterator<Item = Limit> + '_ {
        let solved = in_the_solver(&self.contacts).into_iter();
        solved.map(|(number, normal)| {
            let gap = self.contacts[number].gap;
            Limit::new(normal, gap, self.velocities[number])
        })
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
    fn new(normal: Vec3, gap: f32, others: Vec3) -> Self {
        let way = -CLOSED_PER_TICK * gap / DT;
        let others = others.dot(normal);
        Self {
            normal,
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
        (Entity, &Collider, Has<ColliderDisabled>),
        (&FpsController, &FpsTuning),
        (&mut Position, &mut LinearVelocity),
        &mut Touches,
    )>,
) {
    for (
        (player, collider, is_switched_off),
        (controller, tuning),
        (mut position, mut velocity),
        mut touches,
    ) in &mut players
    {
        touches.all.clear();
        let mut before = std::mem::take(&mut touches.kept);
        if is_switched_off {
            continue;
        }
        let body = Body::new(collider, position.0, controller, tuning, touches.reach);
        let foot = Foot::new(position.0, velocity.0, controller, tuning);
        // Everything that stands still is one body to PhysX.
        let mut touched: BTreeMap<Option<Entity>, Touched> = BTreeMap::new();
        for pair in graph.iter_active_mut() {
            let Some((other, carrier)) = other_side(pair, player) else {
                continue;
            };
            let Ok(solid) = around.solids.get(other) else {
                continue;
            };
            let moving = carrier.filter(|body| around.moves(*body));
            let carrier = carrier.and_then(|body| around.carriers.get(body).ok());
            // Two bodies that move each other stay Avian's business.
            let is_avians = carrier.as_ref().is_some_and(|body| body.kind.is_dynamic());
            let parts = [Part::Body, Part::Foot];
            let mut kept = parts.map(|part| before.remove(&(part, other)));
            let contacts = body.contacts(&solid, &mut kept);
            for (part, kept) in parts.into_iter().zip(kept) {
                touches.kept.extend(kept.map(|kept| ((part, other), kept)));
            }
            for (part, mut contact) in contacts {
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
                    let touched = touched.entry(moving).or_default();
                    touched.velocities.push(others.unwrap_or_default());
                    touched.contacts.push(contact);
                }
            }
            if !is_avians {
                let points = pair.manifolds.iter_mut().flat_map(|m| &mut m.points);
                points.for_each(|point| point.penetration = -FAR_APART);
            }
        }
        let mut limits: Vec<_> = touched.values().flat_map(Touched::limits).collect();
        let way = solve(&mut limits, &mut velocity.0);
        position.0 += (way - velocity.0) * DT;
    }
}

#[cfg(test)]
mod tests {
    use super::super::controller::{Stance, build_solid_trimesh};
    use super::*;

    fn floor(gap: f32, speed: f32) -> Limit {
        Limit::new(Vec3::Y, gap, Vec3::Y * speed)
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

    /// A wall of 8 x 8 m that begins 3 cm before the prism. Something else of the same mesh
    /// reaches so far to the front of it.
    fn gaps_at_a_wall(front: f32) -> impl FnMut(f32, f32) -> Vec<f32> {
        let corners = [
            [-4.0, -4.0, 0.0],
            [4.0, -4.0, 0.0],
            [4.0, 4.0, 0.0],
            [-4.0, 4.0, 0.0],
            [3.0, -4.0, front],
        ];
        let corners = corners.map(Vec3::from).to_vec();
        let triangles = vec![[0, 1, 2], [0, 2, 3], [0, 1, 4]];
        let wall = build_solid_trimesh(corners, triangles).unwrap();
        let mut kept = [None, None];
        move |reach, away| {
            let tuning = FpsTuning::default();
            let shape = tuning.collider(Stance::Standing);
            let controller = FpsController::default();
            let body = Body::new(&shape, Vec3::ZERO, &controller, &tuning, reach);
            let place = Vec3::NEG_Z * (body.hull.extent(Vec3::Z) + 0.03 + away);
            let wall = wall.shape_scaled().as_trimesh().unwrap();
            let (found, _) = body.found_at_mesh(wall, place, Quat::IDENTITY, &mut kept);
            found.iter().map(|contact| contact.gap).collect()
        }
    }

    fn is_one_gap(gaps: &[f32], gap: f32) -> bool {
        gaps.len() == 1 && (gaps[0] - gap).abs() < 1.0e-5
    }

    /// Whoever runs up to a wall and stops there goes on touching it until he has moved by 1 cm,
    /// and touches nothing new before that.
    #[test]
    fn what_was_found_at_a_mesh_stays_for_a_while() {
        let mut gaps = gaps_at_a_wall(1.0);
        assert!(is_one_gap(&gaps(0.05, 0.0), 0.03));
        assert!(is_one_gap(&gaps(CONTACT_OFFSET, 0.0), 0.03));
        assert!(is_one_gap(&gaps(CONTACT_OFFSET, 0.009), 0.039));
        assert!(gaps(CONTACT_OFFSET, 0.011).is_empty());
        assert!(gaps(0.05, 0.002).is_empty());
        assert!(is_one_gap(&gaps(0.05, 0.0), 0.03));
    }

    /// Nothing stays if the whole mesh is out of reach.
    #[test]
    fn a_flat_wall_is_forgotten_at_once() {
        let mut gaps = gaps_at_a_wall(0.0);
        assert!(is_one_gap(&gaps(0.05, 0.0), 0.03));
        assert!(gaps(CONTACT_OFFSET, 0.0).is_empty());
        assert!(is_one_gap(&gaps(0.05, 0.0), 0.03));
    }

    /// Somebody hangs at the far edge of a gap, a little too low. If he comes up without moving on,
    /// the edge goes on being a wall to him until he has moved by 19 mm.
    #[test]
    fn a_wall_does_not_become_a_floor_at_once() {
        let tuning = FpsTuning::default();
        let shape = tuning.collider(Stance::Standing);
        let controller = FpsController::default();
        let body = Body::new(&shape, Vec3::ZERO, &controller, &tuning, 0.05);
        let mut kept = None;
        // How high the feet are above the floor behind the edge. They reach 1 mm over it.
        let mut normal = |height: f32| {
            let half_size = Vec3::new(20.0, 2.0, 20.0);
            let far = body.hull.extent(Vec3::Z) - 0.001 + half_size.z;
            let feet = -body.hull.extent(Vec3::Y);
            let block = Block {
                half_size,
                place: Vec3::new(0.0, feet - height - half_size.y, -far),
                turn: Quat::IDENTITY,
            };
            let found = body.found_at_box(&block, &mut kept);
            assert_eq!(found.len(), 1);
            found[0].normal
        };
        assert!(normal(0.003).distance(Vec3::Y) < 1.0e-5);
        assert!(normal(-0.016).distance(Vec3::Z) < 1.0e-5);
        assert!(normal(0.002).distance(Vec3::Z) < 1.0e-5);
        assert!(normal(0.003).distance(Vec3::Y) < 1.0e-5);
    }

    /// The contact with a wall that turns away turns with it.
    #[test]
    fn a_kept_contact_goes_with_its_mesh() {
        let contact = Contact::new(Vec3::Z, &[(0.01, Vec3::new(0.0, 0.0, -0.61))]);
        let kept = Kept {
            place: Vec3::new(0.0, 0.0, -0.61),
            turn: Quat::IDENTITY,
            stays: BODY_STAYS * MARGIN,
            contacts: contact.into_iter().collect(),
        };
        let place = Vec3::new(0.0, 0.004, -0.615);
        let turn = Quat::from_rotation_y(0.01);
        assert!(kept.is_good_at_a_mesh(place, turn));
        let now = kept.at(place, turn)[0];
        assert!(now.normal.distance(turn * Vec3::Z) < 1.0e-6);
        assert!((now.gap - 0.015).abs() < 1.0e-5 && now.point.distance(place) < 1.0e-6);
        assert!(!kept.is_good_at_a_mesh(place, Quat::from_rotation_y(0.05)));
    }
}
