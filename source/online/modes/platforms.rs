//! The Floor Is Lava (`PiecesManager`, `LavaPiece`): rings of platforms that sink one after
//! the other.

use super::super::level::{OfMap, PartKind, Parts};
use super::super::motion::MovingBody;
use super::super::{MapCue, OnlineNews};
use super::mode_packets;
use crate::net::packet::HostPacket;
use bevy::prelude::*;
use std::f32::consts::TAU;

/// `LavaPiece.Update` `0x17BDA30`.
const SINK_SPEED: f32 = 0.5;
const SINK_SECONDS: f32 = 1.5;

/// The platforms in the order that the host counts them.
#[derive(Resource, Debug, Default)]
pub(in super::super) struct Platforms(Vec<Entity>);

/// A platform on its way down.
#[derive(Component, Debug, Clone, Copy)]
pub(in super::super) struct Sinking {
    left: f32,
    pose: Transform,
}

/// Which part platform number `index` is a copy of, and where it is (`PiecesManager.
/// MakePieces` `0x1808C80`). The map has the one in the middle; around it are rings with as
/// many places as fit.
fn place(parts: &Parts, index: usize) -> Option<(usize, Transform)> {
    let start = parts.find(|kind| kind == PartKind::StartPlatform)?;
    let middle = parts.pose(start)?;
    if index == 0 {
        return Some((start, middle));
    }
    let part = parts.find(|kind| matches!(kind, PartKind::Platform { .. }))?;
    let Some(PartKind::Platform { distance }) = parts.kind(part) else {
        return None;
    };
    let (mut ring, mut left) = (1.0, index - 1);
    loop {
        let places = (TAU * ring) as usize;
        if left < places {
            let angle = left as f32 * TAU / places as f32;
            // The pieces keep their upright position and turn around the axis that points up.
            let offset = Vec3::new(angle.cos(), 0.0, -angle.sin()) * distance * ring;
            let rotation = Quat::from_rotation_y(-angle) * parts.pose(part)?.rotation;
            return Some((
                part,
                Transform::from_translation(offset.with_y(middle.translation.y))
                    .with_rotation(rotation),
            ));
        }
        left -= places;
        ring += 1.0;
    }
}

/// Where players stand on a platform.
pub(in super::super) fn top(parts: &Parts, index: usize) -> Option<Vec3> {
    let (part, pose) = place(parts, index)?;
    Some(pose.translation + Vec3::Y * parts.top(part, pose.rotation))
}

pub(in super::super) fn follow(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    parts: Res<Parts>,
    mut platforms: ResMut<Platforms>,
    bodies: Query<&Transform, With<OfMap>>,
    mut cues: MessageWriter<MapCue>,
) {
    for packet in mode_packets(&mut news) {
        match packet {
            HostPacket::Pieces { count } => {
                let Some(middle) = parts
                    .find(|kind| kind == PartKind::StartPlatform)
                    .and_then(|part| parts.entity(part))
                else {
                    continue;
                };
                for old in platforms.0.drain(..).filter(|&old| old != middle) {
                    commands.entity(old).try_despawn();
                }
                platforms.0.push(middle);
                let count = usize::try_from(*count).unwrap_or(0).min(MOST);
                platforms.0.extend((1..=count).filter_map(|index| {
                    let (part, pose) = place(&parts, index)?;
                    Some(parts.spawn(&mut commands, part, pose))
                }));
            }
            HostPacket::PieceFall { piece } => {
                let Some(index) = usize::try_from(*piece)
                    .ok()
                    .filter(|&index| index < platforms.0.len())
                else {
                    continue;
                };
                let platform = platforms.0.remove(index);
                if let Ok(pose) = bodies.get(platform) {
                    commands.entity(platform).try_insert(Sinking {
                        left: SINK_SECONDS,
                        pose: *pose,
                    });
                    cues.write(MapCue::PlatformCracks {
                        place: pose.translation,
                    });
                }
            }
            _ => {}
        }
    }
}

/// More platforms than any lobby needs.
const MOST: usize = 1000;

pub(in super::super) fn sink(
    mut commands: Commands,
    time: Res<Time>,
    mut platforms: Query<(Entity, &mut Sinking, MovingBody)>,
    mut cues: MessageWriter<MapCue>,
) {
    let step = time.delta_secs();
    for (entity, mut platform, mut body) in &mut platforms {
        platform.left -= step;
        platform.pose.translation.y -= SINK_SPEED * step;
        body.put(&platform.pose);
        if platform.left <= 0.0 {
            commands.entity(entity).try_despawn();
            cues.write(MapCue::PlatformBroken {
                place: platform.pose.translation,
            });
        }
    }
}

/// Another map: the old platforms are gone with it.
pub(in super::super) fn forget(mut platforms: ResMut<Platforms>) {
    platforms.0.clear();
}
