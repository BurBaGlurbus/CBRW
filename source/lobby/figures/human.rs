//! How Unity stands a person up. Its motions store muscles: numbers between -1 and 1 that
//! every human skeleton can follow. The avatar of a skeleton knows how far each muscle turns
//! a bone, and where the middle of the body is. All of this is in Unity's axes.

use bevy::prelude::*;
use serde::Deserialize;
use std::array;

/// Muscles of the trunk, the head, the legs and the arms.
pub const MUSCLES: usize = 55;
/// `BONE_MUSCLES` in the importer: hips, legs, trunk, head and arms, left before right.
pub const BONES: usize = 20;

const LEFT_THIGH: usize = 1;
const RIGHT_THIGH: usize = 2;
const LEFT_ARM: usize = 14;
const RIGHT_ARM: usize = 15;
pub const CHEST: usize = 8;

/// Half of the turn of these bones about their own axis is left to the next bone. The third
/// number is the place of the share in [`Avatar::twist`].
const TWISTED: [(usize, usize, usize); 8] = [
    (LEFT_ARM, 16, 0),
    (RIGHT_ARM, 17, 0),
    (16, 18, 1),
    (17, 19, 1),
    (LEFT_THIGH, 3, 2),
    (RIGHT_THIGH, 4, 2),
    (3, 5, 3),
    (4, 6, 3),
];

/// The weight of every bone sits in the middle of these joints. That gives the avatar of the
/// original the middle that is stored in it (to 0.0000005), with Unity's own slip for the
/// left lower arm, which counts from the shoulder.
const MIDDLES: [&[usize]; BONES] = [
    &[1, 2, 7],
    &[1, 3],
    &[2, 4],
    &[3, 5],
    &[4, 6],
    &[5],
    &[6],
    &[7, 8],
    &[8, 9],
    &[9, 10, 12, 13],
    &[10, 11],
    &[11],
    &[12, 14],
    &[13, 15],
    &[14, 16],
    &[15, 17],
    &[14, 18],
    &[17, 19],
    &[18],
    &[19],
];

/// One moment of a motion.
#[derive(Debug, Clone, PartialEq)]
pub struct Pose {
    pub muscles: [f32; MUSCLES],
    /// The middle of the body, in sizes of the avatar.
    pub place: Vec3,
    /// The turn of the body, without its yaw.
    pub turn: Quat,
    /// Yaw in degrees and height of the object that holds the skeleton.
    pub yaw: f32,
    pub height: f32,
}

impl Pose {
    /// Numbers of a pose in the importer's file.
    pub const LENGTH: usize = MUSCLES + 9;

    pub fn read(numbers: &[f32; Self::LENGTH]) -> Self {
        let rest = &numbers[MUSCLES..];
        Self {
            muscles: array::from_fn(|muscle| numbers[muscle]),
            place: Vec3::from_slice(rest),
            turn: Quat::from_slice(&rest[3..]),
            yaw: rest[7],
            height: rest[8],
        }
    }

    /// Several motions at once. The shares have the sum 1.
    pub fn mix(poses: impl IntoIterator<Item = (f32, Self)>) -> Self {
        let mut sum = Self {
            muscles: [0.0; MUSCLES],
            place: Vec3::ZERO,
            turn: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
            yaw: 0.0,
            height: 0.0,
        };
        for (share, pose) in poses {
            for (muscle, value) in sum.muscles.iter_mut().zip(pose.muscles) {
                *muscle += share * value;
            }
            sum.place += share * pose.place;
            // A turn and its negative are the same.
            let share_of_turn = share * sum.turn.dot(pose.turn).signum();
            sum.turn = sum.turn + pose.turn * share_of_turn;
            sum.yaw += share * pose.yaw;
            sum.height += share * pose.height;
        }
        sum.turn = if sum.turn.length_squared() > 1e-9 {
            sum.turn.normalize()
        } else {
            Quat::IDENTITY
        };
        sum
    }

