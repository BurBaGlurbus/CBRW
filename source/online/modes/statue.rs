//! Red Light Green Light (`RedLightStatue`): a head that looks at the players or away.

use super::super::level::{PartKind, Parts};
use super::super::motion::MovingBody;
use super::super::{MapCue, OnlineNews};
use crate::net::client::News;
use crate::net::packet::{HostPacket, ModeState};
use crate::net::round::Effect;
use bevy::prelude::*;

/// It looks away for the first time without a packet
/// (`GameModeRedLight.OnFreezeOver` `0x11801A0`).
const FIRST_TURN: f32 = 0.5;

/// Where the statue looks.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub(in super::super) struct Gaze {
    /// Towards the players, or on the way there.
    at_players: bool,
    /// Seconds since it began to turn, and how many it needs.
    turned: f32,
    needs: f32,
}

impl Default for Gaze {
    /// `RedLightStatue.Awake` `0x1450A10`.
    fn default() -> Self {
        Self {
            at_players: true,
            turned: 1.0,
            needs: 0.0,
        }
    }
}

impl Gaze {
    fn towards(at_players: bool, needs: f32) -> Self {
        Self {
            at_players,
            turned: 0.0,
            needs,
        }
    }

    /// `RedLightStatue.Update` `0x1450EC0` mixes the two directions, which are opposite, so
    /// it always turns over the same side: the left one as the players see it. (The w of Unity's
    /// `Euler(0, 180, 0)` is -4.4e-8, and `Lerp` takes the other sign where that is negative.)
    fn rotation(&self) -> Quat {
        let share = if self.needs > 0.0 {
            (self.turned / self.needs).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let to_players = if self.at_players { share } else { 1.0 - share };
        Quat::from_xyzw(0.0, to_players, 0.0, 1.0 - to_players).normalize()
    }
}

pub(in super::super) fn follow(
    mut news: MessageReader<OnlineNews>,
    parts: Res<Parts>,
    mut gaze: ResMut<Gaze>,
    mut cues: MessageWriter<MapCue>,
) {
    let has_statue = parts.find(|kind| kind == PartKind::Statue).is_some();
    if parts.is_changed() {
        *gaze = Gaze::default();
    }
    for OnlineNews(item) in news.read() {
        let (red, seconds) = match *item {
            News::Round(Effect::Phase(ModeState::Playing)) => (false, FIRST_TURN),
            News::Round(Effect::Mode(HostPacket::RedLight { red, seconds })) => {
                (red, seconds.max(0.0))
            }
            _ => continue,
        };
        *gaze = Gaze::towards(red, seconds);
        if has_statue {
            cues.write(MapCue::StatueTurns { red });
        }
    }
}

pub(in super::super) fn turn(
    time: Res<Time>,
    parts: Res<Parts>,
    mut gaze: ResMut<Gaze>,
    mut bodies: Query<MovingBody>,
    mut pictures: Query<&mut Transform, Without<avian3d::prelude::RigidBody>>,
) {
    let Some(part) = parts.find(|kind| kind == PartKind::Statue) else {
        return;
    };
    let (Some(entity), Some(pose)) = (parts.entity(part), parts.pose(part)) else {
        return;
    };
    gaze.turned += time.delta_secs();
    let pose = pose.with_rotation(gaze.rotation());
    if let Ok(mut body) = bodies.get_mut(entity) {
        body.put(&pose);
    } else if let Ok(mut picture) = pictures.get_mut(entity) {
        picture.set_if_neq(pose);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_statue_turns_in_time() {
        let look = |gaze: Gaze| gaze.rotation() * Vec3::NEG_Z;
        assert!(look(Gaze::default()).distance(Vec3::Z) < 1e-6);
        let mut red = Gaze::towards(true, 0.8);
        assert!(look(red).distance(Vec3::NEG_Z) < 1e-6);
        red.turned = 0.4;
        let half = look(red);
        assert!(half.z.abs() < 1e-6 && half.x < -0.999);
        red.turned = 9.0;
        assert!(look(red).distance(Vec3::Z) < 1e-6);
        let mut green = Gaze::towards(false, 0.5);
        green.turned = 0.25;
        assert!(look(green).distance(half) < 1e-6);
    }
}
