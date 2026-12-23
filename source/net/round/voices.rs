//! Who hears whom in a round, and where a voice comes from (`PlayerManager`,
//! `VoiceChatTransform`). Everybody decides for themselves who hears them, and plays whatever
//! arrives.

use super::{ModeKind, NO_KILLER, Player, Remains, Round};
use crate::net::packet::PlayerId;
use bevy::math::Vec3;

/// Everybody has a sphere around them, and two players hear each other while their spheres
/// touch. It has this radius in metres in a small round (`0x17F6040`).
const RADIUS: f32 = 40.0;
const SMALLEST_RADIUS: f32 = 5.0;
/// It gets so much smaller with so many players more than that.
const LOSS: f32 = 30.0;
const MORE_PLAYERS: f32 = 30.0;
const FEW_PLAYERS: f32 = 5.0;
/// In the waiting room it shrinks so many times as fast.
const WAITING_LOSS: f32 = 1.6;
/// `ServerConfig.speakAfterDeathTime` (`0x14152A0`): the dead are heard for so many seconds.
const LAST_WORDS: f32 = 3.0;
/// Where the figure of a body that falls over stands (the child "PlayerRagdoll" of
/// "PlayerRagdollNew"), seen from the player who has died. Their voice stays there, and the
/// camera of the dead looks at it, although the body leaves this place.
pub const FALLEN: Vec3 = Vec3::new(0.911, 0.39, 0.0);
/// Where those are who have come too late, until they watch somebody (`OnlineSpectator`).
const LATE: Vec3 = Vec3::new(2.962, 2.86, 1.04);

/// What the voice chat remembers of a death.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Death {
    killer: PlayerId,
    /// Seconds ago.
    pub(super) since: f32,
    /// Where the voice comes from now.
    place: Vec3,
}

impl Death {
    /// `VoiceChatTransform` `0x151E230`.
    pub(super) fn new(player: &Player, killer: PlayerId, remains: Option<Remains>) -> Self {
        let body = &player.body;
        let place = match remains {
            Some(Remains::Body) => body.position + body.rotation * FALLEN,
            _ => body.position,
        };
        Self {
            killer,
            since: 0.0,
            place,
        }
    }
}

impl Round {
    /// The original looks at this only every 15 s.
    fn voice_radius(&self) -> f32 {
        let more = (self.alive() as f32 - FEW_PLAYERS) / MORE_PLAYERS;
        let haste = if self.mode.kind == ModeKind::Waiting {
            WAITING_LOSS
        } else {
            1.0
        };
        (RADIUS - more.clamp(0.0, 1.0) * LOSS * haste).max(SMALLEST_RADIUS)
    }

    /// Where somebody's voice comes from. The dead and those who have come too late are with
    /// the player whom they watch, so that they hear what is said there.
    pub fn voice_place(&self, player: PlayerId) -> Option<Vec3> {
        let watched = self.watched.get(&player);
        let watched = watched.and_then(|id| self.players.get(id));
        let watched = watched.map(|player| player.body.position);
        match self.players.get(&player) {
            Some(player) if player.alive => Some(player.body.position),
            Some(player) => {
                let death = player.death.map(|death| death.place);
                watched.or(death).or(Some(player.body.position))
            }
            None => watched.or_else(|| self.spectators.contains(&player).then_some(LATE)),
        }
    }

    /// Whether somebody has been dead for too long to be heard. Whoever has died without a
    /// killer only mutes themselves in the original, and in Practice nobody does.
    pub fn is_silent(&self, player: PlayerId) -> bool {
        let death = self.players.get(&player).and_then(|player| player.death);
        let is_over = |death: Death| {
            death.since > LAST_WORDS && (player == self.me || death.killer != NO_KILLER)
        };
        self.mode.kind != ModeKind::Practice && death.is_some_and(is_over)
    }

