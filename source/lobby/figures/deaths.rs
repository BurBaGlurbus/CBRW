//! What is left of players who have died (`GameManager.PlayerDied` `0xE28C10`): ten parts that
//! fly apart, or a body that falls over. Nobody sends anything about them. Every computer moves
//! its own copy, and it stays until the scene ends.

use super::{
    models::{Figure, Joint, Models, Puppet, Workshop},
    skeleton::Skeleton,
    wardrobe::{Clothes, Dyes, Fit},
};
use crate::lobby::is_online;
use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::{
    controller::OBJECTS,
    net::{
        client::News,
        convert::vector,
        outfit::Worn,
        round::{Effect, Remains},
    },
    online::{
        Online, OnlineNews, SceneThing,
        level::{Deadly, OfMap},
        loose,
        map::Volume,
        view::FALLEN,
    },
};
use std::{array, f32::consts::PI};

/// `ExplodePlayer.Start` `0x1595FF0`: the hardest blow on a part, in newton seconds, and what a
/// part weighs.
const BLAST: f32 = 650.0;
const PART_MASS: f32 = 10.0;

/// `MakeRagdoll` `0x1074D00`: every bone gets a body of 1 kg that flies against the direction
/// of the blow, with this `drag` and `angularDrag`.
const FALL_SPEED: f32 = 12.0;
const BONE_MASS: f32 = 1.0;
const AIR_DRAG: f32 = 0.2;
const SPIN_DRAG: f32 = 1.0;
/// The radius of a new `SphereCollider`, in the axes of the bone.
const RADIUS: f32 = 0.5;
/// With the same radius the neck would push the shoulders away for ever, which hang on the same
/// bone as itself.
const NECK_RADIUS: f32 = 0.39;
/// The limits of a new `CharacterJoint` in degrees: how far a bone can turn about its x-axis,
/// and how far this axis can lean.
const TURN: [f32; 2] = [-20.0, 70.0];
const LEAN: f32 = 40.0;
/// A body comes to rest when all its bones are slower than this. The first value is Unity's. The
/// second one is higher, because the ground and Avian's joints press the bones against each
/// other: they keep a spin of up to 3 radians per second without turning.
const REST: SleepThreshold = SleepThreshold {
    linear: 0.1,
    angular: 4.0,
};
/// What is added to this in every second, or one fall in six would creep on for ever.
const FATIGUE: SleepThreshold = SleepThreshold {
    linear: 0.05,
    angular: 1.0,
};

/// The bone that carries all others, and what has the tag "Ignore" and goes along stiffly.
const FIRST_BONE: &str = "Hips";
const STIFF: [&str; 9] = [
    "Eye.L",
    "Eye.R",
    "Jaw_lower",
    "Jaw_upper",
    "Hats",
    "Crown2",
    "NamePosition",
    "Fingers.L_end",
    "Fingers.R_end",
];
/// `ScrollingGroundCollider.OnCollisionStay` `0x14CCB00`: the ground that rushes past the Toxic
/// Train carries away what falls on it with so many newtons, and after so many seconds all of
/// it is gone.
const SWEEP: Vec3 = Vec3::new(-1000.0, 0.0, 0.0);
const SWEPT_SECONDS: f32 = 4.0;

/// All that is left of one player.
#[derive(Component)]
#[require(OfMap, SceneThing)]
#[relationship_target(relationship = PieceOf, linked_spawn)]
struct Leftovers(Vec<Entity>);

/// A part of the [`Leftovers`] of a player, which goes with them.
#[derive(Component)]
#[relationship(relationship_target = Leftovers)]
struct PieceOf(Entity);

/// The ground of the Toxic Train has touched it. It is there for so many more seconds.
#[derive(Component)]
struct Swept(f32);

/// What parts and bones have in common.
fn remains(player: Entity) -> impl Bundle {
    (
        PieceOf(player),
        loose::rolling(),
        OBJECTS,
        TransformInterpolation,
        Visibility::default(),
    )
}

/// `Random.insideUnitSphere`.
fn somewhere() -> Vec3 {
    loop {
        let point = Vec3::from_array(array::from_fn(|_| 2.0 * fastrand::f32() - 1.0));
        if point.length_squared() <= 1.0 {
            return point;
        }
    }
}

