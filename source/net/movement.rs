//! When the original sends a player's own movement (`PlayerServerCommunication`) and how it
//! smooths everybody else's (`OnlinePlayerMovement`).
//!
//! Movement does not go through the host. Six loops, one for each distance class and for
//! position and view direction, send it straight to the other players: often to those nearby,
//! rarely to those far away.

use super::clock::Repeat;
use super::packet::{ClientPacket, PeerPacket, PlayerAnimation, PlayerId};
use bevy::math::{Quat, Vec3, Vec3Swizzles};
use std::collections::HashMap;

/// `mediumDistance` and `farDistance` of `PlayerServerCommunication..ctor` `0xD8D070`.
const MEDIUM_DISTANCE: f32 = 45.0;
const FAR_DISTANCE: f32 = 80.0;
/// `posThreshold`: smaller steps are not worth a message.
const POSITION_THRESHOLD: f32 = 0.1;
/// `rotThreshold` in degrees.
const ROTATION_THRESHOLD: f32 = 4.0;
/// With fewer living players everybody gets positions at the close rate.
const CROWD: usize = 10;

/// Seconds between two positions for close, medium and far players (`.cctor` `0xD8CF20`).
const POSITION_PERIODS: [f64; 3] = [1.0 / 10.0, 1.0 / 7.0, 1.0 / 4.0];
/// The same for view directions.
const ROTATION_PERIODS: [f64; 3] = [1.0 / 5.0, 1.0 / 2.0, 1.0];
/// `slowUpdateFrequency`: seconds between two looks at who is close.
const NEARNESS_PERIOD: f64 = 1.0;
/// `CrouchUpdate`.
const CROUCH_PERIOD: f64 = 0.25;
/// `ForceMovementUpdate`: one message to everybody this long after the start.
const FIRST_UPDATE: f64 = 1.0;

/// `PlayerServerCommunication.RenderDistance`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nearness {
    Close,
    Medium,
    Far,
}

const NEARNESS: [Nearness; 3] = [Nearness::Close, Nearness::Medium, Nearness::Far];

/// Another lobby member as the sender sees them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Whereabouts {
    /// Plays in this round, dead or alive.
    Playing(Vec3),
    /// Watches this round from here.
    Watching(Vec3),
    /// Still loading or not seen yet.
    Elsewhere,
}

impl Nearness {
    /// `UpdateDistancesList` `0xD8C920`. Only players count as far away.
    fn of(me: Vec3, other: Whereabouts) -> Self {
        match other {
            Whereabouts::Playing(at) | Whereabouts::Watching(at)
                if me.distance(at) <= MEDIUM_DISTANCE =>
            {
                Self::Close
            }
            Whereabouts::Playing(at) if me.distance(at) >= FAR_DISTANCE => Self::Far,
            _ => Self::Medium,
        }
    }
}

/// The player's own movement in packet axes and angles (`net::convert`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnMovement {
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// Is never sent. The rules of a host want to know it from the host's own player.
    pub velocity: Vec3,
}

/// One message and the players who get it.
#[derive(Debug, Clone, PartialEq)]
pub struct Movement {
    pub to: Vec<PlayerId>,
    pub packet: PeerPacket,
}

/// Decides when the player's own movement is sent. Begins with the player's body and rests
/// while the player is dead.
#[derive(Debug, Clone)]
pub struct MovementSender {
    position_loops: [Repeat; 3],
    rotation_loops: [Repeat; 3],
    nearness_loop: Repeat,
    crouch_loop: Repeat,
    /// Times at which everybody gets an update, however little has changed.
    forced_updates: Vec<f64>,
    nearness: HashMap<PlayerId, Nearness>,
    sent_position: Vec3,
    sent_yaw: f32,
    sent_pitch: f32,
    sent_crouching: bool,
}

impl MovementSender {
    pub fn new(now: f64) -> Self {
        Self {
            position_loops: POSITION_PERIODS.map(|period| Repeat::after(now, period)),
            rotation_loops: ROTATION_PERIODS.map(|period| Repeat::after(now, period)),
            nearness_loop: Repeat::after(now, NEARNESS_PERIOD),
            crouch_loop: Repeat::after(now, CROUCH_PERIOD),
            forced_updates: vec![now + FIRST_UPDATE],
            nearness: HashMap::new(),
            sent_position: Vec3::ZERO,
            sent_yaw: 0.0,
            sent_pitch: 0.0,
            sent_crouching: false,
        }
    }