    /// Everybody who hears this player speak, whose eyes are at `eyes`. Nobody hears somebody
    /// without a body.
    pub fn listeners(&self, eyes: Vec3) -> Vec<PlayerId> {
        let Some(own) = self.own().filter(|_| !self.is_silent(self.me)) else {
            return Vec::new();
        };
        let mouth = match own.death {
            Some(death) if self.remains(death.killer) == Some(Remains::Body) => death.place,
            _ => eyes,
        };
        let reach = 2.0 * self.voice_radius();
        let late = self.spectators.iter();
        let late = late.filter(|player| !self.players.contains_key(player));
        let others = self.players.keys().chain(late).copied();
        others
            .filter(|&player| player != self.me)
            .filter(|&player| {
                let place = self.voice_place(player);
                place.is_some_and(|place| place.distance(mouth) < reach)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ANN, BOB, ME, died, round, spawn};
    use super::*;
    use crate::net::packet::HostPacket;
    use crate::net::tables::{PRACTICE, WAITING_ROOM};

    const TAG: i32 = 4;
    const NOBODY: [PlayerId; 0] = [];

    fn killed(player: PlayerId, killer: PlayerId) -> HostPacket {
        HostPacket::PlayerDied {
            player,
            killer,
            direction: Vec3::X,
        }
    }

    fn watches(spectator: PlayerId, target: PlayerId) -> HostPacket {
        HostPacket::SpectatingWho { spectator, target }
    }

    #[test]
    fn voices_carry_less_far_in_a_crowd() {
        // The table of the original's formula.
        for (players, on_maps, waiting) in [
            (1, 40.0, 40.0),
            (5, 40.0, 40.0),
            (6, 39.0, 38.4),
            (20, 25.0, 16.0),
            (30, 15.0, 5.0),
            (40, 10.0, 5.0),
        ] {
            let players: Vec<PlayerId> = (ME..ME + players).collect();
            for (mode, radius) in [(TAG, on_maps), (WAITING_ROOM, waiting)] {
                let is = round(mode, &players).voice_radius();
                assert!((is - radius).abs() < 1e-4, "{}: {is}", players.len());
            }
        }
    }

    #[test]
    fn a_voice_reaches_those_who_are_near() {
        let mut round = round(TAG, &[ME, ANN, BOB]);
        let bob = round.player(BOB).unwrap().body.position;
        assert_eq!(round.listeners(bob), [ANN, BOB]);
        // Twice 40 m. Ann stands 10 m beside Bob.
        assert_eq!(round.listeners(bob + Vec3::Y * 79.0), [ANN, BOB]);
        assert_eq!(round.listeners(bob + Vec3::Y * 79.9), [BOB]);
        assert_eq!(round.listeners(bob + Vec3::Y * 80.1), NOBODY);
        // Who has come too late waits near the middle of the world until they watch somebody.
        round.hear(HostPacket::SpawnSpectator { player: 77 });
        assert_eq!(round.listeners(LATE), [ANN, BOB, 77]);
        assert_eq!(round.listeners(LATE - Vec3::Y * 81.0), NOBODY);
        round.hear(watches(77, BOB));
        assert_eq!(round.voice_place(77), Some(bob));
        assert_eq!(round.voice_place(78), None);
    }

    #[test]
    fn whoever_only_watches_cannot_speak() {
        let mut round = round(TAG, &[ANN]);
        round.hear(HostPacket::SpawnSpectator { player: ME });
        assert_eq!(round.listeners(Vec3::ZERO), NOBODY);
    }

    #[test]
    fn the_dead_have_a_few_words_left() {
        let mut round = round(TAG, &[ME, ANN, BOB]);
        let far = Vec3::Y * 500.0;
        let ann = round.player(ANN).unwrap().body.position;
        round.hear(killed(ANN, BOB));
        round.hear(killed(ME, BOB));
        // The voice stays with the body and not with the camera.
        assert_eq!(round.voice_place(ANN), Some(ann + FALLEN));
        assert_eq!(round.listeners(far), [ANN, BOB]);
        round.update(2.9);
        assert!(!round.is_silent(ANN));
        assert_eq!(round.listeners(far), [ANN, BOB]);
        round.update(0.2);
        assert!(round.is_silent(ANN) && round.is_silent(ME) && !round.is_silent(BOB));
        assert_eq!(round.listeners(far), NOBODY);
        // They hear what the watched player hears.
        round.hear(watches(ANN, BOB));
        let bob = round.player(BOB).unwrap().body.position;
        assert_eq!(round.voice_place(ANN), Some(bob));

        round.hear(HostPacket::RespawnPlayer {
            player: ME,
            position: Vec3::ZERO,
        });
        assert_eq!(round.listeners(Vec3::ZERO), [ANN, BOB]);
    }

    #[test]
    fn accidents_move_no_voice() {
        let mut round = round(TAG, &[ME, ANN]);
        let ann = round.player(ANN).unwrap().body.position;
        round.hear(died(ANN));
        round.hear(died(ME));
        assert_eq!(round.voice_place(ANN), Some(ann));
        assert_eq!(round.listeners(ann + Vec3::Y * 200.0), NOBODY);
        assert_eq!(round.listeners(ann), [ANN]);
        round.update(3.1);
        assert!(!round.is_silent(ANN), "they keep silent by themselves");
        assert!(round.is_silent(ME));
    }

    #[test]
    fn nobody_is_silent_in_practice() {
        let mut round = round(PRACTICE, &[ME, ANN]);
        let ann = round.player(ANN).unwrap().body.position;
        round.hear(killed(ANN, ME));
        round.hear(killed(ME, ANN));
        round.update(60.0);
        assert_eq!(round.voice_place(ANN), Some(ann));
        assert_eq!(round.listeners(ann), [ANN]);
        assert!(!round.is_silent(ANN));
        round.hear(spawn(BOB));
        assert_eq!(round.listeners(ann).len(), 2);
    }
}
