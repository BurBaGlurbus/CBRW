//! The boss of Crab Fight (`CrabFightCrabManager`). The host names its next motion, the player
//! that it turns to and the places of fire balls and spikes. The blows belong to the motions:
//! every player's computer finds out by itself whether they meet its own player.

use super::super::combat::Crab;
use super::super::level::{Bounce, OfMap};
use super::super::map::{CrabBone, MapFacts, MapWorld};
use super::super::motion::MovingBody;
use super::super::{Online, OnlineNews};
use super::Quake;
use super::crab_attacks::{Blast, LANDING, Ring, SPIKES_START, burn_ground, call_spikes};
use crate::controller::OBJECTS;
use crate::net::client::News;
use crate::net::convert::vector;
use crate::net::packet::{HostPacket, ModeState, PlayerId};
use crate::net::round::Effect;
use crate::net::tables::ModeKind;
use avian3d::prelude::*;
use bevy::prelude::*;

/// Seconds from the start of the round until it appears (`GameModeCrabFight.OnFreezeOver`).
const ARRIVAL: f32 = 2.5;
/// Degrees per second, and how many more for every step of the difficulty.
const TURN_SPEED: f32 = 20.0;
const HARDER_TURN_SPEED: f32 = 25.0;
/// It looks at its target well enough within so many degrees.
const FACING: f32 = 5.0;
/// Its legs rest so many seconds after it has stopped turning.
const LEGS_REST: f32 = 0.15;
/// Frames per second of its clips.
const FRAMES: f32 = 60.0;

/// The clips of its animation controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Motion {
    #[default]
    Spawn,
    Idle,
    Rotate,
    Jump,
    Slam,
    Rain,
    Spikes,
    JumpDouble,
    Death,
    Dead,
}

/// What an animation event of a clip starts. Places are seen from the crab, which looks
/// along -z; they were measured in the clips at the time of the event.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Moment {
    Sound(CrabSound),
    Silence,
    Land(Vec3),
    LandWithRing(Vec3),
    StartSpikes(Vec3),
    Rumble(Vec3),
}

impl Motion {
    /// The attack that [`HostPacket::CrabAnimation`] names.
    fn read(animation: i32) -> Option<Self> {
        Some(match animation {
            0 => Self::Jump,
            1 => Self::Slam,
            2 => Self::Rain,
            3 => Self::Spikes,
            4 => Self::JumpDouble,
            5 => Self::Death,
            _ => return None,
        })
    }

    /// Seconds that an attack keeps the crab busy: the length of its clip.
    fn length(self) -> f32 {
        match self {
            Self::Jump => 5.0,
            Self::Slam => 181.0 / FRAMES,
            Self::Rain => 6.0,
            Self::Spikes => 421.0 / FRAMES,
            Self::JumpDouble => 7.2,
            _ => 0.0,
        }
    }

    /// Which motion follows by itself, from which second on, and how long the change takes.
    fn next(self) -> Option<(Self, f32, f32)> {
        Some(match self {
            Self::Spawn => (Self::Idle, 2.75, 0.21),
            Self::Jump => (Self::Idle, 4.75, 0.232),
            Self::Slam => (Self::Idle, 2.767, 0.237),
            Self::Rain => (Self::Idle, 5.75, 0.21),
            Self::Spikes => (Self::Idle, 6.767, 0.228),
            Self::JumpDouble => (Self::Idle, 6.95, 0.227),
            Self::Death => (Self::Dead, 2.45, 0.25),
            Self::Idle | Self::Rotate | Self::Dead => return None,
        })
    }