    /// The player is alive again: the loops for positions and directions begin anew
    /// (`OnEnable` `0xD87D40`). The list of the others and the two timers of `Awake`
    /// `0xD87A20` have gone on.
    pub fn restart(&mut self, now: f64) {
        let new = Self::new(now);
        self.position_loops = new.position_loops;
        self.rotation_loops = new.rotation_loops;
        self.forced_updates.clear();
    }

    /// Everybody gets an update at this time (`GameModeRedLight.RedLight` `0x11804C0`: the
    /// host compares positions and needs fresh ones).
    pub fn force_update_at(&mut self, time: f64) {
        self.forced_updates.push(time);
    }

    /// Everything to send in this frame. `others` are the lobby members without this player
    /// and `alive` counts the living players of the round with this player.
    pub fn update(
        &mut self,
        now: f64,
        own: OwnMovement,
        others: &[(PlayerId, Whereabouts)],
        alive: usize,
    ) -> Vec<Movement> {
        let mut messages = Vec::new();
        if self.nearness_loop.is_due(now) {
            self.nearness = others
                .iter()
                .map(|&(player, at)| (player, Nearness::of(own.position, at)))
                .collect();
        }
        let position = PeerPacket::PlayerPosition {
            position: own.position,
        };
        let rotation = PeerPacket::PlayerRotation {
            yaw: own.yaw,
            pitch: own.pitch,
        };

        if self.forced_updates.iter().any(|&due| now >= due) {
            self.forced_updates.retain(|&due| now < due);
            self.sent_position = own.position;
            (self.sent_yaw, self.sent_pitch) = (own.yaw, own.pitch);
            let everybody = self.players(None);
            for packet in [rotation.clone(), position.clone()] {
                messages.push(Movement {
                    to: everybody.clone(),
                    packet,
                });
            }
        }

        // The loops share the last sent value, as in the original: what one distance class
        // gets, the next one misses until the player has moved on.
        for (index, nearness) in NEARNESS.into_iter().enumerate() {
            if !self.position_loops[index].is_due(now) {
                continue;
            }
            let to = match (alive < CROWD, nearness) {
                (true, Nearness::Close) => None,
                (true, _) => continue,
                (false, _) => Some(nearness),
            };
            if own.position.distance(self.sent_position) > POSITION_THRESHOLD {
                self.sent_position = own.position;
                messages.push(Movement {
                    to: self.players(to),
                    packet: position.clone(),
                });
            }
        }
        for (index, nearness) in NEARNESS.into_iter().enumerate() {
            if self.rotation_loops[index].is_due(now)
                && ((self.sent_pitch - own.pitch).abs() > ROTATION_THRESHOLD
                    || (self.sent_yaw - own.yaw).abs() > ROTATION_THRESHOLD)
            {
                (self.sent_yaw, self.sent_pitch) = (own.yaw, own.pitch);
                messages.push(Movement {
                    to: self.players(Some(nearness)),
                    packet: rotation.clone(),
                });
            }
        }
        messages.retain(|message| !message.to.is_empty());
        messages
    }

    /// The host passes crouching on to everybody (`CrouchUpdate` `0xD89BA0`).
    pub fn crouch_update(&mut self, now: f64, crouching: bool) -> Option<ClientPacket> {
        if !self.crouch_loop.is_due(now) || self.sent_crouching == crouching {
            return None;
        }
        self.sent_crouching = crouching;
        Some(ClientPacket::PlayerAnimation {
            animation: PlayerAnimation::Crouch.into(),
            active: crouching,
        })
    }

    fn players(&self, nearness: Option<Nearness>) -> Vec<PlayerId> {
        let mut players: Vec<PlayerId> = self
            .nearness
            .iter()
            .filter(|&(_, &class)| nearness.is_none_or(|wanted| wanted == class))
            .map(|(&player, _)| player)
            .collect();
        players.sort_unstable();
        players
    }
}

