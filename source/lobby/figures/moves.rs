//! Which motions a player shows and when: the animator "PlayerModel" of the original with its
//! states, its transitions and its two fields of walking directions.

use super::human::Pose;
use bevy::prelude::*;

/// `OnlinePlayerMovement.Animate` `0xAE8110`: the fields of directions are measured in this
/// speed, and follow the real one at this rate.
const FULL_SPEED: f32 = 13.0;
const FOLLOW: f32 = 5.0;
/// Whoever crouches faster than this slides (`slideThresholdSpeed`).
const SLIDE_SPEED: f32 = 10.0;

/// The state "Melee Attack" plays its clip twice as fast, times the parameter
/// "AnimationSpeed". From this share on it gives way for so many seconds.
const SWING_SPEED: f32 = 2.0;
const SWING_END: f32 = 0.75;
const SWING_FADE: f32 = 0.25;

/// `PLAYER_CLIPS` in the importer, in the same order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Clip {
    Idle,
    Walk,
    Run,
    WalkBack,
    RunBack,
    WalkLeft,
    RunLeft,
    WalkRight,
    RunRight,
    BackLeft,
    BackRight,
    FrontLeft,
    FrontRight,
    Crouch,
    CrouchFront,
    CrouchBack,
    CrouchLeft,
    CrouchRight,
    Jump,
    Fall,
    Land,
    SlideStart,
    Slide,
    SlideEnd,
    Swing,
    /// Only for the winner of a game.
    Dance,
}

/// A motion with its poses at even distances.
#[derive(Debug, Clone)]
pub struct Motion {
    pub seconds: f32,
    pub loops: bool,
    pub poses: Vec<Pose>,
}

impl Motion {
    /// The pose after this share of the motion. Shares above 1 begin again, or stay at the
    /// end.
    pub fn at(&self, share: f32) -> Pose {
        let share = if self.loops {
            share.rem_euclid(1.0)
        } else {
            share.clamp(0.0, 1.0)
        };
        let last = self.poses.len().saturating_sub(1);
        let at = share * last as f32;
        let before = (at as usize).min(last);
        let after = (before + 1).min(last);
        let part = at - before as f32;
        Pose::mix([
            (1.0 - part, self.poses[before].clone()),
            (part, self.poses[after].clone()),
        ])
    }
}

/// Where a clip is in a field of directions, and how long it lasts there compared to its own
/// length.
type Point = (Clip, Vec2, f32);

const WALK: [Point; 13] = [
    (Clip::Idle, Vec2::ZERO, 1.0),
    (Clip::Walk, Vec2::new(0.0, 0.4), 1.0),
    (Clip::Run, Vec2::new(0.0, 1.0), 1.0),
    (Clip::WalkBack, Vec2::new(0.0, -0.4), 1.0),
    (Clip::RunBack, Vec2::new(0.0, -1.0), 1.0),
    (Clip::WalkLeft, Vec2::new(-0.4, 0.0), 1.0),
    (Clip::RunLeft, Vec2::new(-1.0, 0.0), 1.0),
    (Clip::WalkRight, Vec2::new(0.4, 0.0), 1.0),
    (Clip::RunRight, Vec2::new(1.0, 0.0), 1.0),
    (Clip::BackLeft, Vec2::new(-0.7, -0.7), 0.7692),
    (Clip::BackRight, Vec2::new(0.7, -0.7), 0.7692),
    (Clip::FrontLeft, Vec2::new(-0.7, 0.7), 0.7692),
    (Clip::FrontRight, Vec2::new(0.7, 0.7), 0.7692),
];

const CROUCH: [Point; 5] = [
    (Clip::Crouch, Vec2::ZERO, 1.0),
    (Clip::CrouchFront, Vec2::new(0.0, 0.2), 1.0),
    (Clip::CrouchBack, Vec2::new(0.0, -0.2), 1.0),
    (Clip::CrouchLeft, Vec2::new(-0.2, 0.0), 1.0),
    (Clip::CrouchRight, Vec2::new(0.2, 0.0), 1.0),
];

/// Unity's "2D Freeform Directional": every point has an influence that falls to nothing
/// towards each other point, measured in length and angle.
fn freeform_shares<const N: usize>(points: &[Point; N], at: Vec2) -> [f32; N] {
    /// How much an angle counts against a length.
    const ANGLE: f32 = 2.0;
    let angle = |from: Vec2, to: Vec2| {
        if from == Vec2::ZERO || to == Vec2::ZERO {
            0.0
        } else {
            from.perp_dot(to).atan2(from.dot(to)) * ANGLE
        }
    };
    let mut shares = [0.0_f32; N];
    for (own, share) in shares.iter_mut().enumerate() {
        let point = points[own].1;
        *share = 1.0;
        for (_, other, _) in points.iter().filter(|(_, other, _)| *other != point) {
            let middle = 0.5 * (point.length() + other.length());
            let way = Vec2::new(
                (other.length() - point.length()) / middle,
                angle(point, *other),
            );
            let gone = Vec2::new((at.length() - point.length()) / middle, angle(point, at));
            *share = share.min(1.0 - gone.dot(way) / way.length_squared());
        }
        *share = share.max(0.0);
    }
    normalized(shares)
}

