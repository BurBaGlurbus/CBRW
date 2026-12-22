//! Stepping Stones (`GlassManager`, `GlassBreak`): of every two stones one breaks.

use super::super::level::{Away, PartKind, Parts, Piece, set_solid};
use super::super::map::{MapFacts, ZoneKind};
use super::super::others::OtherPlayer;
use super::super::own::Absent;
use super::super::{MapCue, Online, OnlineNews};
use crate::controller::FpsController;
use crate::net::client::News;
use crate::net::packet::HostPacket;
use crate::net::round::Effect;
use avian3d::prelude::*;
use bevy::prelude::*;

/// Where `BreakGlass` (`0x1087450`) lets the splinters fly from, seen from the stone.
const SPLINTERS: Vec3 = Vec3::new(-1.0, 0.0, -1.0);

/// A stone that carries players.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Solid;

/// The host names the stones that hold by their place in the list, and broken ones by their
/// number as an object.
#[allow(clippy::type_complexity)]
pub(in super::super) fn follow(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    parts: Res<Parts>,
    children: Query<&Children>,
    colliders: Query<(), With<Collider>>,
    whole: Query<(), (With<Piece>, Without<Solid>, Without<Away>)>,
    mut cues: MessageWriter<MapCue>,
) {
    for OnlineNews(item) in news.read() {
        match item {
            News::Round(Effect::Mode(HostPacket::GlassPieces { pieces })) => {
                for (number, part) in parts.iter() {
                    let PartKind::Pane { index, .. } = part.kind else {
                        continue;
                    };
                    let Some(stone) = parts.entity(number) else {
                        continue;
                    };
                    if index.is_some_and(|index| pieces.contains(&index)) {
                        commands.entity(stone).try_insert(Solid);
                        if let Ok(children) = children.get(stone) {
                            set_solid(&mut commands, children, &colliders, true);
                        }
                    }
                }
            }
            News::Round(Effect::Interacted { object, .. }) => {
                let broken = parts.iter().find(|(_, part)| {
                    matches!(part.kind, PartKind::Pane { id: Some(id), .. } if id == *object)
                });
                if let Some((number, part)) = broken
                    && let Some(stone) = parts.entity(number)
                    && whole.contains(stone)
                {
                    break_stone(&mut commands, stone, part.position, &mut cues);
                }
            }
            _ => {}
        }
    }
}

fn break_stone(
    commands: &mut Commands,
    stone: Entity,
    position: Vec3,
    cues: &mut MessageWriter<MapCue>,
) {
    commands.entity(stone).try_insert(Away);
    cues.write(MapCue::StoneBroken {
        place: position + SPLINTERS,
    });
}

/// A false stone breaks under the first player who touches it (`GlassBreak.OnTriggerEnter`
/// `0x1084010`). Only this player's own steps are told to the host; everybody else tells
/// theirs.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(in super::super) fn step(
    mut commands: Commands,
    mut online: ResMut<Online>,
    facts: Res<MapFacts>,
    parts: Res<Parts>,
    whole: Query<&Transform, (With<Piece>, Without<Solid>, Without<Away>)>,
    own: Query<&Position, (With<FpsController>, Without<Absent>)>,
    others: Query<&Position, (With<OtherPlayer>, Without<ColliderDisabled>)>,
    mut cues: MessageWriter<MapCue>,
) {
    for zone in facts
        .zones
        .iter()
        .filter(|zone| zone.kind == ZoneKind::Pane)
    {
        let Some(part) = zone.part else {
            continue;
        };
        let Some(PartKind::Pane { id, .. }) = parts.kind(part) else {
            continue;
        };
        let Some(stone) = parts.entity(part) else {
            continue;
        };
        let Ok(pose) = whole.get(stone) else {
            continue;
        };
        let touches = |place: &Position| zone.shape.touches_player(pose, place.0);
        let by_me = own.iter().any(touches);
        if !by_me && !others.iter().any(touches) {
            continue;
        }
        break_stone(&mut commands, stone, pose.translation, &mut cues);
        if let Some(object) = id.filter(|_| by_me) {
            online.act(|client, link| client.interact(link, object));
        }
    }
}
