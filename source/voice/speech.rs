//! Packs speech with the codec Opus and unpacks it again.
//!
//! The original asks its encoder for 2400 bits per second (`VoiceSettings._quality` 2,
//! "Toaster"), which gives voices the sound of a telephone. Its decoder takes everything that
//! has the announced length, so this program sends better speech.

use super::session::LONGEST_PIECE;
use super::wire::Packing;
use opus1::{Application, Bitrate, Channels, OpusDecoder, OpusEncoder, SampleRate};
use std::num::NonZeroU32;

/// Samples per second of the own voice.
pub const RATE: usize = Packing::OPUS.rate as usize;
/// Samples in one piece of the own voice, 40 ms.
pub const FRAME: usize = Packing::OPUS.frame as usize;

/// Bits per second.
const QUALITY: NonZeroU32 = NonZeroU32::new(24_000).unwrap();
/// How hard the encoder tries, from 0 to 10. libopus begins with 9, and so does the original.
const EFFORT: u8 = 9;
/// Percent of the pieces that are said to get lost. The encoder then relies less on the pieces
/// before. The second one after a lost piece is wrong by 30 percent instead of 50 (measured
/// with 25 s of speech), and none gets longer.
const EXPECTED_LOSS: u8 = 10;

/// Packs the own voice.
pub struct Packer(OpusEncoder);

impl Default for Packer {
    fn default() -> Self {
        let voice = Application::Voip;
        let encoder = OpusEncoder::new(SampleRate::Hz48000, Channels::Mono, voice);
        let mut encoder = encoder.expect("Opus knows this rate");
        encoder.set_bitrate(Bitrate::BitsPerSecond(QUALITY));
        encoder
            .set_complexity(EFFORT)
            .expect("Opus can try so hard");
        let loss = encoder.set_packet_loss_perc(EXPECTED_LOSS);
        loss.expect("no more than everything can get lost");
        Self(encoder)
    }
}

impl Packer {
    /// Packs one piece of [`FRAME`] samples.
    pub fn pack(&mut self, sound: &[f32]) -> Option<Vec<u8>> {
        let mut piece = vec![0; LONGEST_PIECE];
        let length = self.0.encode(sound, FRAME, &mut piece).ok()?;
        piece.truncate(length);
        Some(piece)
    }
}

/// Unpacks the voice of somebody else into [`RATE`] samples per second, whatever they have
/// recorded.
pub struct Unpacker {
    decoder: OpusDecoder,
    /// Samples that every piece gives.
    frame: usize,
}

impl Unpacker {
    /// Whether anybody can unpack what is announced there.
    pub fn knows(packing: Packing) -> bool {
        let Packing { codec, frame, rate } = packing;
        if codec != Packing::OPUS.codec || SampleRate::try_from(rate).is_err() {
            return false;
        }
        // Opus has pieces of 2.5 ms and of some multiples of that, up to 120 ms.
        let shortest = rate / 400;
        frame.is_multiple_of(shortest)
            && matches!(frame / shortest, 1 | 2 | 4 | 8 | 16 | 24 | 32 | 40 | 48)
    }

    /// Nothing, if nobody [`knows`](Self::knows) this format.
    pub fn new(packing: Packing) -> Option<Self> {
        if !Self::knows(packing) {
            return None;
        }
        let decoder = OpusDecoder::new(SampleRate::Hz48000, Channels::Mono).ok()?;
        let frame = (packing.frame * (RATE as u32 / packing.rate)) as usize;
        Some(Self { decoder, frame })
    }

