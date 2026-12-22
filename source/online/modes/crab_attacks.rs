//! What the crab of Crab Fight does to the players: blasts, a shock wave, fire balls and
//! spikes. They look the same on every computer, and each one judges its own player.

use super::super::hazards::report;
use super::super::level::OfMap;
use super::super::map::{BODY_HALF_HEIGHT, BODY_RADIUS, Contact, MapWorld, Path, Volume};
use super::super::own::Absent;
use super::super::{MapCue, Online};
use super::crab::CrabCue;
use crate::controller::{FpsCamera, FpsController, push_player, shake_from_afar};
use crate::net::convert::look_along;
use crate::shake::ShakePreset;
use avian3d::prelude::*;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use std::sync::LazyLock;

/// A `CrabFightCrabAttackHitbox` with its `CrabFightCrabAttackShake`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Blow {
    /// Full strength up to this distance, and none from the other one on.
    full: f32,
    none: f32,
    /// How long it can hit somebody.
    seconds: f32,
    push: f32,
    lift: f32,
    damage: f32,
    /// Cameras within this distance shake.
    pub(super) quake: f32,
}

/// The crab lands or strikes with its claw.
pub(super) const LANDING: Blow = Blow {
    full: 11.0,
    none: 30.0,
    seconds: 0.2,
    push: 45.0,
    lift: 25.0,
    damage: 35.0,
    quake: 50.0,
};
/// It digs its claw into the ground.
pub(super) const SPIKES_START: Blow = Blow {
    full: 8.0,
    none: 13.0,
    quake: 30.0,
    ..LANDING
};
const BALL: Blow = Blow {
    full: 3.5,
    none: 4.0,
    seconds: 0.15,
    push: 30.0,
    lift: 15.0,
    damage: 45.0,
    quake: 15.0,
};
/// `CrabFightCrabSpikeAttackDamage`, a box instead of a ball.
const SPIKES: Blow = Blow {
    full: f32::INFINITY,
    none: 0.0,
    seconds: 0.2,
    push: 10.0,
    lift: 40.0,
    damage: 40.0,
    quake: 40.0,
};
static SPIKES_SHAPE: LazyLock<Volume> = LazyLock::new(|| {
    Volume::block(
        Vec3::Y * 20.16,
        Quat::IDENTITY,
        Vec3::new(8.04, 41.33, 7.63),
    )
});

/// `CrabFightCrabBallAttackFalling`: metres per second straight down.
const BALL_SPEED: f32 = 90.0;
const BALL_RADIUS: f32 = 1.75;
const BALL_LIFE: f32 = 10.0;
/// Its mark is looked for this far below.
const BALL_SIGHT: f32 = 5000.0;
/// The middle of its blast, seen along the normal of what it hit.
const BALL_BLAST: Vec3 = Vec3::new(1.25, -0.58, 0.0);
/// Metres from one side of the marks on the ground to the other.
const BALL_MARK: f32 = 7.0;
const SPIKES_MARK: f32 = 9.0;
/// Seconds from the mark to the spikes.
const SPIKES_WARNING: f32 = 1.0;
/// `CrabFightCrabAttackWarning` looks for the ground from above.
const MARK_RISE: f32 = 10.0;
const MARK_FALL: f32 = 50.0;
/// Share of the missing size per second, and degrees per second.
const MARK_GROWTH: f32 = 7.0;
const MARK_TURN: f32 = 100.0;

