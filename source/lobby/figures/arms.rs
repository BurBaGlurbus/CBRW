//! Hands that hold something. The original bends the four bones from the upper arm to the
//! fingers with "FastIKFabric" (`LateUpdate` `0x1209CA0`): the joints go back and forth along
//! the arm until the fingertips are at the grip.

use super::{models::Figure, skeleton::Skeleton};
use bevy::prelude::*;
use std::array;

/// Bones between the shoulder and the fingertips.
const BONES: usize = 4;
/// `Iterations` and `Delta` of the component.
const ROUNDS: usize = 10;
const CLOSE_ENOUGH: f32 = 0.001;

/// An arm that can reach for something. Directions and turns are seen from the shoulder while
/// the arm is stretched out.
#[derive(Debug, Clone)]
pub struct Arm {
    shoulder: usize,
    /// From the upper arm to the fingertips.
    nodes: [usize; BONES + 1],
    /// The elbow turns towards this node.
    pole: usize,
    starts: [Vec3; BONES],
    turns: [Quat; BONES],
}

impl Arm {
    /// `side` is "L" or "R".
    pub fn of(figure: &Figure, side: char) -> Option<Self> {
        let node = |name: &str| figure.node(&format!("{name}.{side}"));
        let nodes = [
            node("Upper Arm")?,
            node("Lower Arm")?,
            node("Hand")?,
            node("Fingers")?,
            figure.node(&format!("Fingers.{side}_end"))?,
        ];
        let pole = if side == 'L' { "PoleLeft" } else { "PoleRight" };
        let shoulder = node("Shoulder")?;
        let rest = Skeleton::new(figure);
        let back = rest.whole(shoulder).rotation.inverse();
        let places = nodes.map(|node| rest.whole(node));
        Some(Self {
            shoulder,
            nodes,
            pole: figure.node(pole)?,
            starts: array::from_fn(|bone| {
                back * (places[bone + 1].translation - places[bone].translation)
            }),
            turns: array::from_fn(|bone| back * places[bone].rotation),
        })
    }

    /// Puts the fingertips at a point outside the figure, or stretches the arm towards it.
    pub fn reach(&self, skeleton: &mut Skeleton, grip: Vec3) {
        let shoulder = skeleton.whole(self.shoulder);
        let back = shoulder.rotation.inverse();
        let seen = |point: Vec3| back * (point - shoulder.translation);
        let root = seen(skeleton.whole(self.nodes[0]).translation);
        let pole = seen(skeleton.whole(self.pole).translation);
        let joints = solve(root, &self.starts, seen(grip), pole);
        let mut above = Quat::IDENTITY;
        for bone in 0..BONES {
            let start = self.starts[bone].normalize_or(Vec3::Y);
            let way = (joints[bone + 1] - joints[bone]).normalize_or(start);
            let turn = Quat::from_rotation_arc(start, way) * self.turns[bone];
            skeleton.places[self.nodes[bone]].rotation = (above.inverse() * turn).normalize();
            above = turn;
        }
    }
}

/// The joints of an arm from its root to the fingertips.
fn solve(root: Vec3, starts: &[Vec3; BONES], target: Vec3, pole: Vec3) -> [Vec3; BONES + 1] {
    let lengths = starts.map(Vec3::length);
    let mut joints = [root; BONES + 1];
    if root.distance(target) >= lengths.iter().sum() {
        let way = (target - root).normalize_or_zero();
        for bone in 0..BONES {
            joints[bone + 1] = joints[bone] + way * lengths[bone];
        }
    } else {
        for bone in 0..BONES {
            joints[bone + 1] = joints[bone] + starts[bone];
        }
        for _ in 0..ROUNDS {
            joints[BONES] = target;
            for bone in (1..BONES).rev() {
                let way = (joints[bone] - joints[bone + 1]).normalize_or_zero();
                joints[bone] = joints[bone + 1] + way * lengths[bone];
            }
            for bone in 0..BONES {
                let way = (joints[bone + 1] - joints[bone]).normalize_or_zero();
                joints[bone + 1] = joints[bone] + way * lengths[bone];
            }
            if joints[BONES].distance(target) < CLOSE_ENOUGH {
                break;
            }
        }
    }
    // Every joint between two others turns about the line through them, towards the pole.
    for joint in 1..BONES {
        let (before, after) = (joints[joint - 1], joints[joint + 1]);
        let Some(line) = (after - before).try_normalize() else {
            continue;
        };
        let bone = joints[joint] - before;
        let (from, to) = (bone.reject_from(line), (pole - before).reject_from(line));
        let angle = line.dot(from.cross(to)).atan2(from.dot(to));
        joints[joint] = before + Quat::from_axis_angle(line, angle) * bone;
    }
    joints
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTS: [Vec3; BONES] = [
        Vec3::new(0.5, 0.0, 0.0),
        Vec3::new(0.7, 0.0, 0.0),
        Vec3::new(0.2, 0.0, 0.0),
        Vec3::new(0.1, 0.0, 0.0),
    ];

    fn lengths(joints: &[Vec3; BONES + 1]) -> [f32; BONES] {
        array::from_fn(|bone| joints[bone].distance(joints[bone + 1]))
    }

    #[test]
    fn the_fingers_reach_what_is_near() {
        let grip = Vec3::new(0.4, -0.3, -0.6);
        let pole = Vec3::new(0.0, -5.0, 0.0);
        let joints = solve(Vec3::ZERO, &STARTS, grip, pole);
        assert!(joints[BONES].distance(grip) < 0.01, "{joints:?}");
        for (length, start) in lengths(&joints).iter().zip(STARTS) {
            assert!((length - start.length()).abs() < 1e-3, "{joints:?}");
        }
        // The elbow is below the straight line from the shoulder to the hand.
        assert!(joints[1].y < joints[2].y * 0.5, "{joints:?}");
    }

    #[test]
    fn the_arm_is_straight_towards_what_is_far() {
        let joints = solve(Vec3::ZERO, &STARTS, Vec3::new(0.0, 9.0, 0.0), Vec3::X);
        assert!(joints[BONES].distance(Vec3::new(0.0, 1.5, 0.0)) < 1e-5);
    }
}
