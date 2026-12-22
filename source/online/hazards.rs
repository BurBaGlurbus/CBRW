//! What a map does to a player who touches it: throwing them back, burning them or running
//! them over. Everybody's game does this for its own player only and tells the host.

use super::combat::Crab;
use super::level::{Away, Bounce, Deadly, Part, Parts, Piece};
use super::map::{BODY_HALF_HEIGHT, MapFacts, ZoneKind};
use super::motion::LevelClock;
use super::own::Absent;
use super::{MapCue, Online, OnlineNews};
use crate::controller::{FpsController, push_player};
use crate::net::packet::ModeState;
use crate::net::round::Round;
use crate::net::tables::ModeKind;
use avian3d::prelude::*;
use bevy::prelude::*;
use std::collections::HashMap;

/// `ScrollingGroundCollider.OnCollisionEnter` `0x14CC940`.
const RUN_OVER_DAMAGE: i32 = 99_999;
/// `JumpPad.cooldown` and the pause of `StageForceField`.
const JUMP_PAD_REST: f32 = 0.25;
const STAGE_REST: f32 = 0.5;
/// `LavaDamage`: damage, and seconds until the next.
const LAVA_DAMAGE: i32 = 12;
const LAVA_PERIOD: f32 = 0.5;

/// A zone of the map: its number, and the piece that carries it if there is one.
type PlacedZone = (usize, Option<Entity>);

/// Things that need a pause before they can throw somebody again, and until when.
#[derive(Resource, Debug, Default)]
pub(super) struct Resting {
    zones: HashMap<PlacedZone, f64>,
    bodies: HashMap<Entity, f64>,
}

/// What the colliders of moving things hang on.
type Carrier = Or<(With<Piece>, With<Crab>)>;

type OwnBody<'a> = (
    Entity,
    &'a Position,
    &'a mut LinearVelocity,
    &'a mut FpsController,
);

/// Whether the round has begun, or never will. Alone in a map everything works.
fn is_on(round: Option<&Round>, in_practice: bool) -> bool {
    round.is_none_or(|round| {
        round.phase() != ModeState::Freeze || (in_practice && round.mode.kind == ModeKind::Practice)
    })
}

impl Bounce {
    /// The speed that a player gets. `away` points from the thing to the player.
    fn throw(&self, away: Vec3) -> Vec3 {
        away * self.push + Vec3::Y * self.lift
    }

    fn away_from_middle(&self, thing: &Transform, player: Vec3) -> Option<Vec3> {
        let middle = thing.transform_point(self.middle?);
        Some((player - middle).normalize_or_zero())
    }
}

/// `BouncePlayer.OnCollisionEnter` `0x15A5970` and the ground below the train.
#[allow(clippy::too_many_arguments)]
pub(super) fn touch_bodies(
    time: Res<Time>,
    mut online: Option<ResMut<Online>>,
    collisions: Collisions,
    things: Query<(Option<&Bounce>, Has<Deadly>, Option<&ColliderOf>)>,
    poses: Query<&Transform, Carrier>,
    mut resting: ResMut<Resting>,
    mut touched: Local<Vec<Entity>>,
    mut players: Query<OwnBody, Without<Absent>>,
    mut cues: MessageWriter<MapCue>,
) {
    let now = time.elapsed_secs_f64();
    let round = online.as_deref().and_then(Online::round);
    let (bounces, kills) = (is_on(round, true), is_on(round, false));
    let mut still_touched = Vec::new();
    let mut hurts = Vec::new();
    for (player, position, mut velocity, mut controller) in &mut players {
        if controller.noclip {
            continue;
        }
        for pair in collisions.collisions_with(player) {
            if !pair.is_touching() || pair.manifolds.is_empty() {
                continue;
            }
            let is_first = pair.collider1 == player;
            let thing = if is_first {
                pair.collider2
            } else {
                pair.collider1
            };
            let Ok((bounce, is_deadly, body)) = things.get(thing) else {
                continue;
            };
            if bounce.is_none() && !is_deadly {
                continue;
            }
            still_touched.push(thing);
            if touched.contains(&thing) {
                continue;
            }
            if is_deadly && kills {
                hurts.push((RUN_OVER_DAMAGE, true));
            }
            let is_resting = resting.bodies.get(&thing).is_some_and(|&until| now < until);
            if let Some(bounce) = bounce.filter(|_| bounces && !is_resting) {
                resting.bodies.insert(thing, now + f64::from(bounce.rest));
                let flip = if is_first { -1.0 } else { 1.0 };
                let carrier = body.and_then(|body| poses.get(body.body).ok());
                let away = bounce
                    .away_from_middle(carrier.unwrap_or(&Transform::IDENTITY), position.0)
                    .unwrap_or(pair.manifolds[0].normal * flip);
                if bounce.stops_fall {
                    velocity.y = 0.0;
                }
                push_player(&mut velocity, &mut controller, bounce.throw(away));
                cues.write(MapCue::Bounced { place: position.0 });
                hurts.push((bounce.damage, false));
            }
        }
    }
    *touched = still_touched;
    if let Some(online) = &mut online {
        report(online, hurts);
    }
}