/// `CrabFightCrabShockwaveAttack`: sizes per second, the size at the start, the width from
/// which on the ring becomes lower, and the height at which it is gone.
const RING_GROWTH: f32 = 4.0;
const RING_START: f32 = 0.1;
const RING_PEAK: f32 = 5.5;
const RING_END: f32 = 0.1;
/// The body of a ring of size 1: from the inner to the outer radius, and its edges below and
/// above the middle.
const RING_INSIDE: f32 = 9.0;
const RING_OUTSIDE: f32 = 10.0;
const RING_BOTTOM: f32 = -0.613;
const RING_TOP: f32 = 0.253;
/// Its `BouncePlayer`. It throws away from a place below the middle.
const RING_THROWER: Vec3 = Vec3::new(0.0, -0.18, 0.0);
const RING_PUSH: f32 = 30.0;
const RING_LIFT: f32 = 20.0;
const RING_DAMAGE: i32 = 35;
const RING_REST: f32 = 0.5;

type OwnBody<'a> = (&'a Position, &'a mut LinearVelocity, &'a mut FpsController);

/// Shakes the camera, less and less with the distance.
#[derive(SystemParam)]
pub(in super::super) struct Quake<'w, 's> {
    cameras: Query<'w, 's, (&'static FpsCamera, &'static Transform)>,
    players: Query<'w, 's, &'static mut FpsController>,
}

impl Quake<'_, '_> {
    pub(super) fn shake(&mut self, place: Vec3, reach: f32) {
        for (camera, eyes) in &self.cameras {
            if let Ok(mut player) = self.players.get_mut(camera.player) {
                let distance = eyes.translation.distance(place);
                shake_from_afar(&mut player, ShakePreset::HEAVY, distance, reach);
            }
        }
    }
}

/// Throws this player once, if it is there for a moment.
#[derive(Component, Debug, Clone)]
#[require(OfMap)]
pub(in super::super) struct Blast {
    blow: Blow,
    middle: Vec3,
    shape: Volume,
    left: f32,
}

impl Blast {
    pub(super) fn new(blow: Blow, middle: Vec3) -> Self {
        Self {
            shape: Volume::ball(Vec3::ZERO, blow.none),
            left: blow.seconds,
            blow,
            middle,
        }
    }

    fn of_spikes(place: Vec3) -> Self {
        Self {
            shape: SPIKES_SHAPE.clone(),
            left: SPIKES.seconds,
            blow: SPIKES,
            middle: place,
        }
    }

    /// The speed and the damage for a player at this place, if the blast reaches there.
    fn meets(&self, player: Vec3) -> Option<(Vec3, i32)> {
        let place = Transform::from_translation(self.middle);
        if !self.shape.touches_player(&place, player) {
            return None;
        }
        let distance = player.distance(self.middle);
        // Below zero for somebody whom it touches only with its outermost edge, as in the
        // original, so that it pulls a little.
        let strength = if distance > self.blow.full {
            (self.blow.none - distance) / (self.blow.none - self.blow.full)
        } else {
            1.0
        };
        let away = (player + Vec3::Y - self.middle).normalize_or_zero();
        let push = (away * self.blow.push + Vec3::Y * self.blow.lift) * strength;
        Some((push, (self.blow.damage * strength).floor() as i32))
    }
}

/// `CrabFightCrabAttackHitbox.OnTriggerEnter` and
/// `CrabFightCrabSpikeAttackDamage.OnTriggerEnter`.
pub(in super::super) fn strike(
    mut commands: Commands,
    time: Res<Time>,
    mut online: ResMut<Online>,
    mut blasts: Query<(Entity, &mut Blast)>,
    mut players: Query<OwnBody, Without<Absent>>,
) {
    for (entity, mut blast) in &mut blasts {
        let mut is_over = blast.left <= 0.0;
        blast.left -= time.delta_secs();
        for (position, mut velocity, mut controller) in &mut players {
            if is_over {
                break;
            }
            if let Some((push, damage)) = blast.meets(position.0) {
                push_player(&mut velocity, &mut controller, push);
                report(&mut online, vec![(damage, false)]);
                is_over = true;
            }
        }
        if is_over {
            commands.entity(entity).try_despawn();
        }
    }
}

