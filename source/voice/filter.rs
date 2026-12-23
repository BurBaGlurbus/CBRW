//! Takes high or low tones away from a sound.

use super::speech::RATE;
use std::f64::consts::TAU;

/// Anything smaller is silence. A processor needs many times as long for the very smallest
/// numbers, and a filter would come to them whenever a sound ends.
const SILENCE: f64 = 1e-20;

/// A filter of second order for [`RATE`] samples per second, after the "Audio EQ Cookbook" of
/// Robert Bristow-Johnson.
#[derive(Debug, Clone)]
pub struct Filter {
    /// How much of a sample comes in.
    comes: f64,
    /// Shares of the last two values that stay.
    stays: [f64; 2],
    /// Share of the last value in the result: 2 leaves out the highest tone, and -2 the lowest.
    turns: f64,
    /// The last two values. For tones that pass they do not depend on the edge, so it can move
    /// without a click.
    memory: [f64; 2],
}

impl Filter {
    /// Lets tones below `edge` (in Hz) pass. At the edge they are `quality` times as loud.
    pub fn low_pass(edge: f64, quality: f64) -> Self {
        let (sin, cos) = (TAU * edge / RATE as f64).sin_cos();
        Self::new(0.5 * (1.0 - cos), 2.0, sin, cos, quality)
    }

    /// Lets tones above `edge` pass.
    pub fn high_pass(edge: f64, quality: f64) -> Self {
        let (sin, cos) = (TAU * edge / RATE as f64).sin_cos();
        Self::new(0.5 * (1.0 + cos), -2.0, sin, cos, quality)
    }

    fn new(comes: f64, turns: f64, sin: f64, cos: f64, quality: f64) -> Self {
        let width = sin / (2.0 * quality);
        let whole = 1.0 + width;
        Self {
            comes: comes / whole,
            stays: [2.0 * cos, width - 1.0].map(|share| share / whole),
            turns,
            memory: [0.0; 2],
        }
    }

    pub fn pass(&mut self, sample: f32) -> f32 {
        let [last, older] = self.memory;
        let mut now = self.comes * f64::from(sample) + self.stays[0] * last + self.stays[1] * older;
        if now.abs() < SILENCE {
            now = 0.0;
        }
        self.memory = [now, last];
        (now + self.turns * last + older) as f32
    }
}

/// What Unity calls an `AudioLowPassFilter`: a Butterworth filter of fourth order, which is made
/// of two filters of second order with these dampings. The "quality" divides both of them, so at
/// the edge a tone is `0.707 * quality²` times as loud (`UnityPlayer.dll` `0x10CB1B0`).
const DAMPINGS: [f64; 2] = [0.765_367, 1.847_759];

#[derive(Debug, Clone)]
pub struct SteepLowPass([Filter; 2]);

impl SteepLowPass {
    pub fn new(edge: f64, quality: f64) -> Self {
        Self(DAMPINGS.map(|damping| Filter::low_pass(edge, quality / damping)))
    }

    /// Has another edge from now on, and remembers what it has heard.
    pub fn move_to(&mut self, edge: f64, quality: f64) {
        let Self(there) = Self::new(edge, quality);
        for (filter, there) in self.0.iter_mut().zip(there) {
            (filter.comes, filter.stays) = (there.comes, there.stays);
        }
    }

    pub fn pass(&mut self, sample: f32) -> f32 {
        let [first, second] = &mut self.0;
        second.pass(first.pass(sample))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

    fn strength(mut filter: Filter, pitch: f64) -> f32 {
        strength_behind(|sample| filter.pass(sample), pitch)
    }

    /// How loud a tone is behind a filter, if it was 1 before.
    fn strength_behind(mut pass: impl FnMut(f32) -> f32, pitch: f64) -> f32 {
        let tone = |number: usize| (TAU * pitch * number as f64 / RATE as f64).sin() as f32;
        let second = (0..2 * RATE).map(|number| pass(tone(number)));
        let power: f32 = second.skip(RATE).map(|sample| sample * sample).sum();
        (power / RATE as f32).sqrt() * SQRT_2
    }

    #[test]
    fn each_side_of_the_edge_is_treated_differently() {
        let near = |is: f32, wanted: f32| assert!((is - wanted).abs() < 0.02, "{is}, {wanted}");
        let half = 0.5_f64.sqrt();
        let low = Filter::low_pass(1000.0, half);
        near(strength(low.clone(), 100.0), 1.0);
        near(strength(low.clone(), 1000.0), half as f32);
        near(strength(low, 10_000.0), 0.01);
        let high = Filter::high_pass(1000.0, half);
        near(strength(high.clone(), 100.0), 0.01);
        near(strength(high.clone(), 1000.0), half as f32);
        near(strength(high, 10_000.0), 1.0);
        near(strength(Filter::low_pass(6493.0, 2.0), 6493.0), 2.0);
    }

    /// These numbers come out of the formula of the original's filter.
    #[test]
    fn a_steep_filter_is_louder_at_its_edge() {
        for (quality, pitch, wanted) in [
            (1.0, 100.0, 1.0),
            (1.0, 1000.0, FRAC_1_SQRT_2),
            (1.0, 4000.0, 0.0036),
            (2.0, 1000.0, 4.0 * FRAC_1_SQRT_2),
            (2.0, 500.0, 1.4655),
        ] {
            let mut steep = SteepLowPass::new(1000.0, quality);
            let is = strength_behind(|sample| steep.pass(sample), pitch);
            assert!((is - wanted).abs() < 0.01, "{quality}, {pitch}: {is}");
        }
    }
}