fn burst(models: &Models, commands: &mut Commands, body: Transform) {
    let player = commands.spawn_empty().id();
    for piece in &models.pieces {
        let part = commands.spawn((
            remains(player),
            body * piece.place,
            Volume::block(piece.middle, Quat::IDENTITY, piece.size).solid(),
            ColliderDensity(PART_MASS / piece.size.element_product()),
            LinearVelocity(somewhere() * BLAST / PART_MASS),
            // Fast parts pass thin walls, like everything in the original.
            SweptCcd::new().with_filter(CcdFilter::NONE),
        ));
        let part = part.id();
        models.hang(&piece.parts, commands, part);
    }
}

/// Marks the bones that fall.
#[derive(Component)]
struct Bone;

/// A bone that falls. The joint is where the bone begins.
#[derive(Clone, Copy)]
struct Ball {
    player: Entity,
    entity: Entity,
    place: Transform,
}

impl Ball {
    fn drop(
        commands: &mut Commands,
        player: Entity,
        bone: Transform,
        radius: f32,
        velocity: Vec3,
    ) -> Self {
        let place = bone.with_scale(Vec3::ONE);
        let radius = radius * bone.scale.x;
        let mut entity = commands.spawn((
            Bone,
            remains(player),
            place,
            Collider::sphere(radius),
            ColliderDensity(BONE_MASS / (4.0 / 3.0 * PI * radius.powi(3))),
            LinearVelocity(velocity),
            LinearDamping(AIR_DRAG),
            REST,
        ));
        entity.insert(AngularDamping(SPIN_DRAG));
        Self {
            player,
            entity: entity.id(),
            place,
        }
    }

    /// Hangs another bone on this one, as they are now.
    fn hold(&self, commands: &mut Commands, below: &Self) {
        let back = self.place.rotation.inverse();
        let seat = back * (below.place.translation - self.place.translation);
        let turn = back * below.place.rotation;
        commands.spawn((
            PieceOf(self.player),
            hinge(self.entity, below.entity, seat, turn),
            JointCollisionDisabled,
        ));
    }
}

/// Unity's `CharacterJoint`. The bone `below` hangs at `seat` and is turned by `turn`, both seen
/// from the bone `above`, and moves from there as far as its limits allow.
///
/// Avian measures its limits at an axis across the "twist axis": the swing limit is how far this
/// axis leans, and the twist limit is the turn about it.
fn hinge(above: Entity, below: Entity, seat: Vec3, turn: Quat) -> SphericalJoint {
    let axis = SphericalJoint::DEFAULT_TWIST_AXIS.any_orthonormal_vector();
    let basis = Quat::from_rotation_arc(axis, Vec3::X);
    let [least, most] = TURN.map(f32::to_radians);
    let lean = LEAN.to_radians();
    SphericalJoint::new(above, below)
        .with_local_anchor1(seat)
        .with_local_basis1(turn * basis)
        .with_local_basis2(basis)
        .with_swing_limits(-lean, lean)
        .with_twist_limits(least, most)
}

/// Drops the bones of a figure that stands like in the files: the animation has no say any more.
/// The hat falls like a bone, whether the player wears one or not.
fn drop_bones(
    figure: &Figure,
    fit: Fit,
    commands: &mut Commands,
    body: Transform,
    velocity: Vec3,
) -> Puppet {
    let player = commands.spawn_empty().id();
    let mut skeleton = Skeleton::new(figure);
    skeleton.places[0].translation = FALLEN;
    fit.lift(figure, &mut skeleton.places);
    let mut balls: Vec<Option<Ball>> = Vec::with_capacity(figure.nodes.len());
    let mut nodes: Vec<Entity> = Vec::with_capacity(figure.nodes.len());
    for (number, node) in figure.nodes.iter().enumerate() {
        let name = node.name.as_str();
        let whole = body * skeleton.whole(number);
        let above = node.parent.and_then(|parent| balls[parent]);
        let falls = name == FIRST_BONE || above.is_some() && !STIFF.contains(&name);
        let ball = falls.then(|| {
            let radius = if name == "Neck" { NECK_RADIUS } else { RADIUS };
            Ball::drop(commands, player, whole, radius, velocity)
        });
        if let (Some(above), Some(ball)) = (&above, &ball) {
            above.hold(commands, ball);
        }
        let mut joint = commands.spawn(Joint);
        match (ball, node.parent) {
            (Some(ball), _) => {
                joint.insert((Transform::from_scale(whole.scale), ChildOf(ball.entity)))
            }
            (None, Some(parent)) => joint.insert((skeleton.places[number], ChildOf(nodes[parent]))),
            (None, None) => joint.insert((whole, PieceOf(player))),
        };
        nodes.push(joint.id());
        balls.push(ball);
    }
    Puppet { nodes }
}