    /// The events of the clip and their frames (`CrabFightCrabAnimator`).
    fn events(self) -> &'static [(f32, Moment)] {
        use Moment::{Land, LandWithRing, Rumble, Silence, Sound, StartSpikes};
        const HIPS: [Vec3; 4] = [
            Vec3::new(0.0, -3.501, 0.0),
            Vec3::new(0.0, -3.504, 0.0),
            Vec3::new(0.0, -3.63, 0.0),
            Vec3::new(0.0, -4.778, 0.0),
        ];
        const CLAW: Vec3 = Vec3::new(0.0, -5.074, -26.523);
        const DIGGING_CLAW: Vec3 = Vec3::new(0.005, -4.708, -21.87);
        const DUG_CLAW: Vec3 = Vec3::new(0.005, -8.044, -21.482);
        match self {
            Self::Spawn => &[(83.0, Land(HIPS[0]))],
            Self::Jump => &[
                (0.0, Sound(CrabSound::Jump)),
                (127.0, LandWithRing(HIPS[1])),
            ],
            Self::Slam => &[(0.0, Sound(CrabSound::Slam)), (119.0, Land(CLAW))],
            // (The balls and the spikes themselves are up to the host.)
            Self::Rain => &[(0.0, Sound(CrabSound::Rain))],
            Self::Spikes => &[(44.0, StartSpikes(DIGGING_CLAW)), (50.0, Rumble(DUG_CLAW))],
            Self::JumpDouble => &[
                (0.0, Sound(CrabSound::Jump)),
                (127.0, LandWithRing(HIPS[2])),
                (128.0, Sound(CrabSound::Jump)),
                (178.0, LandWithRing(HIPS[3])),
            ],
            Self::Death => &[(16.0, Sound(CrabSound::Death)), (28.0, Silence)],
            Self::Idle | Self::Rotate | Self::Dead => &[],
        }
    }
}

/// The sounds of the crab itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrabSound {
    Jump,
    Slam,
    Rain,
    Death,
}

/// What the game has to make heard and seen of the crab and its attacks. Fire balls, marks on
/// the ground and shock waves are entities besides.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum CrabCue {
    Appears,
    Sounds(CrabSound),
    /// It has died, and its own noises end.
    FallsSilent,
    /// It lands, or its claw strikes the ground.
    Lands {
        place: Vec3,
    },
    /// Its claw bursts into the ground.
    SpikesStart {
        place: Vec3,
    },
    /// The ground rumbles until all spikes have come.
    Rumbles {
        place: Vec3,
    },
    SpikesRise {
        place: Vec3,
    },
    BallFalls {
        ball: Entity,
    },
    BallBursts {
        place: Vec3,
        normal: Vec3,
    },
}

/// A clip, and how long it has been running.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Playing {
    pub motion: Motion,
    pub seconds: f32,
}

/// The change from one clip into the next.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Change {
    into: Playing,
    passed: f32,
    length: f32,
}

/// The original's `Animator`: one clip, or two while it changes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Animator {
    now: Playing,
    change: Option<Change>,
}

impl Playing {
    fn new(motion: Motion) -> Self {
        Self {
            motion,
            seconds: 0.0,
        }
    }

    /// Runs on and hands out the events on the way.
    fn run(&mut self, seconds: f32, events: &mut Vec<Moment>) {
        let before = self.seconds;
        self.seconds += seconds;
        let passed = before..self.seconds;
        let all = self.motion.events().iter();
        events.extend(
            all.filter(|(frame, _)| passed.contains(&(frame / FRAMES)))
                .map(|(_, event)| *event),
        );
    }
}

impl Animator {
    /// Nothing leads over into a clip that the host orders (`Animator.Play`).
    fn play(&mut self, motion: Motion) {
        *self = Self {
            now: Playing::new(motion),
            change: None,
        };
    }

