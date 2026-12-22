//! The boulders of the Race (`BoulderController`). After their start they are ordinary bodies
//! that every computer moves for itself.

use super::super::OnlineNews;
use super::super::level::{PartKind, Parts};
use super::super::map::MapFacts;
use super::mode_packets;
use crate::controller::GROUND_ONLY;
use crate::net::packet::HostPacket;
use avian3d::prelude::*;
use bevy::prelude::*;

/// `BoulderController.SpawnBoulder` `0x1738350`: a push of 1 000 000 N for one physics step.
const RADIUS: f32 = 4.168_5;
const MASS: f32 = 1000.0;
const FIRST_SPEED: f32 = 20.0;
const LIFETIME: f32 = 10.0;
/// Its "Boulder" material, which counts more than that of the ground.
const FRICTION: f32 = 0.2;
const BOUNCINESS: f32 = 0.1;
const SPIN_DRAG: f32 = 0.05;

/// It rolls through players and other boulders. Its trigger throws players away.
#[derive(Component, Debug, Clone, Copy)]
pub(in super::super) struct Boulder {
    left: f32,
}

pub(in super::super) fn follow(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    parts: Res<Parts>,
    facts: Res<MapFacts>,
) {
    for packet in mode_packets(&mut news) {
        let HostPacket::SpawnBoulder { spawner } = *packet else {
            continue;
        };
        let place = usize::try_from(spawner)
            .ok()
            .and_then(|spawner| facts.boulders.get(spawner));
        let part = parts.find(|kind| kind == PartKind::Boulder);
        let (Some(&place), Some(part)) = (place, part) else {
            continue;
        };
        let boulder = parts.spawn(&mut commands, part, Transform::from_translation(place));
        commands.entity(boulder).insert((
            Boulder { left: LIFETIME },
            RigidBody::Dynamic,
            Collider::sphere(RADIUS),
            GROUND_ONLY,
            Mass(MASS),
            Friction::new(FRICTION).with_combine_rule(CoefficientCombine::Max),
            Restitution::new(BOUNCINESS).with_combine_rule(CoefficientCombine::Max),
            AngularDamping(SPIN_DRAG),
            LinearVelocity(Vec3::NEG_Y * FIRST_SPEED),
            TransformInterpolation,
        ));
    }
}

pub(in super::super) fn wear_off(
    mut commands: Commands,
    time: Res<Time>,
    mut boulders: Query<(Entity, &mut Boulder)>,
) {
    for (entity, mut boulder) in &mut boulders {
        boulder.left -= time.delta_secs();
        if boulder.left <= 0.0 {
            commands.entity(entity).try_despawn();
        }
    }
}