/// Shows on the ground where something is about to strike. Its scale is its width.
#[derive(Component, Debug, Clone, Copy)]
#[require(OfMap, Transform, Visibility)]
pub struct Mark {
    size: f32,
    left: f32,
    brings_spikes: bool,
}

/// A ball of fire on its way down.
#[derive(Component, Debug, Clone, Copy)]
#[require(OfMap, Transform, Visibility, TransformInterpolation)]
pub struct FireBall {
    left: f32,
}

/// The shock wave of a landing. Its transform stretches a ring of size 1.
#[derive(Component, Debug, Clone, Copy)]
#[require(OfMap, Transform, Visibility, TransformInterpolation)]
pub struct Ring {
    /// Whether it touched this player in the last step.
    touches: bool,
    /// It cannot throw anybody for so many seconds.
    rests: f32,
}

/// Nothing to be seen yet. (A size of exactly zero would have no direction any more.)
fn unseen(place: Vec3) -> Transform {
    Transform::from_translation(place).with_scale(Vec3::splat(1e-3))
}

fn straight_down(from: Vec3, length: f32) -> Path {
    Path {
        from,
        direction: Dir3::NEG_Y,
        length,
        thickness: 0.0,
        is_body: false,
    }
}

/// A fire ball starts, with a mark where it will hit (`CrabFightCrabBallAttackFalling.Start`).
pub(super) fn burn_ground(commands: &mut Commands, world: &MapWorld, from: Vec3) -> Entity {
    let ball = commands.spawn((
        Name::new("Fire ball"),
        FireBall { left: BALL_LIFE },
        Transform::from_translation(from),
    ));
    let ball = ball.id();
    if let Some(hit) = world.stop(straight_down(from, BALL_SIGHT)) {
        let place = from - Vec3::Y * hit.distance;
        let mark = Mark {
            size: BALL_MARK,
            left: hit.distance / BALL_SPEED,
            brings_spikes: false,
        };
        commands.spawn((mark, unseen(on_ground(world, place))));
    }
    ball
}

/// Spikes will come out of the ground (`CrabFightCrabSpikeAttack`).
pub(super) fn call_spikes(commands: &mut Commands, world: &MapWorld, place: Vec3) {
    let mark = Mark {
        size: SPIKES_MARK,
        left: SPIKES_WARNING,
        brings_spikes: true,
    };
    commands.spawn((mark, unseen(on_ground(world, place))));
}

/// `CrabFightCrabAttackWarning.SetWarning`. A mark also lies on the ground when the crab
/// stands above it, and the spikes hit whoever hides there.
fn on_ground(world: &MapWorld, place: Vec3) -> Vec3 {
    let sight = straight_down(place + Vec3::Y * MARK_RISE, MARK_FALL);
    let ground = world.ground(sight);
    ground.map_or(place, |hit| sight.from - Vec3::Y * hit.distance)
}

/// One frame of the marks on the ground.
pub(in super::super) fn show_marks(
    mut commands: Commands,
    time: Res<Time>,
    mut marks: Query<(Entity, &mut Mark, &mut Transform), Without<FpsCamera>>,
    mut quake: Quake,
    mut cues: MessageWriter<CrabCue>,
) {
    let seconds = time.delta_secs();
    for (entity, mut mark, mut transform) in &mut marks {
        let share = (MARK_GROWTH * seconds).clamp(0.0, 1.0);
        transform.scale = transform.scale.lerp(Vec3::splat(mark.size), share);
        transform.rotate_y((MARK_TURN * seconds).to_radians());
        mark.left -= seconds;
        if mark.left > 0.0 {
            continue;
        }
        commands.entity(entity).try_despawn();
        if mark.brings_spikes {
            let place = transform.translation;
            commands.spawn(Blast::of_spikes(place));
            quake.shake(place, SPIKES.quake);
            cues.write(CrabCue::SpikesRise { place });
        }
    }
}