    fn run(&mut self, seconds: f32, turns: bool) -> Vec<Moment> {
        let mut events = Vec::new();
        self.now.run(seconds, &mut events);
        if let Some(change) = &mut self.change {
            change.into.run(seconds, &mut events);
            change.passed += seconds;
            if change.passed >= change.length {
                self.now = change.into;
                self.change = None;
            }
            return events;
        }
        // The next motion, how much of the change has passed, and its length.
        let next = match self.now.motion {
            Motion::Idle if turns => Some((Motion::Rotate, 0.0, 0.232)),
            Motion::Rotate if !turns => Some((Motion::Idle, 0.0, 0.25)),
            motion => motion
                .next()
                .filter(|&(_, from, _)| self.now.seconds >= from)
                .map(|(motion, from, length)| (motion, self.now.seconds - from, length)),
        };
        self.change = next.map(|(motion, passed, length)| Change {
            into: Playing {
                motion,
                seconds: passed,
            },
            passed,
            length,
        });
        events
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Mood {
    #[default]
    Waiting,
    Attacking {
        left: f32,
    },
    Dead,
}

/// The crab of the map in the world.
#[derive(Resource, Debug, Clone, Default)]
pub struct Boss {
    arrives_in: Option<f32>,
    is_there: bool,
    place: Transform,
    animator: Animator,
    mood: Mood,
    target: Option<PlayerId>,
    /// `Rotating` of the animation controller: its legs walk.
    turns: bool,
    legs_rest_in: Option<f32>,
}

impl Boss {
    #[must_use]
    pub fn is_there(&self) -> bool {
        self.is_there
    }

    /// Where it stands and looks. Its body moves around this place.
    #[must_use]
    pub fn place(&self) -> Transform {
        self.place
    }

    /// Its clip, and while it changes into another that one with its share.
    #[must_use]
    pub fn playing(&self) -> (Playing, Option<(Playing, f32)>) {
        let change = self.animator.change;
        let next = change.map(|change| (change.into, (change.passed / change.length).min(1.0)));
        (self.animator.now, next)
    }

    /// `CrabFightCrabManager.PlayAnimation`. A crab that is not there yet does not move, but
    /// it is busy all the same.
    fn begin(&mut self, motion: Motion) {
        if self.is_there {
            self.animator.play(motion);
        }
        if motion == Motion::Death {
            self.mood = Mood::Dead;
            return;
        }
        self.target = None;
        self.mood = Mood::Attacking {
            left: motion.length(),
        };
    }

    /// `CrabFightCrabManager.Update`: turns to its target while it waits.
    ///
    /// The original wants to keep the legs walking as long as the crab turns, but asks for the
    /// pending rest by a name that no method has any more. So the rest is put off again and
    /// again while the crab looks at its target, and the legs only stop when the next attack
    /// has taken the target away.
    fn turn(&mut self, target: Option<Vec3>, difficulty: i32, seconds: f32) {
        let mut looks_there = false;
        if let Some(target) = target.filter(|_| self.mood == Mood::Waiting) {
            let ahead = self.place.forward().xz();
            let offset = (target - self.place.translation).xz();
            let angle = if offset == Vec2::ZERO {
                0.0
            } else {
                ahead.angle_to(offset)
            };
            if angle.abs() > FACING.to_radians() {
                let speed = TURN_SPEED + HARDER_TURN_SPEED * difficulty as f32;
                // From x to z is backwards around y.
                let turn = -angle.signum() * (speed * seconds).to_radians();
                self.place.rotate_y(turn);
                self.turns = true;
            } else {
                looks_there = self.turns;
            }
        }
        if looks_there {
            self.legs_rest_in = Some(LEGS_REST);
        } else if let Some(left) = &mut self.legs_rest_in {
            *left -= seconds;
            if *left <= 0.0 {
                self.legs_rest_in = None;
                self.turns = false;
            }
        }
    }

    /// Returns whether the crab appears now.
    fn arrive(&mut self, seconds: f32) -> bool {
        let Some(left) = &mut self.arrives_in else {
            return false;
        };
        *left -= seconds;
        if *left > 0.0 {
            return false;
        }
        self.arrives_in = None;
        !std::mem::replace(&mut self.is_there, true)
    }

    fn run(&mut self, target: Option<Vec3>, difficulty: i32, seconds: f32) -> Vec<Moment> {
        self.turn(target, difficulty, seconds);
        if let Mood::Attacking { left } = &mut self.mood {
            *left -= seconds;
            if *left <= 0.0 {
                self.mood = Mood::Waiting;
            }
        }
        if self.is_there {
            self.animator.run(seconds, self.turns)
        } else {
            Vec::new()
        }
    }
}

/// Where the bones with colliders are, seen from the crab and in the order of
/// [`super::super::map::CrabFacts::bones`]. Whoever draws the crab writes this. Until then the
/// bones rest.
#[derive(Resource, Debug, Clone, Default)]
pub struct Bones(pub Vec<Transform>);

impl Bones {
    fn place(&self, number: usize, bone: &CrabBone) -> Transform {
        let moved = self.0.get(number).copied();
        moved.unwrap_or_else(|| bone.resting())
    }
}

/// The number of a bone in [`super::super::map::CrabFacts::bones`].
#[derive(Component, Debug, Clone, Copy)]
pub(in super::super) struct BoneBody(usize);

/// A new map has its crab where it has always been.
pub(in super::super) fn forget(
    facts: Res<MapFacts>,
    mut boss: ResMut<Boss>,
    mut bones: ResMut<Bones>,
) {
    let place = facts.crab.as_ref().map(|crab| crab.place());
    *boss = Boss {
        place: place.unwrap_or_default(),
        ..default()
    };
    bones.0.clear();
}

/// What the host says about the crab.
pub(in super::super) fn follow(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    online: Res<Online>,
    world: MapWorld,
    mut boss: ResMut<Boss>,
    mut cues: MessageWriter<CrabCue>,
) {
    let round = online.round().filter(|_| world.facts.crab.is_some());
    for OnlineNews(item) in news.read() {
        let (Some(round), News::Round(effect)) = (round, item) else {
            continue;
        };
        match effect {
            Effect::Phase(ModeState::Playing) if round.mode.kind == ModeKind::CrabFight => {
                boss.arrives_in = Some(ARRIVAL);
            }
            Effect::Mode(HostPacket::CrabAnimation { animation }) => {
                if let Some(motion) = Motion::read(*animation) {
                    boss.begin(motion);
                }
            }
            Effect::Mode(HostPacket::CrabTarget { player }) => {
                if round.player(*player).is_some_and(|player| player.alive) {
                    boss.target = Some(*player);
                }
            }
            Effect::Mode(HostPacket::CrabAttack { position, attack }) => {
                let place = vector(*position);
                match attack {
                    0 => {
                        let ball = burn_ground(&mut commands, &world, place);
                        cues.write(CrabCue::BallFalls { ball });
                    }
                    1 => call_spikes(&mut commands, &world, place),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// One frame of the crab's life, with everything that its motions start.
pub(in super::super) fn live(
    mut commands: Commands,
    time: Res<Time>,
    online: Res<Online>,
    (facts, bones): (Res<MapFacts>, Res<Bones>),
    mut boss: ResMut<Boss>,
    mut quake: Quake,
    mut cues: MessageWriter<CrabCue>,
) {
    let (Some(round), Some(crab)) = (online.round(), &facts.crab) else {
        return;
    };
    let seconds = time.delta_secs();
    if boss.arrive(seconds) {
        for (number, bone) in crab.bones.iter().enumerate() {
            let place = boss.place * bones.place(number, bone);
            spawn_bone(&mut commands, number, bone, place);
        }
        cues.write(CrabCue::Appears);
    }
    let target = boss.target.and_then(|target| round.player(target));
    let target = target.map(|player| vector(player.body.position));
    for event in boss.run(target, round.facts().crab_difficulty, seconds) {
        let at = |offset| boss.place.transform_point(offset);
        match event {
            Moment::Sound(sound) => {
                cues.write(CrabCue::Sounds(sound));
            }
            Moment::Silence => {
                cues.write(CrabCue::FallsSilent);
            }
            Moment::Land(offset) | Moment::LandWithRing(offset) => {
                let place = at(offset);
                commands.spawn(Blast::new(LANDING, place));
                LANDING.shake_ground(&mut quake, place);
                cues.write(CrabCue::Lands { place });
                if let Moment::LandWithRing(_) = event {
                    commands.spawn(Ring::new(crab.ring));
                }
            }
            Moment::StartSpikes(offset) => {
                let place = at(offset);
                commands.spawn(Blast::new(SPIKES_START, place));
                SPIKES_START.shake_ground(&mut quake, place);
                cues.write(CrabCue::SpikesStart { place });
            }
            Moment::Rumble(offset) => {
                cues.write(CrabCue::Rumbles { place: at(offset) });
            }
        }
    }
}

fn spawn_bone(commands: &mut Commands, number: usize, bone: &CrabBone, place: Transform) {
    let Vec3 { x, y, z } = bone.size;
    let shape = vec![(bone.middle, Quat::IDENTITY, Collider::cuboid(x, y, z))];
    let mut body = commands.spawn((
        Name::new(format!("Crab {}", bone.name)),
        OfMap,
        Crab,
        BoneBody(number),
        place,
        RigidBody::Kinematic,
        Collider::compound(shape),
        OBJECTS,
    ));
    if let Some(bounce) = bone.bounce {
        body.insert(bounce);
    }
}

/// Both clips of a dead crab switch its `BouncePlayer` off.
pub(in super::super) fn calm_down(
    mut commands: Commands,
    boss: Res<Boss>,
    bodies: Query<Entity, (With<BoneBody>, With<Bounce>)>,
) {
    if matches!(boss.animator.now.motion, Motion::Death | Motion::Dead) {
        for body in &bodies {
            commands.entity(body).remove::<Bounce>();
        }
    }
}

/// The body follows the bones without a speed of its own, because the original moves
/// colliders that have no `Rigidbody`.
pub(in super::super) fn move_body(
    (boss, facts, bones): (Res<Boss>, Res<MapFacts>, Res<Bones>),
    mut bodies: Query<(&BoneBody, MovingBody)>,
) {
    let Some(crab) = &facts.crab else {
        return;
    };
    for (&BoneBody(number), mut body) in &mut bodies {
        if let Some(bone) = crab.bones.get(number) {
            body.put(&(boss.place * bones.place(number, bone)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f32 = 0.01;

    fn steps(seconds: f32) -> usize {
        (seconds / STEP).round() as usize
    }

    /// The times of the events of a clip and what is left at the end.
    fn play(motion: Motion, seconds: f32) -> (Vec<(f32, Moment)>, Animator) {
        let mut animator = Animator::default();
        animator.play(motion);
        let mut events = Vec::new();
        for step in 1..=steps(seconds) {
            let now = step as f32 * STEP;
            events.extend(animator.run(STEP, false).into_iter().map(|e| (now, e)));
        }
        (events, animator)
    }

    fn someone_there() -> Boss {
        Boss {
            is_there: true,
            ..default()
        }
    }

    #[test]
    fn a_clip_starts_its_blows_in_time_and_only_once() {
        let (events, animator) = play(Motion::JumpDouble, 7.5);
        let times: Vec<f32> = events.iter().map(|(time, _)| *time).collect();
        let expected = [0.0, 2.1167, 2.1333, 2.9667];
        assert_eq!(times.len(), expected.len(), "{events:?}");
        for (time, expected) in times.iter().zip(expected) {
            assert!((time - expected).abs() <= STEP + 1e-3, "{time} {expected}");
        }
        assert_eq!(animator.now.motion, Motion::Idle);
        assert_eq!(animator.change, None);
    }

    #[test]
    fn the_dead_crab_stays_dead() {
        let (events, animator) = play(Motion::Death, 10.0);
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(animator.now.motion, Motion::Dead);
    }

    #[test]
    fn it_turns_to_its_target_the_short_way() {
        let mut boss = someone_there();
        // To the right of someone who looks along -z.
        let target = Some(Vec3::new(30.0, 0.0, 0.0));
        let angle = |boss: &Boss| boss.place.forward().angle_between(Vec3::X).to_degrees();
        assert!((angle(&boss) - 90.0).abs() < 1e-3);
        for _ in 0..steps(1.0) {
            boss.turn(target, 1, STEP);
        }
        assert!((angle(&boss) - 45.0).abs() < 0.1, "{}", angle(&boss));
        for _ in 0..steps(1.0) {
            boss.turn(target, 1, STEP);
        }
        assert!((4.0..=5.0).contains(&angle(&boss)), "{}", angle(&boss));
        assert!(boss.turns);
        // An attack takes the target away, and the legs come to rest.
        boss.begin(Motion::Slam);
        assert_eq!(boss.target, None);
        for _ in 0..steps(LEGS_REST) - 1 {
            boss.turn(None, 1, STEP);
        }
        assert!(boss.turns);
        for _ in 0..2 {
            boss.turn(None, 1, STEP);
        }
        assert!(!boss.turns);
    }

    #[test]
    fn it_does_not_turn_while_it_attacks() {
        let mut boss = someone_there();
        boss.begin(Motion::Slam);
        let target = Some(Vec3::X * 30.0);
        for _ in 0..steps(3.0) {
            boss.run(target, 0, STEP);
        }
        assert_eq!(boss.place, Transform::IDENTITY);
        for _ in 0..steps(1.0) {
            boss.run(target, 0, STEP);
        }
        assert_ne!(boss.place, Transform::IDENTITY);
    }

    #[test]
    fn nothing_comes_from_a_crab_that_is_not_there_yet() {
        let mut boss = Boss {
            arrives_in: Some(1.0),
            ..default()
        };
        boss.begin(Motion::Jump);
        let mut appearances = 0;
        let mut events = Vec::new();
        for _ in 0..steps(4.0) {
            appearances += usize::from(boss.arrive(STEP));
            events.extend(boss.run(None, 0, STEP));
        }
        assert_eq!(appearances, 1);
        // It lands once, when it appears.
        assert!(matches!(events[..], [Moment::Land(_)]), "{events:?}");
    }
}