/// Unity's "2D Simple Directional": the two points on both sides of the direction share with
/// the first point, which is the middle.
fn simple_shares<const N: usize>(points: &[Point; N], at: Vec2) -> [f32; N] {
    let mut shares = [0.0; N];
    // The nearest direction to the left and to the right.
    let mut sides = [None; 2];
    for (own, (_, point, _)) in points.iter().enumerate().skip(1) {
        let nearness = point.normalize_or_zero().dot(at);
        let side = &mut sides[usize::from(point.perp_dot(at) > 0.0)];
        if side.is_none_or(|(_, nearest)| nearness > nearest) {
            *side = Some((own, nearness));
        }
    }
    if let [Some((right, _)), Some((left, _))] = sides
        && at != Vec2::ZERO
    {
        let (a, b) = (points[right].1, points[left].1);
        let area = a.perp_dot(b);
        shares[right] = (at.perp_dot(b) / area).max(0.0);
        shares[left] = (a.perp_dot(at) / area).max(0.0);
    }
    shares[0] = (1.0 - shares.iter().sum::<f32>()).max(0.0);
    normalized(shares)
}

fn normalized<const N: usize>(shares: [f32; N]) -> [f32; N] {
    let sum: f32 = shares.iter().sum();
    shares.map(|share| share / sum.max(1e-6))
}

/// What the animator is told about a player.
#[derive(Debug, Clone, Copy, Default)]
pub struct Senses {
    pub is_grounded: bool,
    pub is_jumping: bool,
    pub is_crouching: bool,
    /// Velocity to the right and to the front of the player, in metres per second.
    pub velocity: Vec2,
    /// The smoothed speed (`playerSpeed`).
    pub speed: f32,
}

impl Senses {
    fn is_sliding(&self) -> bool {
        self.is_crouching && self.speed > SLIDE_SPEED
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Walk,
    Jump,
    Fall,
    Land,
    SlideStart,
    Slide,
    SlideEnd,
    Crouch,
}

/// The way from one state to the next.
struct Change {
    to: State,
    seconds: f32,
    /// Share of the next motion at which it begins.
    offset: f32,
}

const fn change(to: State, seconds: f32) -> Option<Change> {
    Some(Change {
        to,
        seconds,
        offset: 0.0,
    })
}

impl State {
    /// `share` is how much of its motion has been shown. The order matters: the first
    /// condition that holds wins.
    fn next(self, share: f32, senses: &Senses, landing: f32) -> Option<Change> {
        let Senses {
            is_grounded,
            is_jumping,
            is_crouching,
            ..
        } = *senses;
        let is_sliding = senses.is_sliding();
        match self {
            Self::Walk if !is_grounded && is_jumping => change(Self::Jump, 0.25),
            Self::Walk if !is_grounded => change(Self::Fall, 0.25),
            Self::Walk if is_sliding => change(Self::SlideStart, 0.15),
            Self::Walk if is_crouching => change(Self::Crouch, 0.25),
            Self::Jump if share >= 0.4812 => change(Self::Fall, 0.2704),
            Self::Fall if is_grounded => Some(Change {
                to: Self::Land,
                seconds: 0.0736,
                offset: 0.0074,
            }),
            // This change lasts a part of the motion instead of a time.
            Self::Land if share >= 0.3225 && !is_crouching => Some(Change {
                to: Self::Walk,
                seconds: 0.4 * landing,
                offset: 0.2477,
            }),
            Self::Land if share >= 0.3333 && is_sliding => change(Self::Slide, 0.25),
            Self::Land if share >= 0.3333 && is_crouching => change(Self::Crouch, 0.25),
            Self::SlideStart if share >= 0.837 => change(Self::Slide, 0.0675),
            Self::Slide if !is_crouching => change(Self::SlideEnd, 0.0718),
            Self::Slide if !is_grounded => change(Self::Fall, 0.3614),
            Self::Slide if !is_sliding => change(Self::Crouch, 0.2184),
            Self::SlideEnd if share >= 0.25 => change(Self::Walk, 0.2007),
            Self::Crouch if !is_crouching => change(Self::Walk, 0.25),
            Self::Crouch if !is_grounded => change(Self::Fall, 0.25),
            _ => None,
        }
    }

