//! Prepares the own voice for the others: takes away rumble and most of the noise, makes every
//! microphone equally loud, and notices when somebody speaks.
//!
//! The original leaves this to the filters of WebRTC. Their results have been measured with
//! sounds of all kinds, and the numbers below bring this program close to them. Noise and
//! voices are told apart by RNNoise, which the original has but does not use.

use super::filter::Filter;
use super::speech::RATE;
use nnnoiseless::DenoiseState;

/// Samples that are treated at once, 10 ms.
pub const BLOCK: usize = DenoiseState::FRAME_SIZE;

/// The filter against rumble: Hz, and the strength there. It follows WebRTC's within 0.3 dB
/// from 20 Hz on (-17 dB at 40 Hz, -5 dB at 80 Hz).
const RUMBLE: (f64, f64) = (109.5, 0.86);
/// How much of the noise stays: 12 dB less than before, as in the original. Without any, a
/// voice sounds cut off. RNNoise lets some kinds of hiss through that WebRTC takes away.
const NOISE: f32 = 0.25;

/// How loud speech becomes, as the root of its mean power: -17 dB. The voices of originals
/// arrive with -17 to -22 dB, whatever their microphones deliver.
const LOUDNESS: f32 = 0.141;
/// The quietest speech becomes 30 dB louder, the loudest 6 dB quieter.
const GAIN: std::ops::RangeInclusive<f32> = 0.5..=31.6;
/// So many blocks of speech decide about the gain.
const EXPERIENCE: f32 = 100.0;
/// How quickly the gain rises and falls: 0.2 dB and 1 dB in every block.
const RISE: f32 = 1.023;
const FALL: f32 = 0.891;
/// No sample gets louder than this, and the gain is back so many seconds after a bang.
const LIMIT: f32 = 0.9;
const RELEASE: f32 = 0.1;

/// How sure RNNoise has to be of a voice, and for how many blocks in a row.
const SURE: f32 = 0.7;
const BEGINNING: u32 = 3;
/// A voice of this power counts: -50 dB. RNNoise also finds voices that nobody can hear, and
/// WebRTC loses them from here on.
const FAINT: f32 = 1e-5;
/// A voice has so many times the power of the noise around it: 8 dB. RNNoise takes some kinds of
/// steady noise for a voice.
const CLEAR: f32 = 6.3;
/// How quickly noise that has begun is believed to stay: 6 dB per second.
const DOUBT: f32 = 1.014;
/// A pause of so many blocks belongs to the speech.
const PAUSE: u32 = 20;

pub struct Cleaner {
    rumble: Filter,
    noise: Box<DenoiseState<'static>>,
    /// The last block. RNNoise is one block late.
    before: Vec<f32>,
    /// The power of the quietest moments.
    floor: f32,
    /// The mean power of the own speech, from so many blocks.
    power: f32,
    blocks: f32,
    gain: f32,
    /// The loudest sample of the last moments.
    peak: f32,
    /// Blocks with a voice in a row, and blocks since the last one.
    voiced: u32,
    quiet: u32,
}

impl Default for Cleaner {
    fn default() -> Self {
        Self {
            rumble: Filter::high_pass(RUMBLE.0, RUMBLE.1),
            noise: DenoiseState::new(),
            before: vec![0.0; BLOCK],
            floor: 1.0,
            power: LOUDNESS * LOUDNESS,
            blocks: 0.0,
            gain: 1.0,
            peak: 0.0,
            voiced: 0,
            quiet: PAUSE,
        }
    }
}

impl Cleaner {
    /// Puts the clean sound of the block before into its place, and says whether somebody
    /// speaks.
    pub fn clean(&mut self, block: &mut [f32; BLOCK]) -> bool {
        // RNNoise wants the numbers of 16 bits.
        let scale = -f32::from(i16::MIN);
        let sound = block.map(|sample| self.rumble.pass(sample) * scale);
        let mut clean = [0.0; BLOCK];
        let sureness = self.noise.process_frame(&mut clean, &sound);
        let power = power(&sound) / (scale * scale);
        self.floor = power.min(self.floor * DOUBT).max(FAINT / CLEAR);
        let is_voice = sureness > SURE && power > self.floor * CLEAR;
        let noisy = std::mem::replace(&mut self.before, sound.to_vec());
        for ((sample, clean), noisy) in block.iter_mut().zip(clean).zip(noisy) {
            *sample = (clean + (noisy - clean) * NOISE) / scale;
        }
        self.level(block, is_voice);
        self.voiced = if is_voice { self.voiced + 1 } else { 0 };
        self.quiet = match self.voiced {
            BEGINNING.. => 0,
            // It takes less to stay than to begin.
            1.. if self.quiet < PAUSE => 0,
            _ => (self.quiet + 1).min(PAUSE),
        };
        self.quiet < PAUSE
    }

