//! What moves by itself follows one clock (`ServerClock`), so it is at the same place on
//! every computer without a packet: sliding blocks, spinning booms and rising lava.

use super::level::{Part, PartKind, Parts};
use super::{MapCue, Online};
use crate::net::convert::rotation;
use crate::net::packet::ModeState;
use crate::net::tables::ModeKind;
use avian3d::prelude::*;
use bevy::ecs::query::QueryData;
use bevy::prelude::*;

/// The clock of the round runs with the pictures, this one with the physics. The host sets
/// the former right every few seconds; from this difference on the latter follows at once.
const DRIFT: f32 = 0.05;
/// A body that is farther than this from its place is put there instead of moved, so that it
/// does not hurl players away: after a correction of the clock, or for late guests.
const LONGEST_STEP: f32 = 1.0;
const WIDEST_TURN: f32 = 0.8;
/// `MoveLava.sirenOffset`: seconds from the siren to the lava.
const SIREN_LEAD: f32 = 3.0;

/// The time of everything that moves by itself.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct LevelClock {
    /// Seconds since the round began.
    pub now: f32,
    /// Nothing turns before the round.
    is_turning: bool,
    /// The lava of the Race stays low where nobody races.
    is_race: bool,
}

/// Without a lobby everything moves as in Practice.
pub(super) fn tick(
    time: Res<Time>,
    parts: Res<Parts>,
    online: Option<Res<Online>>,
    mut clock: ResMut<LevelClock>,
) {
    let step = time.delta_secs();
    let Some(online) = online else {
        let before = if parts.is_changed() { 0.0 } else { clock.now };
        *clock = LevelClock {
            now: before + step,
            is_turning: true,
            is_race: false,
        };
        return;
    };
    let Some(round) = online.round() else {
        *clock = LevelClock::default();
        return;
    };
    let is_practice = round.mode.kind == ModeKind::Practice;
    let is_running = is_practice || round.phase() != ModeState::Freeze;
    let next = clock.now + if is_running { step } else { 0.0 };
    let is_right = (next - round.clock()).abs() <= DRIFT;
    *clock = LevelClock {
        now: if is_right { next } else { round.clock() },
        is_turning: is_running,
        is_race: !is_practice,
    };
}

/// Runs up and down between 0 and 1, once in two seconds (`Mathf.PingPong`).
fn ping_pong(time: f32) -> f32 {
    1.0 - (time.rem_euclid(2.0) - 1.0).abs()
}

/// Unity turns around z, then x, then y. Angles in degrees.
fn from_euler(angles: Vec3) -> Quat {
    let [x, y, z] = angles.to_array().map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, y, x, z)
}

fn to_euler(turn: Quat) -> Vec3 {
    let (y, x, z) = turn.to_euler(EulerRot::YXZ);
    Vec3::new(x, y, z).map(f32::to_degrees)
}

impl Part {
    /// Where the part is at this time, if the clock moves it.
    fn at(&self, clock: &LevelClock) -> Option<Transform> {
        let mut pose = self.pose();
        match self.kind {
            // `MovingObject.FixedUpdate` `0x103DDA0`.
            PartKind::Slide {
                offset,
                speed,
                phase,
            } => pose.translation += offset * ping_pong(speed * clock.now + phase),
            // `RotationObject.FixedUpdate` `0x1137E40`.
            PartKind::Turn { axis, speed, phase } if clock.is_turning => {
                let angles = to_euler(rotation(self.rotation)) + axis * (speed * clock.now + phase);
                pose.rotation = rotation(from_euler(angles));
            }
            // `RisingLava.Update` `0x1475DC0`.
            PartKind::RisingLava { height, seconds } if clock.is_race => {
                pose.translation.y += height * (clock.now / seconds).clamp(0.0, 1.0);
            }
            PartKind::PulsingLava {
                height,
                low,
                high,
                moving,
            } => pose.translation.y += height * pulse(clock.now, low, high, moving),
            _ => return None,
        }
        Some(pose)
    }

    /// The surface of lava that burns.
    pub(super) fn lava_surface(&self, clock: &LevelClock) -> Option<f32> {
        match self.kind {
            PartKind::RisingLava { .. } | PartKind::PulsingLava { .. } => {
                Some(self.at(clock).unwrap_or(self.pose()).translation.y)
            }
            _ => None,
        }
    }
}

/// How far the lava of Lanky Lava has risen, from 0 to 1 (`MoveLava.FixedUpdate` `0x9A8450`).
fn pulse(now: f32, low: f32, high: f32, moving: f32) -> f32 {
    // The clock can be a little below zero, and then the lava has not moved yet.
    let time = now % (low + high + 2.0 * moving);
    let rise = (time - low) / moving;
    let fall = (time - low - moving - high) / moving;
    rise.clamp(0.0, 1.0) - fall.clamp(0.0, 1.0)
}

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct MovingBody {
    position: &'static mut Position,
    rotation: &'static mut Rotation,
    velocity: &'static mut LinearVelocity,
    spin: &'static mut AngularVelocity,
}