    /// The clips that it shows at once, with their shares and lengths.
    fn clips(self, way: Vec2) -> Vec<(Clip, f32, f32)> {
        fn shown<const N: usize>(points: [Point; N], shares: [f32; N]) -> Vec<(Clip, f32, f32)> {
            let points = points.into_iter().zip(shares);
            points
                .filter(|(_, share)| *share > 0.0)
                .map(|((clip, _, length), share)| (clip, share, length))
                .collect()
        }
        let one = |clip| vec![(clip, 1.0, 1.0)];
        match self {
            Self::Walk => shown(WALK, freeform_shares(&WALK, way)),
            Self::Crouch => shown(CROUCH, simple_shares(&CROUCH, way)),
            Self::Jump => one(Clip::Jump),
            Self::Fall => one(Clip::Fall),
            Self::Land => one(Clip::Land),
            Self::SlideStart => one(Clip::SlideStart),
            Self::Slide => one(Clip::Slide),
            Self::SlideEnd => one(Clip::SlideEnd),
        }
    }
}

/// A state and how much of its motion has been shown.
#[derive(Debug, Clone, Copy)]
struct Playing {
    state: State,
    share: f32,
}

impl Playing {
    fn advance(&mut self, seconds: f32, way: Vec2, motions: &[Motion]) {
        let length: f32 = self
            .state
            .clips(way)
            .iter()
            .map(|&(clip, share, length)| share * length * motions[clip as usize].seconds)
            .sum();
        self.share += seconds / length.max(1e-3);
    }

    fn pose(&self, way: Vec2, motions: &[Motion]) -> Pose {
        let clips = self.state.clips(way);
        Pose::mix(
            clips
                .into_iter()
                .map(|(clip, share, _)| (share, motions[clip as usize].at(self.share))),
        )
    }
}

/// The swing of an arm, over everything else.
#[derive(Debug, Clone, Copy)]
struct Swing {
    speed: f32,
    share: f32,
    /// Seconds since it began to give way.
    fading: Option<f32>,
}

/// The animator of one player.
#[derive(Debug, Clone)]
pub struct Moves {
    /// Smoothed velocity to the right and to the front.
    way: Vec2,
    now: Playing,
    /// What follows, for how long it has been coming, and how long that takes.
    next: Option<(Playing, f32, f32)>,
    swing: Option<Swing>,
}

impl Default for Moves {
    fn default() -> Self {
        Self {
            way: Vec2::ZERO,
            now: Playing {
                state: State::Walk,
                share: 0.0,
            },
            next: None,
            swing: None,
        }
    }
}

impl Moves {
    /// Punches and swings an item (`SetAnimation` `0xAE74D0`).
    pub fn swing(&mut self, speed: f32) {
        self.swing = Some(Swing {
            speed,
            share: 0.0,
            fading: None,
        });
    }

    pub fn step(&mut self, seconds: f32, senses: &Senses, motions: &[Motion]) {
        let goal = senses.velocity / FULL_SPEED;
        self.way = self.way.lerp(goal, (FOLLOW * seconds).min(1.0));
        self.now.advance(seconds, self.way, motions);
        if let Some((next, since, length)) = &mut self.next {
            next.advance(seconds, self.way, motions);
            *since += seconds;
            if *since >= *length {
                self.now = *next;
                self.next = None;
            }
        }
        // Nothing interrupts a change that has begun.
        if self.next.is_none() {
            let landing = motions[Clip::Land as usize].seconds;
            let change = self.now.state.next(self.now.share, senses, landing);
            self.next = change.map(|change| {
                let next = Playing {
                    state: change.to,
                    share: change.offset,
                };
                (next, 0.0, change.seconds)
            });
        }
        if let Some(swing) = &mut self.swing {
            let length = motions[Clip::Swing as usize].seconds;
            swing.share += seconds * SWING_SPEED * swing.speed / length;
            match &mut swing.fading {
                Some(since) => *since += seconds,
                None if swing.share >= SWING_END => swing.fading = Some(0.0),
                None => {}
            }
            if swing.fading.is_some_and(|since| since >= SWING_FADE) {
                self.swing = None;
            }
        }
    }