fn fall(
    models: &Models,
    commands: &mut Commands,
    dyes: &mut Dyes,
    outfit: &[Worn],
    body: Transform,
    velocity: Vec3,
) {
    let fit = Fit::of(models, outfit);
    let puppet = drop_bones(&models.player, fit, commands, body, velocity);
    Clothes::new(models, &puppet, commands).change(outfit, models, &puppet, commands, dyes);
    if let Some(shirt) = models.player.skin("shirt") {
        models.dress(shirt, &puppet, commands, |_, mesh| {
            models.fallen_shirt().put_on(mesh);
        });
    }
}

fn leave_remains(
    mut commands: Commands,
    online: Res<Online>,
    workshop: Res<Workshop>,
    mut dyes: ResMut<Dyes>,
    mut news: MessageReader<OnlineNews>,
) {
    let (Some(round), Some(models)) = (online.round(), workshop.models()) else {
        return news.clear();
    };
    for OnlineNews(news) in news.read() {
        let News::Round(Effect::Died {
            player,
            killer,
            direction,
        }) = *news
        else {
            continue;
        };
        let Some((body, remains)) = online.body_of(player).zip(round.remains(killer)) else {
            continue;
        };
        match remains {
            Remains::Parts => burst(models, &mut commands, body),
            Remains::Body => {
                let velocity = vector(direction).normalize_or_zero() * -FALL_SPEED;
                let outfit = online.client().outfit(player).unwrap_or_default();
                fall(models, &mut commands, &mut dyes, outfit, body, velocity);
            }
        }
    }
}

type Falling = (With<Bone>, Without<Sleeping>);

fn tire(time: Res<Time>, mut bones: Query<&mut SleepThreshold, Falling>) {
    let seconds = time.delta_secs();
    for mut rest in &mut bones {
        rest.linear += FATIGUE.linear * seconds;
        rest.angular += FATIGUE.angular * seconds;
    }
}

fn sweep(
    mut commands: Commands,
    time: Res<Time>,
    collisions: Collisions,
    grounds: Query<Entity, With<Deadly>>,
    mut pieces: Query<(&PieceOf, &ComputedMass, &mut LinearVelocity)>,
) {
    for ground in &grounds {
        for thing in collisions.entities_colliding_with(ground) {
            if let Ok((player, mass, mut velocity)) = pieces.get_mut(thing) {
                velocity.0 += SWEEP * mass.inverse() * time.delta_secs();
                let mut player = commands.entity(player.0);
                player.insert_if_new(Swept(SWEPT_SECONDS));
            }
        }
    }
}