/// `moveSpeed` and `rotationSpeed` of `OnlinePlayerMovement..ctor` `0xAE9400`.
const FOLLOW_SPEED: f32 = 13.0;
/// How fast the speed shown by the walk animation follows the real one.
const SPEED_FOLLOW: f32 = 10.0;
/// `maxSqrColliderSpeed`: a player catching up over a long way must not push others along.
const SOLID_SPEED_SQUARED: f32 = 3000.0;
/// Positions further out than this are ignored (`SetPosition` `0xAE7850`).
pub const WORLD_EDGE: f32 = 9999.0;

/// Another player's body, gliding towards the last position and view direction received.
///
/// Works in either axis system, as long as positions and angles use the same one.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteBody {
    pub position: Vec3,
    /// Velocity of the last step.
    pub velocity: Vec3,
    /// Smoothed horizontal speed for the walk animation.
    pub speed: f32,
    /// The whole body turns with the yaw.
    pub rotation: Quat,
    /// The upper body bends with the pitch, in degrees.
    pub pitch: f32,
    target_position: Vec3,
    target_yaw: f32,
    target_pitch: f32,
}

impl RemoteBody {
    /// Where a body appears has no limit in the original, but only a modified host names a
    /// place outside the world, and the physics here could not bear it.
    pub fn new(position: Vec3) -> Self {
        let position = position.clamp_length_max(WORLD_EDGE);
        Self {
            position,
            velocity: Vec3::ZERO,
            speed: 0.0,
            rotation: Quat::IDENTITY,
            pitch: 0.0,
            target_position: position,
            target_yaw: 0.0,
            target_pitch: 0.0,
        }
    }

    /// A new position arrived.
    pub fn move_to(&mut self, position: Vec3) {
        if position.length() <= WORLD_EDGE {
            self.target_position = position;
        }
    }

    /// A new view direction arrived, in degrees. The original's first update after a spawn
    /// has a pitch of `270..360` for a player who looks up (`ForceMovementUpdate`
    /// `0xD87B30`), and strangers can send anything.
    pub fn look(&mut self, yaw: f32, pitch: f32) {
        self.target_yaw = yaw;
        let wrapped = (pitch + 180.0).rem_euclid(360.0) - 180.0;
        self.target_pitch = wrapped.clamp(-90.0, 90.0);
    }

    /// Turns the body without gliding.
    pub fn face(&mut self, yaw: f32, pitch: f32) {
        self.look(yaw, pitch);
        self.rotation = Quat::from_rotation_y(self.target_yaw.to_radians());
        self.pitch = self.target_pitch;
    }

    /// Where the player looks, for angles and axes of packets.
    pub fn view(&self) -> Vec3 {
        self.rotation * Quat::from_rotation_x(self.pitch.to_radians()) * Vec3::Z
    }

    /// The view as the player has last sent it, which the body still turns to
    /// (`GetRotation` `0xEE0410`).
    pub fn sent_view(&self) -> Quat {
        Quat::from_rotation_y(self.target_yaw.to_radians())
            * Quat::from_rotation_x(self.target_pitch.to_radians())
    }

    /// Puts the body somewhere without gliding, after a respawn (`ForcePosition` `0xAE7340`).
    pub fn place(&mut self, position: Vec3) {
        let position = position.clamp_length_max(WORLD_EDGE);
        self.position = position;
        self.target_position = position;
        self.velocity = Vec3::ZERO;
    }

    /// One physics step (`FixedUpdate` `0xAE7090`).
    pub fn fixed_step(&mut self, seconds: f32) {
        let before = self.position;
        let share = (seconds * FOLLOW_SPEED).min(1.0);
        self.position = before.lerp(self.target_position, share);
        self.velocity = (self.position - before) / seconds;
        let follow = (seconds * SPEED_FOLLOW).min(1.0);
        self.speed += (self.velocity.xz().length() - self.speed) * follow;
    }

    /// One drawn frame (`Update` `0xAE9310` and `LateUpdate` `0xAE73B0`).
    pub fn turn(&mut self, seconds: f32) {
        let share = (seconds * FOLLOW_SPEED).min(1.0);
        let target = Quat::from_rotation_y(self.target_yaw.to_radians());
        self.rotation = self.rotation.lerp(target, share);
        self.pitch += (self.target_pitch - self.pitch) * share;
    }