/// One physics step of the fire balls (`CrabBallAttackLandingFx.OnCollisionEnter`).
pub(in super::super) fn fall(
    mut commands: Commands,
    time: Res<Time>,
    world: MapWorld,
    mut balls: Query<(Entity, &mut FireBall, &mut Transform), Without<FpsCamera>>,
    mut quake: Quake,
    mut cues: MessageWriter<CrabCue>,
) {
    let seconds = time.delta_secs();
    for (entity, mut ball, mut transform) in &mut balls {
        ball.left -= seconds;
        let way = Path {
            thickness: BALL_RADIUS,
            is_body: true,
            ..straight_down(transform.translation, BALL_SPEED * seconds)
        };
        let hit = world.stop(way);
        transform.translation.y -= hit.map_or(way.length, |hit| hit.distance);
        if let Some(hit) = hit {
            let place = transform.translation;
            commands.spawn(ball_blast(place, hit, world.is_ground(hit.entity)));
            quake.shake(place, BALL.quake);
            cues.write(CrabCue::BallBursts {
                place,
                normal: hit.normal,
            });
        }
        if hit.is_some() || ball.left <= 0.0 {
            commands.entity(entity).try_despawn();
        }
    }
}

/// Whoever is near when a ball hits a player, the crab or a dead body feels all of it.
fn ball_blast(place: Vec3, hit: Contact, on_ground: bool) -> Blast {
    let mut blast = Blast::new(BALL, place + look_along(hit.normal) * BALL_BLAST);
    if !on_ground {
        blast.blow.full = f32::INFINITY;
    }
    blast
}

impl Ring {
    pub(super) fn new(middle: Vec3) -> (Self, Transform) {
        let ring = Self {
            touches: false,
            rests: 0.0,
        };
        let start = Transform::from_translation(middle).with_scale(Vec3::splat(RING_START));
        (ring, start)
    }
}

/// `CrabFightCrabShockwaveAttack.Update`. Returns whether the ring is gone.
fn grow(size: &mut Vec3, seconds: f32) -> bool {
    *size += RING_GROWTH * seconds;
    if size.x > RING_PEAK {
        size.y -= 2.0 * RING_GROWTH * seconds;
    }
    size.y < RING_END
}

/// Whether a ring touches a player at this place.
fn ring_touches(ring: &Transform, player: Vec3) -> bool {
    let offset = player - ring.translation;
    let distance = offset.xz().length();
    let is_beside = distance + BODY_RADIUS < RING_INSIDE * ring.scale.x
        || distance - BODY_RADIUS > RING_OUTSIDE * ring.scale.x;
    let is_past = offset.y - BODY_HALF_HEIGHT > RING_TOP * ring.scale.y
        || offset.y + BODY_HALF_HEIGHT < RING_BOTTOM * ring.scale.y;
    !is_beside && !is_past
}