    /// Lays the trunk and the arms of another motion over this one (the mask of the layer
    /// "UpperBody"). Head and legs stay.
    pub fn cover_upper_body(&mut self, other: &Self, share: f32) {
        for muscle in (0..9).chain(37..MUSCLES) {
            let own = &mut self.muscles[muscle];
            *own += (other.muscles[muscle] - *own) * share;
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
struct Bone {
    /// The node of the skeleton that it moves.
    node: usize,
    parent: Option<usize>,
    /// From the joint of the parent, and the turn while the arms are stretched out.
    position: Vec3,
    #[cfg(test)]
    rotation: Quat,
    /// The muscles that turn it about its x, y and z axis, if there is one.
    muscles: [i32; 3],
    /// How far they turn it, in radians.
    least: Vec3,
    most: Vec3,
    sign: Vec3,
    before: Quat,
    after: Quat,
    mass: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Avatar {
    /// Height of the middle of the body above the root of the model. It is negative, because
    /// the root of this model is between the shoulders.
    scale: f32,
    #[cfg_attr(not(test), expect(dead_code, reason = "only the tests compare it"))]
    body_place: Vec3,
    /// How the body is turned while the arms are stretched out.
    body_turn: Quat,
    twist: [f32; 4],
    bones: Vec<Bone>,
}

/// The skeleton in one pose.
#[derive(Debug, Clone)]
pub struct Stand {
    /// The hips in the axes of the model.
    pub hips: Transform,
    /// The turns of all other bones against their parents.
    pub turns: [Quat; BONES],
}

/// A turn about the own axis first, then a bend about the two others.
fn bend(twist: f32, y: f32, z: f32) -> Quat {
    let (x, y, z) = ((twist * 0.5).tan(), (y * 0.5).tan(), (z * 0.5).tan());
    Quat::from_xyzw(x, y + z * x, z - x * y, 1.0).normalize()
}

impl Avatar {
    /// The node of a bone.
    pub fn node(&self, bone: usize) -> usize {
        self.bones[bone].node
    }

    /// The angles about the three axes of a bone.
    fn angles(&self, bone: &Bone, muscles: &[f32; MUSCLES]) -> Vec3 {
        Vec3::from_array(array::from_fn(|axis| {
            let Ok(muscle) = usize::try_from(bone.muscles[axis]) else {
                return 0.0;
            };
            let value = muscles[muscle];
            let reach = if value >= 0.0 {
                bone.most[axis]
            } else {
                -bone.least[axis]
            };
            value * reach * bone.sign[axis]
        }))
    }

    /// Joints and turns of all bones, seen from the hips.
    fn unfold(&self, turns: &[Quat; BONES]) -> [Vec3; BONES] {
        let mut whole = [Quat::IDENTITY; BONES];
        let mut joints = [Vec3::ZERO; BONES];
        for (number, bone) in self.bones.iter().enumerate() {
            if let Some(parent) = bone.parent {
                whole[number] = whole[parent] * turns[number];
                joints[number] = joints[parent] + whole[parent] * bone.position;
            }
        }
        joints
    }

    fn middle(&self, joints: &[Vec3; BONES]) -> Vec3 {
        let bones = self.bones.iter().zip(MIDDLES);
        bones
            .map(|(bone, ends)| {
                let sum: Vec3 = ends.iter().map(|&end| joints[end]).sum();
                sum * (bone.mass / ends.len() as f32)
            })
            .sum()
    }

    /// Where the body faces: from the hips to the shoulders is up, and right is between the
    /// line through the shoulders and that through the hips.
    fn facing(joints: &[Vec3; BONES]) -> Quat {
        let [left_thigh, right_thigh] = [joints[LEFT_THIGH], joints[RIGHT_THIGH]];
        let [left_arm, right_arm] = [joints[LEFT_ARM], joints[RIGHT_ARM]];
        let up = (left_arm + right_arm - left_thigh - right_thigh).normalize_or(Vec3::Y);
        let right = (right_arm - left_arm).normalize_or_zero()
            + (right_thigh - left_thigh).normalize_or_zero();
        let front = right.cross(up).normalize_or(Vec3::Z);
        Quat::from_mat3(&Mat3::from_cols(up.cross(front), up, front)).normalize()
    }

    /// Turns muscles into bones. The hips are where the body then has its middle and its
    /// turn.
    pub fn stand(&self, pose: &Pose) -> Stand {
        let mut turns = [Quat::IDENTITY; BONES];
        let mut twists = [0.0; BONES];
        for (number, bone) in self.bones.iter().enumerate().skip(1) {
            let angles = self.angles(bone, &pose.muscles);
            let kept = TWISTED
                .iter()
                .find(|(from, ..)| *from == number)
                .map_or(1.0, |&(_, _, share)| 1.0 - self.twist[share]);
            twists[number] = angles.x * (1.0 - kept);
            let turn = bend(angles.x * kept, angles.y, angles.z);
            turns[number] = bone.before * turn * bone.after.conjugate();
        }
        for (from, to, _) in TWISTED {
            let after = self.bones[from].after;
            let rest = after * Quat::from_rotation_x(twists[from]) * after.conjugate();
            turns[to] = rest * turns[to];
        }
        let joints = self.unfold(&turns);
        let rotation = pose.turn * self.body_turn * Self::facing(&joints).conjugate();
        let place = pose.place * self.scale;
        let hips = Transform {
            translation: place - rotation * self.middle(&joints),
            rotation: rotation.normalize(),
            scale: Vec3::ONE,
        };
        Stand { hips, turns }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The middle and the facing of a skeleton that stands somewhere.
    fn body(avatar: &Avatar, hips: Transform, turns: &[Quat; BONES]) -> (Vec3, Quat) {
        let joints = avatar.unfold(turns).map(|joint| hips * joint);
        (avatar.middle(&joints), Avatar::facing(&joints))
    }

    /// Somebody with straight limbs and the weights of the original.
    pub fn stick_figure() -> Avatar {
        let bone =
            |parent: Option<usize>, [x, y, z]: [f32; 3], muscles: [i32; 3], mass: f32| Bone {
                node: 0,
                parent,
                position: Vec3::new(x, y, z),
                rotation: Quat::IDENTITY,
                muscles,
                least: Vec3::splat(-0.7),
                most: Vec3::splat(1.2),
                sign: Vec3::ONE,
                before: Quat::from_rotation_z(0.3),
                after: Quat::from_rotation_z(0.3),
                mass: mass / 165.0,
            };
        Avatar {
            scale: 1.0,
            body_place: Vec3::ZERO,
            body_turn: Quat::IDENTITY,
            twist: [0.5; 4],
            bones: vec![
                bone(None, [0.0; 3], [-1; 3], 24.0),
                bone(Some(0), [-0.2, 0.0, 0.0], [23, 22, 21], 20.0),
                bone(Some(0), [0.2, 0.0, 0.0], [31, 30, 29], 20.0),
                bone(Some(1), [0.0, -0.5, 0.0], [25, -1, 24], 8.0),
                bone(Some(2), [0.0, -0.5, 0.0], [33, -1, 32], 8.0),
                bone(Some(3), [0.0, -0.5, 0.0], [-1, 27, 26], 2.0),
                bone(Some(4), [0.0, -0.5, 0.0], [-1, 35, 34], 2.0),
                bone(Some(0), [0.0, 0.2, 0.0], [2, 1, 0], 5.0),
                bone(Some(7), [0.0, 0.2, 0.0], [5, 4, 3], 24.0),
                bone(Some(8), [0.0, 0.2, 0.0], [8, 7, 6], 24.0),
                bone(Some(9), [0.0, 0.1, 0.0], [11, 10, 9], 2.0),
                bone(Some(10), [0.0, 0.1, 0.0], [14, 13, 12], 8.0),
                bone(Some(9), [-0.1, 0.1, 0.0], [-1, 38, 37], 1.0),
                bone(Some(9), [0.1, 0.1, 0.0], [-1, 47, 46], 1.0),
                bone(Some(12), [-0.1, 0.0, 0.0], [41, 40, 39], 4.0),
                bone(Some(13), [0.1, 0.0, 0.0], [50, 49, 48], 4.0),
                bone(Some(14), [-0.4, 0.0, 0.0], [43, -1, 42], 3.0),
                bone(Some(15), [0.4, 0.0, 0.0], [52, -1, 51], 3.0),
                bone(Some(16), [-0.4, 0.0, 0.0], [-1, 45, 44], 1.0),
                bone(Some(17), [0.4, 0.0, 0.0], [-1, 54, 53], 1.0),
            ],
        }
    }

    fn some_pose() -> Pose {
        Pose {
            muscles: array::from_fn(|muscle| (muscle as f32 * 0.7).sin() * 0.8),
            place: Vec3::new(0.1, 0.9, -0.2),
            turn: Quat::from_rotation_x(0.4),
            yaw: 10.0,
            height: 0.39,
        }
    }

    #[test]
    fn the_body_is_where_the_motion_wants_it() {
        let (avatar, pose) = (stick_figure(), some_pose());
        let stand = avatar.stand(&pose);
        let (middle, facing) = body(&avatar, stand.hips, &stand.turns);
        assert!(middle.distance(pose.place) < 1e-5, "{middle}");
        assert!(facing.angle_between(pose.turn) < 1e-3, "{facing}");
    }

    #[test]
    fn the_next_bone_takes_a_part_of_the_twist() {
        let avatar = stick_figure();
        let mut whole = avatar.clone();
        whole.twist = [0.0; 4];
        let pose = some_pose();
        let (shared, whole) = (avatar.stand(&pose), whole.stand(&pose));
        // The upper arm turns less, but the hand stays where it was.
        let arm = LEFT_ARM;
        assert!(shared.turns[arm].angle_between(whole.turns[arm]) > 0.05);
        let hand = |stand: &Stand| {
            let chain = [7, 8, 9, 12, 14, 16, 18];
            chain
                .iter()
                .fold(Quat::IDENTITY, |turn, &bone| turn * stand.turns[bone])
        };
        assert!(hand(&shared).angle_between(hand(&whole)) < 1e-3);
    }

    #[test]
    fn mixed_motions_lie_between() {
        let pose = some_pose();
        let mut other = pose.clone();
        other.turn = -Quat::from_rotation_x(0.8);
        other.muscles = [1.0; MUSCLES];
        let mixed = Pose::mix([(0.5, pose.clone()), (0.5, other.clone())]);
        assert!(mixed.turn.angle_between(Quat::from_rotation_x(0.6)) < 1e-3);
        assert!((mixed.muscles[3] - 0.5 * (pose.muscles[3] + 1.0)).abs() < 1e-6);

        let mut covered = pose.clone();
        covered.cover_upper_body(&other, 1.0);
        assert_eq!(covered.muscles[8], 1.0);
        assert_eq!(covered.muscles[9..37], pose.muscles[9..37]);
        assert_eq!(covered.muscles[54], 1.0);
    }

    /// With its arms stretched out, the original's skeleton has the middle and the facing
    /// that Unity has stored with it.
    pub fn check_stored_body(avatar: &Avatar) {
        let turns: [Quat; BONES] = array::from_fn(|bone| avatar.bones[bone].rotation);
        let hips = &avatar.bones[0];
        let hips = Transform::from_translation(hips.position).with_rotation(hips.rotation);
        let (middle, facing) = body(avatar, hips, &turns);
        assert!(middle.distance(avatar.body_place) < 1e-5, "{middle}");
        assert!(facing.angle_between(avatar.body_turn) < 1e-3, "{facing}");
    }
}