fn vanish(mut commands: Commands, time: Res<Time>, mut swept: Query<(Entity, &mut Swept)>) {
    for (player, mut swept) in &mut swept {
        swept.0 -= time.delta_secs();
        if swept.0 <= 0.0 {
            commands.entity(player).despawn();
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, leave_remains.run_if(is_online))
        // A body must not be swept away once more after it has vanished.
        .add_systems(FixedUpdate, (sweep, tire, vanish).chain());
}

#[cfg(test)]
mod tests {
    use super::{
        super::models::{Node, read_player},
        *,
    };
    use crate::map::scene::clear;
    use bevy::{ecs::world::CommandQueue, time::TimeUpdateStrategy};
    use fps_controller::controller::physics_plugins;
    use std::{collections::HashMap, time::Duration};

    const FRAME: f32 = 0.01;

    fn world() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            bevy::mesh::MeshPlugin,
            physics_plugins(),
        ))
        .insert_resource(Gravity(Vec3::NEG_Y * 9.81))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            FRAME,
        )))
        .insert_resource(Time::<Fixed>::from_hz(50.0));
        app.add_systems(FixedUpdate, (sweep, tire, vanish).chain());
        app.finish();
        app.cleanup();
        app.world_mut().spawn((
            RigidBody::Static,
            Collider::cuboid(100.0, 1.0, 100.0),
            Transform::from_xyz(0.0, -0.5, 0.0),
        ));
        app
    }

    fn run(app: &mut App, seconds: f32) {
        for _ in 0..(seconds / FRAME).round() as u32 {
            app.update();
        }
    }

    fn count_remains(app: &mut App) -> usize {
        let world = app.world_mut();
        let mut remains = world.query_filtered::<(), Or<(
            With<Bone>,
            With<Joint>,
            With<SphericalJoint>,
            With<Leftovers>,
        )>>();
        remains.iter(world).count()
    }

    fn order(app: &mut App, action: impl FnOnce(&mut Commands)) {
        let mut queue = CommandQueue::default();
        action(&mut Commands::new(&mut queue, app.world()));
        queue.apply(app.world_mut());
    }

    /// A bone that hangs on another one, pulled by a steady spin about one of its axes.
    fn bent_by(spin: Vec3) -> Quat {
        let mut app = world();
        app.insert_resource(Gravity(Vec3::ZERO));
        let above = app.world_mut().spawn((
            RigidBody::Static,
            Collider::sphere(0.1),
            Transform::from_xyz(0.0, 5.0, 0.0),
        ));
        let above = above.id();
        let below = app.world_mut().spawn((
            RigidBody::Dynamic,
            Collider::sphere(0.1),
            Transform::from_xyz(0.0, 5.0, 0.0),
            GravityScale(0.0),
            SleepingDisabled,
        ));
        let below = below.id();
        let joint = hinge(above, below, Vec3::ZERO, Quat::IDENTITY);
        app.world_mut().spawn((joint, JointCollisionDisabled));
        for _ in 0..300 {
            let mut body = app.world_mut().entity_mut(below);
            body.insert(AngularVelocity(spin));
            app.update();
        }
        app.world().get::<Rotation>(below).unwrap().0
    }

    #[test]
    fn bones_turn_about_one_axis_and_lean_to_all_sides() {
        let bend = |spin: Vec3| {
            let turn = bent_by(spin).to_scaled_axis();
            let along = spin.normalize();
            assert!(
                turn.reject_from(along).length() < 0.05,
                "{spin} led to {turn}"
            );
            turn.dot(along).to_degrees()
        };
        let cases = [
            (Vec3::X, TURN[1]),
            (Vec3::NEG_X, -TURN[0]),
            (Vec3::Y, LEAN),
            (Vec3::NEG_Y, LEAN),
            (Vec3::Z, LEAN),
            (Vec3::NEG_Z, LEAN),
        ];
        for (way, limit) in cases {
            let angle = bend(way * 2.0);
            assert!((angle - limit).abs() < 4.0, "{way}: {angle} for {limit}");
        }
    }

    /// Checks that a fallen body stays whole and comes to rest on the ground.
    fn check_fall(figure: &Figure, height: f32, velocity: Vec3) {
        let mut app = world();
        let body = Transform::from_xyz(0.0, height, 0.0);
        order(&mut app, |commands| {
            drop_bones(figure, Fit::default(), commands, body, velocity);
        });
        let mut joints = app.world_mut().query::<&SphericalJoint>();
        let joints: Vec<SphericalJoint> = joints.iter(app.world()).cloned().collect();
        let stretch = |app: &App| {
            let place = |entity: Entity, anchor: Option<Vec3>| {
                let position = app.world().get::<Position>(entity).unwrap().0;
                let rotation = app.world().get::<Rotation>(entity).unwrap().0;
                position + rotation * anchor.unwrap()
            };
            let gaps = joints.iter().map(|joint| {
                place(joint.body1, joint.local_anchor1())
                    .distance(place(joint.body2, joint.local_anchor2()))
            });
            gaps.fold(0.0_f32, f32::max)
        };
        let mut most = 0.0_f32;
        for _ in 0..800 {
            app.update();
            most = most.max(stretch(&app));
        }
        assert!(most < 0.6, "a joint has opened by {most} m");
        let end = stretch(&app);
        assert!(end < 0.02, "a joint is still open by {end} m");
        let world = app.world_mut();
        let mut bones = world.query_filtered::<(&Position, Has<Sleeping>), With<Bone>>();
        for (position, sleeps) in bones.iter(world) {
            assert!((0.1..1.0).contains(&position.y), "{position:?}");
            assert!(sleeps, "the bone at {position:?} still moves");
        }
    }

    /// Something like a human: names, what they hang on, and places in metres.
    fn simple_figure() -> Figure {
        let bones = [
            ("PlayerModel", None, [0.0, 0.39, 0.0]),
            ("Hips", Some(0), [0.0, -0.3, 0.0]),
            ("Leg.L", Some(1), [-0.22, 0.0, 0.0]),
            ("Foot.L", Some(2), [-0.06, -1.0, 0.0]),
            ("Leg.R", Some(1), [0.22, 0.0, 0.0]),
            ("Foot.R", Some(4), [0.06, -1.0, 0.0]),
            ("Spine", Some(1), [0.0, 0.4, 0.0]),
            ("Chest", Some(6), [0.0, 0.5, 0.0]),
            ("Head", Some(7), [0.0, 0.4, 0.0]),
            ("Eye.L", Some(8), [-0.1, 0.4, -0.2]),
            ("Upper Arm.L", Some(7), [-0.45, 0.1, 0.0]),
            ("Hand.L", Some(10), [-0.9, 0.0, 0.0]),
            ("Upper Arm.R", Some(7), [0.45, 0.1, 0.0]),
            ("Hand.R", Some(12), [0.9, 0.0, 0.0]),
            ("HatRend  (1)", Some(8), [0.0, 0.48, -0.016]),
        ];
        const SIZE: f32 = 0.34;
        let nodes = bones.map(|(name, parent, place)| {
            let place = Vec3::from_array(place);
            let place = match parent {
                Some(_) => Transform::from_translation(place / SIZE),
                None => Transform::from_translation(place).with_scale(Vec3::splat(SIZE)),
            };
            Node {
                name: name.to_string(),
                parent,
                place,
            }
        });
        Figure {
            nodes: nodes.into(),
            skins: Vec::new(),
            things: Vec::new(),
            avatar: None,
            motions: Vec::new(),
            node_motions: HashMap::new(),
        }
    }

    #[test]
    fn a_body_falls_over_and_lies_still() {
        let figure = simple_figure();
        check_fall(&figure, 1.9, Vec3::X * FALL_SPEED);
        check_fall(&figure, 1.9, Vec3::ZERO);
    }

    #[test]
    fn the_train_leaves_bodies_behind() {
        let mut app = world();
        let world = app.world_mut();
        let floor = world
            .query_filtered::<Entity, With<Collider>>()
            .single(world);
        world.entity_mut(floor.unwrap()).insert(Deadly);
        let figure = simple_figure();
        order(&mut app, |commands| {
            let body = Transform::from_xyz(0.0, 1.9, 0.0);
            drop_bones(&figure, Fit::default(), commands, body, Vec3::ZERO);
        });
        run(&mut app, 2.0);
        let world = app.world_mut();
        let mut bones = world.query_filtered::<&Position, With<Bone>>();
        let ahead = bones.iter(world).map(|place| place.x);
        let ahead = ahead.fold(f32::MIN, f32::max);
        assert!(ahead < -20.0, "a bone is still at {ahead} m");
        run(&mut app, 3.0);
        assert_eq!(count_remains(&mut app), 0);
    }

    #[test]
    fn nothing_falls_into_the_next_map() {
        let mut app = world();
        let figure = simple_figure();
        order(&mut app, |commands| {
            let body = Transform::IDENTITY;
            drop_bones(&figure, Fit::default(), commands, body, Vec3::ZERO);
        });
        run(&mut app, 0.1);
        assert!(count_remains(&mut app) > 0);
        let end_map = |mut commands: Commands, of_map: Query<Entity, With<OfMap>>| {
            clear(&mut commands, &of_map);
        };
        app.world_mut().run_system_cached(end_map).unwrap();
        assert_eq!(count_remains(&mut app), 0);
    }

    #[test]
    fn only_bones_fall_by_themselves() {
        let mut app = world();
        let figure = simple_figure();
        let mut nodes = Vec::new();
        order(&mut app, |commands| {
            let body = Transform::from_xyz(1.0, 2.0, 3.0);
            nodes = drop_bones(&figure, Fit::default(), commands, body, Vec3::ZERO).nodes;
        });
        app.world_mut().flush();
        assert_eq!(nodes.len(), figure.nodes.len());
        let world = app.world_mut();
        let mut balls = world.query_filtered::<(), With<Bone>>();
        // Every node but the first one and the eye.
        assert_eq!(balls.iter(world).count(), figure.nodes.len() - 2);
        let places = world.run_system_cached_with(
            |nodes: In<Vec<Entity>>, places: TransformHelper| -> Vec<Vec3> {
                let place = |&node| places.compute_global_transform(node).unwrap();
                nodes.iter().map(|node| place(node).translation()).collect()
            },
            nodes,
        );
        let mut skeleton = Skeleton::new(&figure);
        skeleton.places[0].translation = FALLEN;
        for (number, place) in places.unwrap().into_iter().enumerate() {
            let expected = skeleton.whole(number).translation + Vec3::new(1.0, 2.0, 3.0);
            assert!(place.distance(expected) < 1e-4, "node {number}: {place}");
        }
    }

    #[test]
    #[ignore = "reads the original's files"]
    fn the_body_of_the_original_lies_still() {
        let figure = read_player();
        for number in 0..12 {
            let share = number as f32 / 12.0;
            let way = Quat::from_rotation_y(share * 2.0 * PI) * Vec3::X;
            let speed = if number % 3 == 0 { 0.0 } else { FALL_SPEED };
            check_fall(&figure, 1.9 + 4.0 * share, way * speed);
        }
    }
}