/// The shock waves spread and throw whoever does not jump over them.
pub(in super::super) fn spread(
    mut commands: Commands,
    time: Res<Time>,
    mut online: ResMut<Online>,
    mut rings: Query<(Entity, &mut Ring, &mut Transform)>,
    mut players: Query<OwnBody, Without<Absent>>,
    mut cues: MessageWriter<MapCue>,
) {
    let seconds = time.delta_secs();
    for (entity, mut ring, mut transform) in &mut rings {
        ring.rests -= seconds;
        if grow(&mut transform.scale, seconds) {
            commands.entity(entity).try_despawn();
            continue;
        }
        let mut touches = false;
        for (position, mut velocity, mut controller) in &mut players {
            touches = ring_touches(&transform, position.0);
            if !touches || ring.touches || ring.rests > 0.0 {
                continue;
            }
            ring.rests = RING_REST;
            let thrower = transform.transform_point(RING_THROWER);
            let away = (position.0 - thrower).normalize_or_zero();
            velocity.y = 0.0;
            let push = away * RING_PUSH + Vec3::Y * RING_LIFT;
            push_player(&mut velocity, &mut controller, push);
            cues.write(MapCue::Bounced { place: position.0 });
            report(&mut online, vec![(RING_DAMAGE, false)]);
        }
        ring.touches = touches;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blast_loses_its_strength_with_the_distance() {
        let blast = Blast::new(LANDING, Vec3::ZERO);
        // One metre above the player's middle is 45 degrees up from the blast.
        let (push, damage) = blast.meets(Vec3::X).unwrap();
        let expected = Vec3::new(1.0, 1.0, 0.0).normalize() * 45.0 + Vec3::Y * 25.0;
        assert!((push - expected).length() < 1e-3, "{push}");
        assert_eq!(damage, 35);
        // Half of the way from full strength to none.
        let (push, damage) = blast.meets(Vec3::X * 20.5).unwrap();
        let expected = Vec3::new(20.5, 1.0, 0.0).normalize() * 22.5 + Vec3::Y * 12.5;
        assert!((push - expected).length() < 1e-3, "{push}");
        assert_eq!(damage, 17);
        // The outermost edge pulls a little and does not hurt.
        let (push, damage) = blast.meets(Vec3::X * 30.5).unwrap();
        assert!(push.x < 0.0 && damage < 1, "{push} {damage}");
        assert_eq!(blast.meets(Vec3::X * 30.7), None);
    }

    #[test]
    fn a_ball_that_hits_somebody_has_no_mercy() {
        let hit = Contact {
            entity: Entity::PLACEHOLDER,
            distance: 0.0,
            normal: Vec3::Y,
        };
        let far = Vec3::new(1.25, 0.0, 3.0);
        let on_ground = ball_blast(Vec3::ZERO, hit, true);
        assert!((on_ground.middle - Vec3::new(1.25, 0.0, -0.58)).length() < 1e-3);
        assert_eq!(on_ground.meets(far).unwrap().1, 37);
        assert_eq!(ball_blast(Vec3::ZERO, hit, false).meets(far).unwrap().1, 45);
    }

    #[test]
    fn spikes_throw_whoever_stands_above_them() {
        let spikes = Blast::of_spikes(Vec3::ZERO);
        let (push, damage) = spikes.meets(Vec3::Y * 10.0).unwrap();
        assert_eq!(push, Vec3::Y * 50.0);
        assert_eq!(damage, 40);
        assert!(
            spikes
                .meets(Vec3::new(4.5, BODY_HALF_HEIGHT, 0.0))
                .is_some()
        );
        assert_eq!(spikes.meets(Vec3::new(4.7, BODY_HALF_HEIGHT, 0.0)), None);
    }

    #[test]
    fn a_ring_spreads_and_vanishes() {
        let mut size = Vec3::splat(RING_START);
        let mut seconds = 0.0_f32;
        let mut highest = 0.0_f32;
        while !grow(&mut size, 0.02) {
            seconds += 0.02;
            highest = highest.max(size.y);
        }
        assert!((seconds - 2.7).abs() < 0.05, "{seconds}");
        assert!((highest - RING_PEAK).abs() < 0.1, "{highest}");
        assert!((size.x - 10.9).abs() < 0.2, "{size}");
    }

    #[test]
    fn a_ring_passes_below_whoever_jumps() {
        let ring = Transform::from_scale(Vec3::splat(3.0));
        let standing = Vec3::new(28.0, BODY_HALF_HEIGHT - 1.0, 0.0);
        assert!(ring_touches(&ring, standing));
        assert!(ring_touches(&ring, standing + Vec3::X * 2.5));
        assert!(!ring_touches(&ring, standing + Vec3::X * 2.7));
        assert!(!ring_touches(&ring, standing - Vec3::X * 1.7));
        let above = RING_TOP * 3.0 + BODY_HALF_HEIGHT + 0.01;
        assert!(!ring_touches(&ring, standing.with_y(above)));
    }
}
