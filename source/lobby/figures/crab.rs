//! The crab of Crab Fight. The rules know where it stands and which clips run ([`Boss`]); here
//! the clips move its skeleton, and this in turn tells the rules where its body is
//! ([`Bones`]).

use super::{
    Backstage,
    eyes::Eyes,
    models::{Figure, Joint, Models, Part, Puppet, Workshop},
    players::OWN_FACE,
    skeleton::Skeleton,
};
use crate::lobby::is_online;
use bevy::prelude::*;
use fps_controller::{
    controller::FpsCamera,
    net::convert::{rotation, vector},
    online::{
        Online,
        level::OfMap,
        map::{CrabFacts, MapFacts},
        modes::crab::{Bones, Boss, Motion, Playing},
    },
};
use std::f32::consts::FRAC_PI_2;

/// `PlayerEyes` of the crab: metres and degrees. Its "head" are the hips.
const SIGHT: f32 = 70.0;
const WIDEST_GLANCE: f32 = 90.0;

/// The bone that the noises of the crab come from.
#[derive(Component)]
pub struct CrabHips;

#[derive(Component)]
struct Crab {
    puppet: Puppet,
    eyes: Eyes,
}

/// The names of the clips in the original.
fn clip_of(motion: Motion) -> &'static str {
    match motion {
        Motion::Spawn => "CrabSpawn",
        Motion::Idle => "Idle",
        Motion::Rotate => "Rotate",
        Motion::Jump => "CrabJump",
        Motion::Slam => "CrabSlam",
        Motion::Rain => "CrabRain",
        Motion::Spikes => "CrabSpikes",
        Motion::JumpDouble => "CrabJumpDouble",
        Motion::Death => "CrabDeath",
        Motion::Dead => "Dead",
    }
}

fn build(models: &Models, commands: &mut Commands, root: Entity) -> Puppet {
    let puppet = models.build(&models.crab, commands, root);
    for skin in &models.crab.skins {
        models.dress(skin, &puppet, commands, Part::put_on);
    }
    for thing in &models.crab.things {
        models.hang(&thing.parts, commands, puppet.nodes[thing.node]);
    }
    puppet
}

/// Where a crab will come, it gets ready with the map.
fn rehearse(
    mut commands: Commands,
    (workshop, facts): (Res<Workshop>, Res<MapFacts>),
    stages: Query<Entity, Added<Backstage>>,
) {
    let Some(models) = workshop.models().filter(|_| facts.crab.is_some()) else {
        return;
    };
    for stage in &stages {
        build(models, &mut commands, stage);
    }
}

fn appear(
    mut commands: Commands,
    workshop: Res<Workshop>,
    (boss, facts): (Res<Boss>, Res<MapFacts>),
    crabs: Query<(), With<Crab>>,
) {
    let Some(models) = workshop.models() else {
        return;
    };
    // In the frame in which a map ends, its figure is gone and the rules still have the crab.
    // Another one would stay in the next map.
    let has_ended = facts.crab.is_none();
    if !boss.is_there() || has_ended || !crabs.is_empty() {
        return;
    }
    let root = (OfMap, Transform::default(), Visibility::default());
    let root = commands.spawn(root).id();
    let puppet = build(models, &mut commands, root);
    if let Some(hips) = models.crab.node("Hips") {
        commands.entity(puppet.nodes[hips]).insert(CrabHips);
    }
    let eyes = Eyes::new(SIGHT, WIDEST_GLANCE);
    commands.entity(root).insert(Crab { puppet, eyes });
}

/// The skeleton in its clips. It stands in the middle of its own axes, as large as in the map.
fn moved(crab: &Figure, (now, change): (Playing, Option<(Playing, f32)>)) -> Skeleton<'_> {
    let in_clip = |playing: Playing| {
        let mut skeleton = Skeleton::new(crab);
        if let Some(clip) = crab.node_motions.get(clip_of(playing.motion)) {
            clip.show(playing.seconds, &mut skeleton.places);
        }
        skeleton
    };
    let mut skeleton = in_clip(now);
    if let Some((next, share)) = change {
        skeleton.blend(&in_clip(next), share);
    }
    skeleton.places[0] = Transform::from_scale(crab.nodes[0].place.scale);
    skeleton
}

/// The bones that somebody can run into.
fn body(skeleton: &Skeleton, crab: &Figure, facts: &CrabFacts) -> Vec<Transform> {
    let place = |name: &str| Some(skeleton.whole(crab.node(name)?).with_scale(Vec3::ONE));
    let bones = facts.bones.iter();
    bones
        .map(|bone| place(&bone.name).unwrap_or_else(|| bone.resting()))
        .collect()
}