    /// Whether other players can bump into this one.
    pub fn solid(&self) -> bool {
        self.velocity.xz().length_squared() <= SOLID_SPEED_SQUARED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 60.0;

    fn walker(now: f64) -> OwnMovement {
        OwnMovement {
            position: Vec3::new(13.0 * now as f32, 0.0, 0.0),
            yaw: 90.0 * now as f32 % 360.0,
            pitch: 0.0,
            velocity: Vec3::ZERO,
        }
    }

    /// Positions and view directions per second that each player gets from a walking and
    /// turning player during ten seconds.
    fn rates(others: &[(PlayerId, Whereabouts)], alive: usize) -> HashMap<PlayerId, (f64, f64)> {
        let mut sender = MovementSender::new(0.0);
        let mut counts: HashMap<PlayerId, (f64, f64)> = HashMap::new();
        for frame in 1..=(12.0 / FRAME) as u32 {
            let now = f64::from(frame) * FRAME;
            for message in sender.update(now, walker(now), others, alive) {
                if now < 2.0 {
                    continue;
                }
                for player in message.to {
                    let count = counts.entry(player).or_default();
                    match message.packet {
                        PeerPacket::PlayerPosition { .. } => count.0 += 0.1,
                        PeerPacket::PlayerRotation { .. } => count.1 += 0.1,
                        PeerPacket::HandShake => panic!("not movement"),
                    }
                }
            }
        }
        counts
    }

    #[test]
    fn a_small_round_gets_every_position_at_the_close_rate() {
        let near = Whereabouts::Playing(Vec3::new(80.0, 0.0, 0.0));
        let far = Whereabouts::Playing(Vec3::new(5000.0, 0.0, 0.0));
        let rates = rates(&[(2, near), (3, far)], 3);
        for player in [2, 3] {
            let (positions, _) = rates[&player];
            assert!((8.0..=10.0).contains(&positions), "{positions}");
        }
        assert!((4.0..=5.0).contains(&rates[&2].1), "{:?}", rates[&2]);
        assert!(rates[&3].1 <= 1.0, "{:?}", rates[&3]);
    }

    #[test]
    fn a_crowd_gets_fewer_positions_from_far_away() {
        let others = [
            (2, Whereabouts::Playing(Vec3::new(80.0, 0.0, 0.0))),
            (3, Whereabouts::Playing(Vec3::new(5000.0, 0.0, 0.0))),
            (4, Whereabouts::Elsewhere),
        ];
        let rates = rates(&others, 12);
        let (close, medium, far) = (rates[&2].0, rates[&4].0, rates[&3].0);
        assert!((8.0..=10.0).contains(&close), "{close}");
        // Below 7 and 4: a loop that runs in the same frame as a faster one sends nothing.
        assert!((3.0..=7.0).contains(&medium), "{medium}");
        assert!((1.0..=4.0).contains(&far), "{far}");
        assert!(medium > far);
    }

    #[test]
    fn a_player_who_stands_still_sends_one_update_only() {
        let mut sender = MovementSender::new(5.0);
        let own = OwnMovement {
            position: Vec3::new(1.0, 2.0, 3.0),
            yaw: 10.0,
            pitch: -20.0,
            velocity: Vec3::ZERO,
        };
        let others = [(2, Whereabouts::Elsewhere)];
        let mut sent = Vec::new();
        for frame in 0..600 {
            sent.extend(sender.update(5.0 + f64::from(frame) * FRAME, own, &others, 2));
        }
        let packets: Vec<&PeerPacket> = sent.iter().map(|message| &message.packet).collect();
        assert_eq!(
            packets,
            [
                &PeerPacket::PlayerRotation {
                    yaw: 10.0,
                    pitch: -20.0
                },
                &PeerPacket::PlayerPosition {
                    position: own.position
                },
            ]
        );
        assert!(sent.iter().all(|message| message.to == [2]));
    }

    #[test]
    fn forced_updates_come_on_time_and_not_after_a_respawn() {
        let mut sender = MovementSender::new(0.0);
        let own = OwnMovement {
            position: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            velocity: Vec3::ZERO,
        };
        let others = [(2, Whereabouts::Elsewhere)];
        sender.force_update_at(3.0);
        sender.force_update_at(4.0);
        let mut times = Vec::new();
        for frame in 1..=600 {
            let now = f64::from(frame) * FRAME;
            if !sender.update(now, own, &others, 2).is_empty() {
                times.push(now.floor());
            }
            if frame == 360 {
                sender.force_update_at(7.0);
                sender.restart(now);
            }
        }
        assert_eq!(times, [1.0, 3.0, 4.0]);
    }

    #[test]
    fn everybody_hears_at_once_of_a_player_who_is_back() {
        let mut sender = MovementSender::new(0.0);
        let others = [(2, Whereabouts::Elsewhere)];
        for frame in 1..=180 {
            let now = f64::from(frame) * FRAME;
            sender.update(now, walker(0.0), &others, 2);
        }
        // Dead for a while: nobody calls `update`.
        sender.restart(9.0);
        assert_eq!(sender.update(9.05, walker(9.0), &others, 2), []);
        let messages = sender.update(9.11, walker(9.0), &others, 2);
        let position = walker(9.0).position;
        assert_eq!(
            messages,
            [Movement {
                to: vec![2],
                packet: PeerPacket::PlayerPosition { position },
            }]
        );
    }

    #[test]
    fn crouching_is_sent_when_it_changes() {
        let mut sender = MovementSender::new(0.0);
        let mut sent = Vec::new();
        for frame in 0..240 {
            let now = f64::from(frame) * FRAME;
            sent.extend(sender.crouch_update(now, (1.0..2.0).contains(&now)));
        }
        let active: Vec<bool> = sent
            .iter()
            .map(|packet| match packet {
                ClientPacket::PlayerAnimation {
                    animation: 0,
                    active,
                } => *active,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(active, [true, false]);
    }

    #[test]
    fn a_remote_body_glides_to_its_target() {
        let mut body = RemoteBody::new(Vec3::ZERO);
        body.move_to(Vec3::new(1.0, 0.0, 0.0));
        body.fixed_step(0.02);
        // Unity: Lerp(0, 1, 0.02 * 13).
        assert!((body.position.x - 0.26).abs() < 1e-6);
        assert!((body.velocity.x - 13.0).abs() < 1e-4);
        assert!((body.speed - 2.6).abs() < 1e-4);
        for _ in 0..50 {
            body.fixed_step(0.02);
        }
        assert!((body.position.x - 1.0).abs() < 1e-4);
        assert!(body.solid());
    }

    #[test]
    fn a_remote_body_turns_the_short_way() {
        let mut body = RemoteBody::new(Vec3::ZERO);
        body.look(350.0, 0.0);
        for _ in 0..10 {
            body.turn(1.0 / 60.0);
            let forward = body.rotation * Vec3::Z;
            assert!(forward.z > 0.9, "turned through the back: {forward}");
        }
        body.look(350.0, 30.0);
        for _ in 0..60 {
            body.turn(1.0 / 60.0);
        }
        let expected = Quat::from_rotation_y(350f32.to_radians());
        assert!(body.rotation.dot(expected).abs() > 0.9999);
        assert!((body.pitch - 30.0).abs() < 0.1);
        body.look(0.0, 340.0);
        assert_eq!(body.target_pitch, -20.0);
        body.look(0.0, 1e9);
        assert!(body.target_pitch.abs() <= 90.0);
    }

    #[test]
    fn a_body_that_jumps_far_is_not_solid_and_stays_in_the_world() {
        let mut body = RemoteBody::new(Vec3::ZERO);
        body.move_to(Vec3::new(20_000.0, 0.0, 0.0));
        body.fixed_step(0.02);
        assert_eq!(body.position, Vec3::ZERO);
        body.move_to(Vec3::new(100.0, 0.0, 0.0));
        body.fixed_step(0.02);
        assert!(!body.solid());
        for mut body in [RemoteBody::new(Vec3::splat(1e30)), body.clone()] {
            body.place(Vec3::splat(-1e38));
            body.fixed_step(0.02);
            assert!(body.position.length() <= WORLD_EDGE + 0.01 && body.speed.is_finite());
        }
        body.place(Vec3::new(5.0, 0.0, 0.0));
        assert!(body.solid());
        body.fixed_step(0.02);
        assert_eq!(body.position, Vec3::new(5.0, 0.0, 0.0));
    }
}