/// `BouncePlayer.OnTriggerEnter` `0x15A5F90`, `JumpPad.OnTriggerStay` `0xD4FA10` and
/// `StageForceField.OnTriggerStay` `0x1480E20`.
#[allow(clippy::too_many_arguments)]
pub(super) fn touch_zones(
    time: Res<Time>,
    mut online: Option<ResMut<Online>>,
    facts: Res<MapFacts>,
    pieces: Query<(Entity, &Piece, &Transform), Without<Away>>,
    mut resting: ResMut<Resting>,
    mut inside: Local<Vec<PlacedZone>>,
    mut players: Query<OwnBody, Without<Absent>>,
    mut cues: MessageWriter<MapCue>,
) {
    let now = time.elapsed_secs_f64();
    let bounces = is_on(online.as_deref().and_then(Online::round), false);
    let mut still_inside = Vec::new();
    let mut hurts = Vec::new();
    for (_, position, mut velocity, mut controller) in &mut players {
        if controller.noclip {
            continue;
        }
        for (number, zone) in facts.zones.iter().enumerate() {
            let rest = match zone.kind {
                ZoneKind::Bounce(bounce) => bounce.rest,
                ZoneKind::JumpPad { .. } => JUMP_PAD_REST,
                ZoneKind::Stage { .. } => STAGE_REST,
                _ => continue,
            };
            let carriers: Vec<(Option<Entity>, Transform)> = match zone.part {
                None => vec![(None, Transform::IDENTITY)],
                Some(part) => pieces
                    .iter()
                    .filter(|(_, piece, _)| piece.0 == part)
                    .map(|(entity, _, pose)| (Some(entity), *pose))
                    .collect(),
            };
            for (carrier, pose) in carriers {
                if !zone.shape.touches_player(&pose, position.0) {
                    continue;
                }
                let place = (number, carrier);
                still_inside.push(place);
                if resting.zones.get(&place).is_some_and(|&until| now < until) {
                    continue;
                }
                let push = match zone.kind {
                    ZoneKind::Bounce(bounce) if bounces && !inside.contains(&place) => {
                        hurts.push((bounce.damage, false));
                        let away = bounce.away_from_middle(&pose, position.0);
                        bounce.throw(away.unwrap_or(bounce.direction))
                    }
                    ZoneKind::JumpPad { push } => {
                        velocity.y = velocity.y.max(0.0);
                        Vec3::Y * push
                    }
                    ZoneKind::Stage { push } => push,
                    _ => continue,
                };
                resting.zones.insert(place, now + f64::from(rest));
                push_player(&mut velocity, &mut controller, push);
                cues.write(MapCue::Bounced { place: position.0 });
            }
        }
    }
    *inside = still_inside;
    if let Some(online) = &mut online {
        report(online, hurts);
    }
}

/// Tells the host what has hurt this player: the damage, and whether it was the map itself.
pub(super) fn report(online: &mut Online, hurts: Vec<(i32, bool)>) {
    for (damage, by_world) in hurts.into_iter().filter(|&(damage, _)| damage > 0) {
        online.act(|client, link| {
            if by_world {
                client.hurt_by_world(link, damage)
            } else {
                client.hurt_by_thing(link, damage)
            }
        });
    }
}

/// `LavaDamage`: lava burns in every phase of a round, and nobody else hears of it.
pub(super) fn burn(
    time: Res<Time>,
    mut online: ResMut<Online>,
    parts: Res<Parts>,
    clock: Res<LevelClock>,
    mut rest: Local<f32>,
    players: Query<&Position, (With<FpsController>, Without<Absent>)>,
    (mut news, mut cues): (MessageWriter<OnlineNews>, MessageWriter<MapCue>),
) {
    *rest -= time.delta_secs();
    if *rest > 0.0 {
        return;
    }
    *rest = LAVA_PERIOD;
    let surface = |(_, part): (usize, &Part)| part.lava_surface(&clock);
    let Some(surface) = parts.iter().find_map(surface) else {
        return;
    };
    if players
        .iter()
        .any(|position| surface > position.y - BODY_HALF_HEIGHT)
    {
        let burnt = online.act(|client, link| client.burn(link, LAVA_DAMAGE));
        if !burnt.is_empty() {
            cues.write(MapCue::Burnt);
        }
        news.write_batch(burnt.into_iter().map(OnlineNews));
    }
}

/// Another map, other things.
pub(super) fn forget_rests(mut resting: ResMut<Resting>) {
    *resting = Resting::default();
}
