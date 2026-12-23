//! Brings a recording to another number of samples per second, piece by piece.

use std::f64::consts::PI;

/// How many waves of the lower rate the filter looks to each side. More of them cut sharper.
const REACH: f64 = 12.0;

/// Keeps what lies between two pieces, so that nothing clicks there.
pub struct Resampler {
    /// Samples of the recording for each new one.
    step: f64,
    /// The share of the recording's range of tones that the new rate has room for.
    range: f64,
    /// The end of what has been given so far, as far as the filter still needs it.
    recorded: Vec<f32>,
    /// Where the next new sample lies in it.
    place: f64,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = f64::from(from) / f64::from(to);
        let range = step.recip().min(1.0);
        let reach = REACH / range;
        Self {
            step,
            range,
            recorded: vec![0.0; reach.ceil() as usize],
            place: reach.ceil(),
        }
    }

    /// Nothing has to be changed.
    fn is_idle(&self) -> bool {
        self.step == 1.0
    }

    /// Takes the next piece of the recording and gives all new samples that are certain now.
    pub fn resample(&mut self, sound: &[f32]) -> Vec<f32> {
        if self.is_idle() {
            return sound.to_vec();
        }
        self.recorded.extend(sound);
        let reach = REACH / self.range;
        let mut result = Vec::with_capacity((sound.len() as f64 / self.step) as usize + 1);
        while self.place + reach < self.recorded.len() as f64 {
            result.push(self.at(self.place, reach));
            self.place += self.step;
        }
        let done = ((self.place - reach).floor().max(0.0) as usize).min(self.recorded.len());
        self.recorded.drain(..done);
        self.place -= done as f64;
        result
    }

    /// The recording at a place between its samples: a sinc under a window of Hann.
    fn at(&self, place: f64, reach: f64) -> f32 {
        let first = (place - reach).ceil().max(0.0) as usize;
        let last = (place + reach).floor() as usize;
        let samples = self.recorded.iter().enumerate();
        let parts = samples.take(last + 1).skip(first).map(|(number, &sample)| {
            let way = number as f64 - place;
            let angle = PI * way * self.range;
            let sinc = if angle.abs() < 1e-9 {
                1.0
            } else {
                angle.sin() / angle
            };
            let window = 0.5 + 0.5 * (PI * way / reach).cos();
            f64::from(sample) * sinc * window * self.range
        });
        parts.sum::<f64>() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(pitch: f32, rate: u32, seconds: f32) -> Vec<f32> {
        let samples = (rate as f32 * seconds) as usize;
        let angle = TAU * pitch / rate as f32;
        (0..samples)
            .map(|number| (angle * number as f32).sin())
            .collect()
    }

    fn resample(sound: &[f32], from: u32, piece: usize) -> Vec<f32> {
        let mut resampler = Resampler::new(from, 48_000);
        sound
            .chunks(piece)
            .flat_map(|piece| resampler.resample(piece))
            .collect()
    }

    #[test]
    fn a_tone_keeps_its_height_and_loudness() {
        for from in [8000, 16_000, 44_100, 96_000, 192_000] {
            let recorded = tone(1000.0, from, 0.5);
            let sound = resample(&recorded, from, 441);
            // The end is still missing.
            assert!((23_800..=24_000).contains(&sound.len()), "{from}");
            let wanted = tone(1000.0, 48_000, 0.5);
            let pairs = sound.iter().zip(&wanted).skip(1000);
            let error = pairs
                .map(|(sample, wanted)| (sample - wanted).abs())
                .fold(0.0, f32::max);
            assert!(error < 0.01, "{from}: {error}");
        }
    }

    #[test]
    fn the_size_of_the_pieces_changes_nothing() {
        let recorded = tone(440.0, 44_100, 0.2);
        let whole = resample(&recorded, 44_100, recorded.len());
        for piece in [1, 7, 480] {
            let sound = resample(&recorded, 44_100, piece);
            let is_same = |(one, other): (&f32, &f32)| (one - other).abs() < 1e-5;
            assert!(whole.len().abs_diff(sound.len()) <= 1);
            assert!(whole.iter().zip(&sound).all(is_same), "{piece}");
        }
    }

    #[test]
    fn tones_that_have_no_room_are_left_out() {
        let sound = resample(&tone(40_000.0, 96_000, 0.2), 96_000, 960);
        let loudest = sound[200..]
            .iter()
            .fold(0.0_f32, |loudest, sample| loudest.max(sample.abs()));
        assert!(loudest < 0.01, "{loudest}");
        let same = [0.5, -0.5, 0.25];
        assert_eq!(Resampler::new(48_000, 48_000).resample(&same), same);
    }
}
