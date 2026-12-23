//! The mouth of a player who takes part in the voice chat (`PlayerVoice`). It opens and closes
//! as long as the voice sounds, however loud that is, and everybody who speaks does it in step.

use crate::lobby::hud::Every;
use fps_controller::{net::packet::PlayerId, online::voice::VoiceChat};

/// The angle of a closed mouth and how much wider it opens, in degrees, and how fast.
const CLOSED: f32 = 87.0;
const OPENING: f32 = 38.0;
const SPEED: f32 = 230.0;
/// Seconds between two looks whether the voice sounds.
const LOOK: f32 = 0.5;

pub struct Jaw {
    look: Every,
    speaks: bool,
}

impl Default for Jaw {
    fn default() -> Self {
        Self {
            look: Every::after(LOOK),
            speaks: false,
        }
    }
}

impl Jaw {
    /// How far the mouth is open at a time since the start of the program (`0x1529070`).
    /// Whoever does not take part has the mouth of their motion.
    pub fn step(
        &mut self,
        seconds: f32,
        now: f64,
        voice: &VoiceChat,
        player: PlayerId,
    ) -> Option<f32> {
        if self.look.is_due(seconds) {
            self.speaks = voice.is_sounding(player);
        }
        voice.knows(player).then(|| angle(self.speaks, now))
    }
}

fn angle(speaks: bool, now: f64) -> f32 {
    if !speaks {
        return CLOSED;
    }
    let way = (now * f64::from(SPEED)) % f64::from(2.0 * OPENING);
    CLOSED + OPENING - (way as f32 - OPENING).abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mouth_opens_and_closes_three_times_per_second() {
        for (now, expected) in [
            (0.0, 87.0),
            (0.05, 98.5),
            (0.1, 110.0),
            (0.15, 121.5),
            (0.2, 117.0),
            (0.25, 105.5),
            (0.3, 94.0),
            // 10,000 times later.
            (7.6 / 2.3 * 1000.0, 87.0),
        ] {
            let is = angle(true, now);
            assert!((is - expected).abs() < 0.01, "{now} s: {is}");
        }
        assert_eq!(angle(false, 0.1), 87.0);
    }
}