    pub fn pose(&self, motions: &[Motion]) -> Pose {
        let mut pose = self.now.pose(self.way, motions);
        if let Some((next, since, length)) = &self.next {
            let share = (since / length.max(1e-6)).min(1.0);
            pose = Pose::mix([(1.0 - share, pose), (share, next.pose(self.way, motions))]);
        }
        if let Some(swing) = &self.swing {
            let share = 1.0 - swing.fading.unwrap_or(0.0) / SWING_FADE;
            let arms = motions[Clip::Swing as usize].at(swing.share);
            pose.cover_upper_body(&arms, share);
        }
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::{super::human::MUSCLES, *};

    fn close(shares: &[f32], wanted: &[(usize, f32)]) -> bool {
        shares.iter().enumerate().all(|(place, share)| {
            let wanted = wanted.iter().find(|(own, _)| *own == place);
            (share - wanted.map_or(0.0, |(_, share)| *share)).abs() < 1e-3
        })
    }

    #[test]
    fn each_direction_has_its_own_motion() {
        for (place, (_, at, _)) in WALK.iter().enumerate() {
            assert!(close(&freeform_shares(&WALK, *at), &[(place, 1.0)]), "{at}");
        }
        let half = freeform_shares(&WALK, Vec2::new(0.0, 0.2));
        assert!(close(&half, &[(0, 0.5), (1, 0.5)]), "{half:?}");
        // Faster than the fastest motion there is only that one.
        let fast = freeform_shares(&WALK, Vec2::new(0.0, 1.5));
        assert!(close(&fast, &[(2, 1.0)]), "{fast:?}");
        let sum: f32 = freeform_shares(&WALK, Vec2::new(0.31, -0.83)).iter().sum();
        assert!((sum - 1.0).abs() < 1e-5);
    }

    #[test]
    fn crouching_mixes_neighbours() {
        for (place, (_, at, _)) in CROUCH.iter().enumerate() {
            assert!(close(&simple_shares(&CROUCH, *at), &[(place, 1.0)]), "{at}");
        }
        let half = simple_shares(&CROUCH, Vec2::new(0.1, 0.0));
        assert!(close(&half, &[(0, 0.5), (4, 0.5)]), "{half:?}");
        let corner = simple_shares(&CROUCH, Vec2::new(-0.4, 0.4));
        assert!(close(&corner, &[(1, 0.5), (3, 0.5)]), "{corner:?}");
    }

    /// Every motion lasts a second and holds its own number in the height.
    fn motions() -> Vec<Motion> {
        (0..=Clip::Swing as usize)
            .map(|number| {
                let pose = Pose {
                    muscles: [number as f32; MUSCLES],
                    place: Vec3::ZERO,
                    turn: Quat::IDENTITY,
                    yaw: 0.0,
                    height: number as f32,
                };
                Motion {
                    seconds: 1.0,
                    loops: number != Clip::Land as usize,
                    poses: vec![pose.clone(), pose],
                }
            })
            .collect()
    }

    fn run(moves: &mut Moves, seconds: f32, senses: &Senses) -> f32 {
        let motions = motions();
        for _ in 0..(seconds / 0.01).round() as u32 {
            moves.step(0.01, senses, &motions);
        }
        moves.pose(&motions).height
    }

    #[test]
    fn a_jump_ends_in_a_landing() {
        let mut moves = Moves::default();
        let standing = Senses {
            is_grounded: true,
            ..default()
        };
        assert_eq!(run(&mut moves, 0.5, &standing), Clip::Idle as usize as f32);
        let rising = Senses {
            is_jumping: true,
            ..default()
        };
        let jump = Clip::Jump as usize as f32;
        let begun = run(&mut moves, 0.13, &rising);
        assert!(0.0 < begun && begun < jump, "{begun}");
        assert_eq!(run(&mut moves, 0.2, &rising), jump);
        assert_eq!(
            run(&mut moves, 0.8, &Senses::default()),
            Clip::Fall as usize as f32
        );
        assert_eq!(run(&mut moves, 0.1, &standing), Clip::Land as usize as f32);
        assert_eq!(run(&mut moves, 1.0, &standing), Clip::Idle as usize as f32);
    }

    #[test]
    fn fast_crouching_is_sliding() {
        let mut moves = Moves::default();
        let sliding = Senses {
            is_grounded: true,
            is_crouching: true,
            velocity: Vec2::new(0.0, 15.0),
            speed: 15.0,
            ..default()
        };
        assert_eq!(
            run(&mut moves, 0.5, &sliding),
            Clip::SlideStart as usize as f32
        );
        assert_eq!(run(&mut moves, 1.0, &sliding), Clip::Slide as usize as f32);
        let slow = Senses {
            velocity: Vec2::ZERO,
            speed: 0.0,
            ..sliding
        };
        let height = run(&mut moves, 3.0, &slow);
        assert!((height - Clip::Crouch as usize as f32).abs() < 0.01);
    }

    #[test]
    fn a_swing_moves_only_the_arms() {
        let mut moves = Moves::default();
        let standing = Senses {
            is_grounded: true,
            ..default()
        };
        moves.swing(1.6);
        run(&mut moves, 0.1, &standing);
        let pose = moves.pose(&motions());
        assert_eq!(pose.muscles[40], Clip::Swing as usize as f32);
        assert_eq!(pose.muscles[25], Clip::Idle as usize as f32);
        // Three quarters of the motion at 3.2 times its speed, and a quarter of a second.
        run(&mut moves, 0.36, &standing);
        assert!(moves.swing.is_some());
        run(&mut moves, 0.05, &standing);
        assert!(moves.swing.is_none());
    }
}