    /// Brings speech to its [`LOUDNESS`]. Everything else keeps the gain of the last speech.
    fn level(&mut self, block: &mut [f32; BLOCK], is_voice: bool) {
        if is_voice {
            self.blocks = (self.blocks + 1.0).min(EXPERIENCE);
            self.power += (power(block) - self.power) / self.blocks;
        }
        let wanted = LOUDNESS / self.power.sqrt();
        let wanted = wanted.clamp(*GAIN.start(), *GAIN.end());
        let before = self.gain;
        self.gain = wanted.clamp(before * FALL, before * RISE);
        let release = (-1.0 / (RELEASE * RATE as f32)).exp();
        for (number, sample) in block.iter_mut().enumerate() {
            let way = (number + 1) as f32 / BLOCK as f32;
            *sample *= before + (self.gain - before) * way;
            self.peak = (self.peak * release).max(sample.abs());
            *sample *= LIMIT / self.peak.max(LIMIT);
        }
    }
}

fn power(sound: &[f32]) -> f32 {
    sound.iter().map(|sample| sample * sample).sum::<f32>() / sound.len() as f32
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::f32::consts::{PI, TAU};

    /// Something like speech: four syllables per second, each a buzz that three hollows of the
    /// mouth make a vowel of. Its loudest sample is 0.5.
    pub fn babble(seconds: f32, pitch: f32) -> Vec<f32> {
        const VOWELS: [[f32; 3]; 5] = [
            [700.0, 1200.0, 2600.0],
            [300.0, 2200.0, 3000.0],
            [500.0, 900.0, 2400.0],
            [400.0, 1900.0, 2600.0],
            [350.0, 700.0, 2300.0],
        ];
        let mut hollows = [[0.0_f32; 2]; 3];
        let mut beat = 0.0_f32;
        let mut random = fastrand::Rng::with_seed(1);
        let ring = (-90.0 * PI / RATE as f32).exp();
        let samples = (seconds * RATE as f32) as usize;
        let mut sound: Vec<f32> = Vec::with_capacity(samples);
        for number in 0..samples {
            let time = number as f32 / RATE as f32;
            let tune = 1.0 + 0.1 * (TAU * 0.7 * time).sin() + 0.02 * (TAU * 5.0 * time).sin();
            beat = (beat + pitch * tune / RATE as f32).fract();
            let breath = 0.04 * random.f32() - 0.02;
            let buzz = breath + if beat < 0.05 { 1.0 } else { -0.05 };
            let mut sample = 0.0;
            let vowel = VOWELS[(time * 4.0) as usize % VOWELS.len()];
            for (order, (hollow, tone)) in hollows.iter_mut().zip(vowel).enumerate() {
                let turn = 2.0 * ring * (TAU * tone / RATE as f32).cos();
                let next = buzz * (1.0 - ring) + turn * hollow[0] - ring * ring * hollow[1];
                *hollow = [next, hollow[0]];
                sample += next / (order + 1) as f32;
            }
            let syllable = ((time * 4.0).fract() / 0.8).min(1.0);
            sound.push(sample * (PI * syllable).sin().max(0.0).sqrt());
        }
        let loudest = sound
            .iter()
            .fold(0.0_f32, |most, sample| most.max(sample.abs()));
        sound.iter().map(|sample| 0.5 * sample / loudest).collect()
    }

    /// Pink noise like that of a fan, with the filter of Paul Kellet.
    fn noise(seconds: f32, level: f32) -> Vec<f32> {
        const PARTS: [[f32; 2]; 3] = [[0.99765, 0.09905], [0.963, 0.29652], [0.57, 1.05269]];
        let mut random = fastrand::Rng::with_seed(2);
        let mut parts = [0.0; 3];
        let samples = (seconds * RATE as f32) as usize;
        let sound = (0..samples).map(|_| {
            let white = 2.0 * random.f32() - 1.0;
            for (part, [stays, comes]) in parts.iter_mut().zip(PARTS) {
                *part = *part * stays + white * comes;
            }
            parts.iter().sum::<f32>() + white * 0.1848
        });
        let sound: Vec<f32> = sound.collect();
        louder(&sound, 10.0_f32.powf(0.05 * level) / power(&sound).sqrt())
    }

    fn louder(sound: &[f32], times: f32) -> Vec<f32> {
        sound.iter().map(|sample| times * sample).collect()
    }

    /// The clean sound, and for each block whether somebody speaks.
    fn clean(sound: &[f32]) -> (Vec<f32>, Vec<bool>) {
        let mut cleaner = Cleaner::default();
        let (blocks, _) = sound.as_chunks::<BLOCK>();
        let mut result = Vec::new();
        let voices = blocks.iter().map(|block| {
            let mut block = *block;
            let is_voice = cleaner.clean(&mut block);
            result.extend(block);
            is_voice
        });
        let voices = voices.collect();
        (result, voices)
    }

    /// In decibels, 0 for the largest number.
    fn level(sound: &[f32]) -> f32 {
        10.0 * power(sound).max(1e-12).log10()
    }

    /// The level of those blocks that are not much quieter than the loudest one.
    fn speech_level(sound: &[f32]) -> f32 {
        let levels: Vec<f32> = sound.chunks(BLOCK).map(level).collect();
        let loudest = levels.iter().copied().fold(f32::MIN, f32::max);
        let loud = levels
            .iter()
            .copied()
            .filter(|level| *level > loudest - 15.0);
        let powers: Vec<f32> = loud.map(|level| 10.0_f32.powf(0.1 * level)).collect();
        10.0 * (powers.iter().sum::<f32>() / powers.len() as f32).log10()
    }

    fn share(voices: &[bool]) -> f32 {
        voices.iter().filter(|is_voice| **is_voice).count() as f32 / voices.len() as f32
    }

    #[test]
    fn every_microphone_becomes_equally_loud() {
        for pitch in [110.0, 220.0] {
            let speech = babble(9.0, pitch);
            for times in [1.0, 0.3, 0.1, 0.03] {
                let (sound, voices) = clean(&louder(&speech, times));
                let end = &sound[sound.len() * 2 / 3..];
                let level = speech_level(end);
                assert!((-20.0..-14.0).contains(&level), "{pitch}, {times}: {level}");
                assert!(sound.iter().all(|sample| sample.abs() <= LIMIT));
                // At -50 dB only the loudest syllables are noticed.
                let least = if times < 0.1 { 0.5 } else { 0.9 };
                assert!(share(&voices) > least, "{pitch}, {times}: {voices:?}");
            }
        }
    }

    #[test]
    fn noise_gets_quieter_and_is_no_voice() {
        for loudness in [-60.0, -40.0, -30.0] {
            let noise = noise(4.0, loudness);
            let (sound, voices) = clean(&noise);
            let change = level(&sound[2 * RATE..]) - level(&noise);
            assert!((-15.0..-8.0).contains(&change), "{loudness}: {change}");
            assert_eq!(share(&voices), 0.0, "{loudness}");
        }
    }

    #[test]
    fn a_voice_is_noticed_in_front_of_a_fan() {
        let mut sound = noise(6.0, -40.0);
        let speech = babble(2.0, 130.0);
        for (sample, speech) in sound[3 * RATE..].iter_mut().zip(&speech) {
            *sample += speech;
        }
        let (_, voices) = clean(&sound);
        assert_eq!(share(&voices[..300]), 0.0);
        assert!(share(&voices[310..500]) > 0.9);
        assert_eq!(share(&voices[540..]), 0.0);
    }

    #[test]
    fn a_voice_that_is_too_faint_is_none() {
        let (_, voices) = clean(&louder(&babble(3.0, 150.0), 0.003));
        assert_eq!(share(&voices), 0.0);
    }

    #[test]
    fn keys_and_hum_are_no_voice() {
        // Somebody types.
        let mut keys = noise(5.0, 0.0);
        for (number, sample) in keys.iter_mut().enumerate() {
            let since = (number % (RATE / 5)) as f32;
            *sample *= 0.001 + 0.2 * (-since / 80.0).exp();
        }
        let hum = |number| 0.1 * (TAU * 50.0 * number as f32 / RATE as f32).sin();
        let hum: Vec<f32> = (0..3 * RATE).map(hum).collect();
        let (sound, voices) = clean(&hum);
        assert!(level(&sound[RATE..]) < level(&hum) - 12.0);
        assert_eq!(share(&voices), 0.0);
        assert!(share(&clean(&keys).1) < 0.05);
    }

    #[test]
    fn a_voice_begins_and_ends_soon() {
        let mut sound = noise(1.0, -65.0);
        sound.extend(babble(1.0, 140.0));
        sound.extend(noise(1.0, -65.0));
        let (_, voices) = clean(&sound);
        let begin = voices.iter().position(|is_voice| *is_voice).unwrap();
        let end = voices.iter().rposition(|is_voice| *is_voice).unwrap();
        assert!((100..112).contains(&begin), "{begin}");
        assert!((195..235).contains(&end), "{end}");
        assert!(voices[begin..=end].iter().all(|is_voice| *is_voice));
    }
}
