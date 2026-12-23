//! A made-up voice for tests and for made-up lobbies, so that neither needs a microphone.

use super::speech::RATE;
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
