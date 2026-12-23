//! Takes high or low tones away from a voice.

use super::speech::RATE;
use std::f64::consts::TAU;

/// A filter of second order for [`RATE`] samples per second, after the "Audio EQ Cookbook" of
/// Robert Bristow-Johnson.
#[derive(Debug, Clone)]
pub struct Filter {
    /// Shares of this sample and of the two before it.
    comes: [f64; 3],
    /// Shares of the last two results.
    stays: [f64; 2],
    memory: [f64; 2],
}

impl Filter {
    /// Lets tones below `edge` (in Hz) pass. At the edge they are `quality` times as loud.
    pub fn low_pass(edge: f64, quality: f64) -> Self {
        let (sin, cos) = (TAU * edge / RATE as f64).sin_cos();
        Self::new([0.5 * (1.0 - cos), 1.0 - cos], sin, cos, quality)
    }

    /// Lets tones above `edge` pass.
    pub fn high_pass(edge: f64, quality: f64) -> Self {
        let (sin, cos) = (TAU * edge / RATE as f64).sin_cos();
        Self::new([0.5 * (1.0 + cos), -1.0 - cos], sin, cos, quality)
    }

    fn new([outer, middle]: [f64; 2], sin: f64, cos: f64, quality: f64) -> Self {
        let width = sin / (2.0 * quality);
        let whole = 1.0 + width;
        Self {
            comes: [outer, middle, outer].map(|share| share / whole),
            stays: [-2.0 * cos, 1.0 - width].map(|share| share / whole),
            memory: [0.0; 2],
        }
    }

    pub fn pass(&mut self, sample: f32) -> f32 {
        let sample = f64::from(sample);
        let result = self.comes[0] * sample + self.memory[0];
        self.memory = [
            self.comes[1] * sample - self.stays[0] * result + self.memory[1],
            self.comes[2] * sample - self.stays[1] * result,
        ];
        result as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::SQRT_2;

    /// How loud a tone is behind the filter, if it was 1 before.
    fn strength(mut filter: Filter, pitch: f64) -> f32 {
        let tone = |number: usize| (TAU * pitch * number as f64 / RATE as f64).sin() as f32;
        let second = (0..2 * RATE).map(|number| filter.pass(tone(number)));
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
}
