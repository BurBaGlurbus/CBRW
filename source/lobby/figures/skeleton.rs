//! A figure in one moment, as numbers. The entities get them when everything has found its
//! place.

use super::{
    human::{Avatar, BONES, CHEST, Pose},
    models::Figure,
};
use bevy::prelude::*;
use fps_controller::net::convert::{rotation, vector};

/// Every motion opens the mouth a little, although none of them says anything about it: Unity
/// puts a human jaw to the middle of its muscle then. Without a motion it is at 87 degrees.
/// [SA0 #603]
const SLACK_JAW: f32 = 100.02;

pub struct Skeleton<'a> {
    figure: &'a Figure,
    /// Every node as its parent sees it.
    pub places: Vec<Transform>,
}

impl<'a> Skeleton<'a> {
    pub fn new(figure: &'a Figure) -> Self {
        Self {
            figure,
            places: figure.nodes.iter().map(|node| node.place).collect(),
        }
    }

    /// Where a node is, seen from outside the figure.
    pub fn whole(&self, node: usize) -> Transform {
        let mut place = self.places[node];
        let mut above = self.figure.nodes[node].parent;
        while let Some(parent) = above {
            place = self.places[parent] * place;
            above = self.figure.nodes[parent].parent;
        }
        place
    }

    /// Takes the pose of a motion on.
    pub fn stand(&mut self, avatar: &Avatar, pose: &Pose) {
        let stand = avatar.stand(pose);
        // A few motions also lower and turn the whole model.
        self.places[0].translation.y = pose.height;
        self.places[0].rotation = rotation(Quat::from_rotation_y(pose.yaw.to_radians()));
        // The hips are known in the axes of the model, but hang on a node between them.
        let hips = avatar.node(0);
        let above = match self.figure.nodes[hips].parent {
            Some(parent) => self.places[parent],
            None => Transform::IDENTITY,
        };
        let back = above.rotation.inverse();
        self.places[hips].translation = back * (vector(stand.hips.translation) - above.translation);
        self.places[hips].rotation = back * rotation(stand.hips.rotation);
        for bone in 1..BONES {
            self.places[avatar.node(bone)].rotation = rotation(stand.turns[bone]);
        }
        self.open_mouth(SLACK_JAW);
    }

    /// Turns the lower jaw, in degrees about its x axis.
    pub fn open_mouth(&mut self, angle: f32) {
        if let Some(jaw) = self.figure.node("Jaw_lower") {
            self.places[jaw].rotation = rotation(Quat::from_rotation_x(angle.to_radians()));
        }
    }

    /// Bends the trunk with the view of the player, in degrees downwards. The motion has no
    /// say in this bone (`OnlinePlayerMovement.LateUpdate` `0xAE73B0`).
    pub fn bend(&mut self, avatar: &Avatar, pitch: f32) {
        self.places[avatar.node(CHEST)].rotation =
            rotation(Quat::from_rotation_x(pitch.to_radians()));
    }

    /// Goes from this pose to another one by a share of the way.
    pub fn blend(&mut self, other: &Self, share: f32) {
        for (place, other) in self.places.iter_mut().zip(&other.places) {
            place.translation = place.translation.lerp(other.translation, share);
            place.rotation = place.rotation.lerp(other.rotation, share);
            place.scale = place.scale.lerp(other.scale, share);
        }
    }

    /// Turns a node towards a point outside the figure.
    pub fn look_at(&mut self, node: usize, target: Vec3) {
        let above = self.figure.nodes[node].parent.map(|node| self.whole(node));
        let above = above.unwrap_or_default();
        let place = above * self.places[node];
        let turn = place.looking_at(target, Vec3::Y).rotation;
        self.places[node].rotation = above.rotation.inverse() * turn;
    }
}