/// Puts the crab into its pose for this frame. Its body has it before it appears, so that it
/// never stands in the middle of the map as it does in the files.
fn pose(
    (time, online, workshop): (Res<Time>, Res<Online>, Res<Workshop>),
    (boss, facts): (Res<Boss>, Res<MapFacts>),
    mut bones: ResMut<Bones>,
    cameras: Query<&GlobalTransform, With<FpsCamera>>,
    mut crabs: Query<&mut Crab>,
    mut joints: Query<&mut Transform, With<Joint>>,
) {
    let (Some(models), Some(facts)) = (workshop.models(), &facts.crab) else {
        return;
    };
    let mut skeleton = moved(&models.crab, boss.playing());
    bones.0 = body(&skeleton, &models.crab, facts);
    skeleton.places[0] = boss.place() * skeleton.places[0];
    let node = |name: &str| models.crab.node(name);
    let eyes: Vec<usize> = ["Eye.L", "Eye.R"].into_iter().filter_map(node).collect();
    let (Some(round), Some(head)) = (online.round(), node("Hips")) else {
        return;
    };

    for mut crab in &mut crabs {
        let camera = cameras.iter().next().map(GlobalTransform::translation);
        // The dead count as well, where they have died.
        let players = round.players();
        let players = players.map(|(id, player)| (id, vector(player.body.position)));
        crab.eyes
            .choose(time.delta_secs(), boss.place().translation, camera, players);
        let target = crab.eyes.target().and_then(|target| round.player(target));
        let target = target.map(|player| vector(player.body.position) + OWN_FACE);
        let sees = target.is_some_and(|target| crab.eyes.turn(&mut skeleton, head, &eyes, target));
        if !sees {
            // `defaultRotationEuler`.
            let down = rotation(Quat::from_rotation_x(FRAC_PI_2));
            for &eye in &eyes {
                skeleton.places[eye].rotation = down;
            }
        }
        for (&node, place) in crab.puppet.nodes.iter().zip(&skeleton.places) {
            if let Ok(mut transform) = joints.get_mut(node) {
                *transform = *place;
            }
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, (appear, rehearse).run_if(is_online))
        .add_systems(
            PostUpdate,
            pose.before(TransformSystems::Propagate).run_if(is_online),
        );
}

#[cfg(test)]
mod tests {
    use super::{super::models::read_crab, *};
    use crate::map::scene::load_facts;
    use bevy::ecs::world::CommandQueue;

    fn playing(motion: Motion, seconds: f32) -> Playing {
        Playing { motion, seconds }
    }

    /// The boxes of the map and the figure come out of different importers.
    #[test]
    #[ignore = "reads the original's files"]
    fn the_body_belongs_to_the_figure() {
        let crab = read_crab();
        let (mut world, mut queue) = (World::new(), CommandQueue::default());
        let level = load_facts(64).unwrap();
        level.spawn(&mut Commands::new(&mut queue, &world));
        queue.apply(&mut world);
        let facts = world.resource::<MapFacts>().crab.clone().unwrap();
        // As it stands in the file, without any clip.
        let mut rest = Skeleton::new(&crab);
        rest.places[0] = Transform::from_scale(crab.nodes[0].place.scale);
        for (bone, place) in facts.bones.iter().zip(body(&rest, &crab, &facts)) {
            let expected = bone.resting();
            let distance = place.translation.distance(expected.translation);
            let angle = place.rotation.angle_between(expected.rotation);
            assert!(distance < 1e-2 && angle < 1e-2, "{}: {place:?}", bone.name);
        }
    }

    /// The rules have these places as numbers (`Motion::events`).
    #[test]
    #[ignore = "reads the original's files"]
    fn hips_and_claw_strike_where_the_rules_say() {
        let crab = read_crab();
        for (motion, frame, node, place) in [
            (Motion::Spawn, 83.0, "Hips", [0.0, -3.501, 0.0]),
            (Motion::Jump, 127.0, "Hips", [0.0, -3.504, 0.0]),
            (Motion::Slam, 119.0, "SlamPos", [0.0, -5.074, -26.523]),
            (Motion::Spikes, 44.0, "SlamPos", [0.005, -4.708, -21.87]),
            (Motion::Spikes, 50.0, "SlamPos", [0.005, -8.044, -21.482]),
            (Motion::JumpDouble, 127.0, "Hips", [0.0, -3.63, 0.0]),
            (Motion::JumpDouble, 178.0, "Hips", [0.0, -4.778, 0.0]),
        ] {
            let skeleton = moved(&crab, (playing(motion, frame / 60.0), None));
            let found = skeleton.whole(crab.node(node).unwrap()).translation;
            let distance = found.distance(Vec3::from_array(place));
            assert!(distance < 0.02, "{motion:?} {frame}: {found}");
        }
    }
}
