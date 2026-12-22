//! Eyes that turn to the nearest player (`PlayerEyes`). The other players have them, and the
//! crab.

use super::skeleton::Skeleton;
use crate::lobby::hud::Every;
use bevy::prelude::*;
use fps_controller::net::packet::PlayerId;

/// Seconds between two looks around.
const GLANCES: f32 = 1.0;

pub struct Eyes {
    /// Metres within which they find somebody.
    sight: f32,
    /// Degrees between the way in which the head looks and the farthest thing that they see.
    widest: f32,
    looks: Every,
    target: Option<PlayerId>,
}

impl Eyes {
    pub const fn new(sight: f32, widest: f32) -> Self {
        Self {
            sight,
            widest,
            looks: Every::after(GLANCES),
            target: None,
        }
    }

    pub fn target(&self) -> Option<PlayerId> {
        self.target
    }

    /// Chooses whom to look at (`UpdateTarget` `0x174AD00`). Whoever was chosen stays the
    /// target while nobody else is near. Nobody looks at anything if the camera is far away.
    pub fn choose(
        &mut self,
        seconds: f32,
        place: Vec3,
        camera: Option<Vec3>,
        others: impl Iterator<Item = (PlayerId, Vec3)>,
    ) {
        if !self.looks.is_due(seconds) {
            return;
        }
        if camera.is_none_or(|camera| camera.distance(place) >= self.sight) {
            self.target = None;
            return;
        }
        let distances = others.map(|(id, other)| (id, other.distance(place)));
        let nearest = distances.min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((id, _)) = nearest.filter(|(_, distance)| *distance < self.sight) {
            self.target = Some(id);
        }
    }

    /// Turns the eyes to a point outside the figure, unless it is too far aside
    /// (`LateUpdate` `0x174A130`). Returns whether they look there.
    pub fn turn(&self, skeleton: &mut Skeleton, head: usize, eyes: &[usize], target: Vec3) -> bool {
        let head = skeleton.whole(head);
        let way = target - head.translation;
        let sees = head.forward().angle_between(way) <= self.widest.to_radians();
        if sees {
            for &eye in eyes {
                skeleton.look_at(eye, target);
            }
        }
        sees
    }
}