    /// The sound of the next piece. An empty one stands for a piece that has been lost, whose
    /// sound is guessed from what came before. So is that of a damaged one.
    pub fn unpack(&mut self, piece: &[u8]) -> Vec<f32> {
        let mut sound = vec![0.0; self.frame];
        let mut decode = |piece: &[u8]| self.decoder.decode(piece, self.frame, &mut sound);
        let length = decode(piece).or_else(|_| decode(&[])).unwrap_or(0);
        // A piece can be shorter than announced. The original repeats old sound then.
        sound[length..].fill(0.0);
        for sample in &mut sound {
            // A damaged piece can be a million times too loud.
            *sample = if sample.is_nan() {
                0.0
            } else {
                sample.clamp(-1.0, 1.0)
            };
        }
        sound
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    /// Something that sounds like a long vowel, for so many pieces.
    fn vowel(pieces: usize) -> Vec<f32> {
        let sample = |number: usize| {
            let seconds = number as f32 / RATE as f32;
            let tone = |multiple: f32| (TAU * 140.0 * multiple * seconds).sin() / multiple;
            0.3 * (tone(1.0) + tone(2.0) + tone(3.0) + tone(5.0) + tone(8.0))
        };
        (0..pieces * FRAME).map(sample).collect()
    }

    fn loudness(sound: &[f32]) -> f32 {
        let power: f32 = sound.iter().map(|sample| sample * sample).sum();
        (power / sound.len() as f32).sqrt()
    }

    /// How loud one tone is in the sound.
    fn strength(sound: &[f32], pitch: f32) -> f32 {
        let samples = sound.iter().enumerate();
        let [x, y] = samples.fold([0.0; 2], |[x, y], (number, sample)| {
            let (sin, cos) = (TAU * pitch * number as f32 / RATE as f32).sin_cos();
            [x + sample * cos, y + sample * sin]
        });
        2.0 * x.hypot(y) / sound.len() as f32
    }

    #[test]
    fn speech_comes_back() {
        let sound = vowel(25);
        let mut packer = Packer::default();
        let mut unpacker = Unpacker::new(Packing::OPUS).unwrap();
        let mut heard = Vec::new();
        for piece in sound.chunks(FRAME) {
            let piece = packer.pack(piece).unwrap();
            assert!((10..300).contains(&piece.len()), "{} bytes", piece.len());
            heard.extend(unpacker.unpack(&piece));
        }
        assert_eq!(heard.len(), sound.len());
        // The waves lie elsewhere afterwards, but their strengths are the same.
        let part = 4 * FRAME..20 * FRAME;
        for pitch in [1.0, 2.0, 3.0, 5.0, 8.0].map(|multiple| 140.0 * multiple) {
            let [before, after] = [&sound, &heard].map(|of| strength(&of[part.clone()], pitch));
            assert!(
                (after / before - 1.0).abs() < 0.15,
                "{pitch}: {before}, {after}"
            );
        }
    }

    #[test]
    fn a_lost_or_damaged_piece_leaves_no_hole_and_no_bang() {
        let sound = vowel(20);
        let mut packer = Packer::default();
        let pieces: Vec<_> = sound
            .chunks(FRAME)
            .map(|piece| packer.pack(piece).unwrap())
            .collect();
        for replacement in [&[][..], &[0xFF; 3], &[0x13]] {
            let mut unpacker = Unpacker::new(Packing::OPUS).unwrap();
            for (number, piece) in pieces.iter().enumerate() {
                let is_lost = number == 10;
                let heard = unpacker.unpack(if is_lost { replacement } else { piece });
                assert_eq!(heard.len(), FRAME);
                assert!(heard.iter().all(|sample| sample.abs() <= 1.0));
                if number > 2 {
                    assert!(loudness(&heard) > 0.1, "{number}: {}", loudness(&heard));
                }
            }
        }
    }

    #[test]
    fn noise_instead_of_speech_ends_nothing() {
        let mut random = fastrand::Rng::with_seed(7);
        let mut unpacker = Unpacker::new(Packing::OPUS).unwrap();
        for _ in 0..2000 {
            let length = random.usize(..200);
            let piece: Vec<u8> = (0..length).map(|_| random.u8(..)).collect();
            let heard = unpacker.unpack(&piece);
            assert!(heard.iter().all(|sample| sample.abs() <= 1.0));
        }
    }

    #[test]
    fn only_what_opus_has_can_be_announced() {
        let is_known = |codec, frame, rate| Unpacker::new(Packing { codec, frame, rate }).is_some();
        assert!(is_known(1, 1920, 48_000));
        assert!(is_known(1, 960, 48_000));
        assert!(is_known(1, 320, 16_000));
        assert!(!is_known(0, 1920, 48_000));
        assert!(!is_known(1, 1921, 48_000));
        assert!(!is_known(1, 0, 48_000));
        assert!(!is_known(1, u32::MAX, 48_000));
        assert!(!is_known(1, 1920, 44_100));
        assert!(!is_known(1, 1920, 0));
    }
}