impl MovingBodyItem<'_, '_> {
    /// Lets the next physics step bring the body to a place, so that whoever stands in its
    /// way feels its speed (`Rigidbody.MovePosition` and `MoveRotation`).
    pub(super) fn move_to(&mut self, goal: &Transform, step: f32) {
        self.drive(goal, step);
        let is_near = self.velocity.length() * step <= LONGEST_STEP
            && self.spin.length() * step <= WIDEST_TURN;
        // A body that has lost its numbers is not near either.
        if !is_near {
            self.put(goal);
        }
    }

    /// The same for things that are allowed to be fast.
    pub(super) fn drive(&mut self, goal: &Transform, step: f32) {
        let turn = goal.rotation * self.rotation.0.inverse();
        let turn = if turn.w < 0.0 { -turn } else { turn };
        self.velocity.0 = (goal.translation - self.position.0) / step;
        self.spin.0 = turn.to_scaled_axis() / step;
    }

    pub(super) fn pose(&self) -> Transform {
        Transform::from_translation(self.position.0).with_rotation(self.rotation.0)
    }

    /// Puts the body somewhere without a speed (`Transform.position`).
    pub(super) fn put(&mut self, goal: &Transform) {
        self.position.0 = goal.translation;
        self.rotation.0 = goal.rotation;
        self.velocity.0 = Vec3::ZERO;
        self.spin.0 = Vec3::ZERO;
    }
}

/// One physics step of everything that the clock moves.
pub(super) fn move_parts(
    time: Res<Time>,
    clock: Res<LevelClock>,
    parts: Res<Parts>,
    mut bodies: Query<MovingBody>,
    mut pictures: Query<&mut Transform, Without<RigidBody>>,
) {
    for (index, part) in parts.iter() {
        let (Some(entity), Some(goal)) = (parts.entity(index), part.at(&clock)) else {
            continue;
        };
        if let Ok(mut body) = bodies.get_mut(entity) {
            body.move_to(&goal, time.delta_secs());
        } else if let Ok(mut picture) = pictures.get_mut(entity) {
            picture.set_if_neq(goal);
        }
    }
}

/// The siren of Lanky Lava warns before the lava rises, until it falls again.
pub(super) fn sound_siren(
    clock: Res<LevelClock>,
    parts: Res<Parts>,
    mut sounding: Local<bool>,
    mut cues: MessageWriter<MapCue>,
) {
    let on = parts.iter().any(|(_, part)| match part.kind {
        PartKind::PulsingLava {
            low, high, moving, ..
        } => {
            let time = clock.now.rem_euclid(low + high + 2.0 * moving);
            time > low - SIREN_LEAD && time < low + moving + high
        }
        _ => false,
    });
    if on != *sounding {
        *sounding = on;
        cues.write(MapCue::Siren { on });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(now: f32) -> LevelClock {
        LevelClock {
            now,
            is_turning: true,
            is_race: true,
        }
    }

    fn part(kind: PartKind) -> Part {
        Part {
            position: Vec3::new(1.0, -15.0, 3.0),
            rotation: Quat::IDENTITY,
            kind,
        }
    }

    #[test]
    fn blocks_slide_there_and_back() {
        let block = part(PartKind::Slide {
            offset: Vec3::X * 8.0,
            speed: 0.5,
            phase: 0.0,
        });
        let places = [0.0, 1.0, 2.0, 3.0, 4.0].map(|now| block.at(&clock(now)).unwrap());
        assert_eq!(
            places.map(|pose| pose.translation.x),
            [1.0, 5.0, 9.0, 5.0, 1.0]
        );
    }

    /// Mirroring z turns a rotation around z into the opposite direction.
    #[test]
    fn booms_turn_around_their_axis() {
        let boom = part(PartKind::Turn {
            axis: Vec3::Z,
            speed: 90.0,
            phase: 0.0,
        });
        let turned = boom.at(&clock(1.0)).unwrap().rotation * Vec3::X;
        assert!(turned.distance(Vec3::NEG_Y) < 1e-5 || turned.distance(Vec3::Y) < 1e-5);
        let unity = from_euler(Vec3::Z * 90.0) * Vec3::X;
        assert!(crate::net::convert::vector(unity).distance(turned) < 1e-5);
        let frozen = LevelClock {
            is_turning: false,
            ..clock(1.0)
        };
        assert_eq!(boom.at(&frozen), None);
    }

    #[test]
    fn lava_rises_in_time() {
        let race = part(PartKind::RisingLava {
            height: 52.0,
            seconds: 90.0,
        });
        let heights = [0.0, 45.0, 90.0, 500.0].map(|now| race.lava_surface(&clock(now)).unwrap());
        assert_eq!(heights, [-15.0, 11.0, 37.0, 37.0]);
        let lanky: Vec<f32> = [5.0, 22.0, 24.0, 31.0, 34.0, 36.0, 58.0]
            .map(|now| pulse(now, 20.0, 8.0, 4.0))
            .to_vec();
        assert_eq!(lanky, [0.0, 0.5, 1.0, 1.0, 0.5, 0.0, 0.5]);
        assert_eq!(pulse(-0.2, 20.0, 8.0, 4.0), 0.0);
    }
}
