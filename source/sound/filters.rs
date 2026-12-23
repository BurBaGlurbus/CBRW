//! What a sound runs through behind its loudness and its place, if its `AudioSource` has a
//! component for that: reverberation, or a filter that takes low or high tones away.

use super::{
    loudspeaker::RATE,
    reverb::{Acoustics, Echo},
};
use fps_controller::voice::filter::{Filter as Pass, SteepLowPass};
use std::{
    num::NonZeroU32,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

/// The edge of a low pass moves with every frame by this share of itself and so many Hz, until it
/// is where it should be (`UnityPlayer.dll` `0x10CAF00`).
const MOVES: (f32, f32) = (0.01, 10.0);

/// Frames that a filter goes on after its sound has ended. The original notices the end in the
/// next frame of the game and at the start of the next block of its mixer, which has so many. It
/// cuts the filter off then; here the rest fades meanwhile, so that nothing clicks.
const REST: f32 = 1024.0;

/// The pitch at which a low pass begins to work, in Hz. It can be moved while the sound plays.
#[derive(Debug, Clone)]
pub struct Edge(Arc<AtomicU32>);

impl Edge {
    pub fn new(pitch: f32) -> Self {
        Self(Arc::new(AtomicU32::new(pitch.to_bits())))
    }

    pub fn set(&self, pitch: f32) {
        self.0.store(pitch.to_bits(), Ordering::Relaxed);
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// A filter component beside an `AudioSource`.
#[derive(Debug, Clone)]
pub enum Filter {
    /// `AudioReverbFilter`
    Reverb(Echo),
    /// `AudioHighPassFilter`: takes away what is lower than `edge` (in Hz).
    HighPass { edge: f32, quality: f32 },
    /// `AudioLowPassFilter`
    LowPass { edge: Edge, quality: f32 },
}

impl Filter {
    pub fn reverb(acoustics: Acoustics) -> Self {
        Self::Reverb(Echo::new(acoustics, RATE.get()))
    }
}

/// A low pass at work, with what it remembers of each of the two channels.
pub struct LowPass {
    goal: Edge,
    /// The edge that it has at the moment.
    edge: f32,
    quality: f32,
    /// A [`SteepLowPass`] counts in frames of 48 kHz. So much higher does its edge have to be.
    stretch: f32,
    sides: [SteepLowPass; 2],
}

impl LowPass {
    pub fn new(goal: Edge, quality: f32, rate: NonZeroU32) -> Self {
        let edge = goal.get();
        let stretch = RATE.get() as f32 / rate.get() as f32;
        let side = SteepLowPass::new(Self::possible(edge * stretch), f64::from(quality));
        Self {
            goal,
            edge,
            quality,
            stretch,
            sides: [side.clone(), side],
        }
    }

    /// There are no higher tones than this in a sound.
    fn possible(edge: f32) -> f64 {
        f64::from(edge).clamp(10.0, 0.499 * f64::from(RATE.get()))
    }

    pub fn edge(&self) -> f32 {
        self.edge
    }

    fn follow(&mut self) {
        let way = self.goal.get() - self.edge;
        if way == 0.0 {
            return;
        }
        let step = MOVES.0 * self.edge + MOVES.1;
        self.edge += way.clamp(-step, step);
        let edge = Self::possible(self.edge * self.stretch);
        for side in &mut self.sides {
            side.move_to(edge, f64::from(self.quality));
        }
    }

    pub fn pass(&mut self, sound: [f32; 2]) -> [f32; 2] {
        self.follow();
        [0, 1].map(|side| self.sides[side].pass(sound[side]))
    }
}

/// A filter with what it remembers of the sound.
enum Machine {
    Reverb {
        echo: Echo,
        /// Number of this sound, as soon as it is heard.
        guest: Option<u32>,
    },
    HighPass([Pass; 2]),
    LowPass(LowPass),
}

impl Machine {
    fn pass(&mut self, sound: [f32; 2]) -> [f32; 2] {
        match self {
            Self::Reverb { echo, guest } => {
                let guest = *guest.get_or_insert_with(|| echo.enter());
                echo.pass(guest, sound)
            }
            Self::HighPass(passes) => [0, 1].map(|side| passes[side].pass(sound[side])),
            Self::LowPass(low_pass) => low_pass.pass(sound),
        }
    }
}

/// A filter at work. As in the original, it rests while its source plays nothing.
pub struct Worker {
    machine: Machine,
    /// How much of it is heard.
    share: f32,
}

impl Worker {
    pub fn new(filter: &Filter) -> Self {
        let machine = match filter {
            Filter::Reverb(echo) => Machine::Reverb {
                echo: echo.clone(),
                guest: None,
            },
            Filter::HighPass { edge, quality } => {
                let pass = Pass::high_pass(f64::from(*edge), f64::from(*quality));
                Machine::HighPass([pass.clone(), pass])
            }
            Filter::LowPass { edge, quality } => {
                Machine::LowPass(LowPass::new(edge.clone(), *quality, RATE))
            }
        };
        Self {
            machine,
            share: 1.0,
        }
    }

    /// What is heard of the next frame. The sound can wait, and it has ended if there is none.
    /// Nothing comes back once the filter rests as well.
    pub fn pass(&mut self, sound: Option<[f32; 2]>, is_waiting: bool) -> Option<[f32; 2]> {
        if sound.is_some() && !is_waiting {
            self.share = 1.0;
        } else {
            self.share -= 1.0 / REST;
            if self.share <= 0.0 {
                self.share = 0.0;
                return sound;
            }
        }
        let heard = self.machine.pass(sound.unwrap_or_default());
        Some(heard.map(|side| self.share * side))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{SQRT_2, TAU};

    /// How loud a tone is behind a filter, if it was 1 before.
    fn strength(filter: &Filter, pitch: f32) -> f32 {
        let mut worker = Worker::new(filter);
        let rate = RATE.get() as usize;
        let mut power = [0.0; 2];
        for frame in 0..2 * rate {
            let tone = (TAU * pitch * (frame % rate) as f32 / rate as f32).sin();
            let heard = worker.pass(Some([tone, 0.5 * tone]), false);
            for (power, side) in power.iter_mut().zip(heard.unwrap_or_default()) {
                *power += if frame < rate { 0.0 } else { side * side };
            }
        }
        let [left, right] = power.map(|power| (power / rate as f32).sqrt() * SQRT_2);
        assert!(
            (right - 0.5 * left).abs() < 1e-3,
            "both sides are treated alike"
        );
        left
    }

    #[test]
    fn filters_take_away_what_they_should() {
        let near = |is: f32, wanted: f32| assert!((is - wanted).abs() < 0.03, "{is}, {wanted}");
        // The radios of the maps.
        let radio = Filter::HighPass {
            edge: 2000.0,
            quality: 1.0,
        };
        near(strength(&radio, 200.0), 0.01);
        near(strength(&radio, 2000.0), 1.0);
        near(strength(&radio, 15_000.0), 1.0);
        // Four times the pitch is 256 times as quiet, and at the edge it is half the power.
        let edge = Edge::new(500.0);
        let film = Filter::LowPass {
            edge: edge.clone(),
            quality: 1.0,
        };
        near(strength(&film, 50.0), 1.0);
        near(strength(&film, 500.0), 0.5_f32.sqrt());
        near(256.0 * strength(&film, 2000.0), 1.0);
        // Nothing is left of the filter where it has nothing to do.
        edge.set(5000.0);
        near(strength(&film, 500.0), 1.0);
    }

    /// How sharply a tone of 100 Hz bends at most while the edge moves. Alone it does so by
    /// 0.00017.
    fn sharpest_bend(edge_at: impl Fn(usize) -> f32) -> f32 {
        let edge = Edge::new(edge_at(0));
        let filter = Filter::LowPass {
            edge: edge.clone(),
            quality: 1.0,
        };
        let mut worker = Worker::new(&filter);
        let sound: Vec<f32> = (0..48_000)
            .map(|frame| {
                edge.set(edge_at(frame));
                let tone = (TAU * 100.0 * (frame % 480) as f32 / 48_000.0).sin();
                worker.pass(Some([tone; 2]), false).unwrap_or_default()[0]
            })
            .collect();
        let bend = |frames: &[f32]| (frames[0] - 2.0 * frames[1] + frames[2]).abs();
        // It begins with a corner.
        let steady = sound[2000..].windows(3);
        steady.map(bend).fold(0.0, f32::max)
    }

    #[test]
    fn an_edge_moves_without_a_click() {
        // As `DiffuseAudio` moves it, once in each frame of the game.
        let slowly = sharpest_bend(|frame| 2000.0 + 20_000.0 * (frame / 800) as f32 / 60.0);
        assert!(slowly < 1e-3, "{slowly}");
        for [from, to] in [[1100.0, 22_000.0], [22_000.0, 1100.0]] {
            for frame in [24_000, 24_060, 24_120] {
                let at_once = sharpest_bend(|now| if now < frame { from } else { to });
                assert!(at_once < 1e-3, "{at_once}, {from} Hz to {to} Hz");
            }
        }
    }

    #[test]
    fn a_filter_rests_with_its_source() {
        let filter = Filter::reverb(Acoustics {
            dry: 0.0,
            room: 0.0,
            room_hf: 0.0,
            decay: 9.0,
            decay_hf_ratio: 1.0,
            reflections: 0.0,
            reflections_delay: 0.0,
            reverb: 0.0,
            reverb_delay: 0.0,
            diffusion: 100.0,
            density: 100.0,
            hf_edge: 5000.0,
        });
        let mut worker = Worker::new(&filter);
        for _ in 0..9000 {
            worker.pass(Some([0.5; 2]), false);
        }
        // It waits: the room is silent after a moment.
        let waiting: Vec<_> = (0..2 * REST as usize)
            .map(|_| worker.pass(Some([0.0; 2]), true).unwrap_or_default()[0])
            .collect();
        assert!(waiting[0].abs() > 0.1);
        assert!(
            waiting
                .windows(2)
                .all(|pair| (pair[1] - pair[0]).abs() < 0.2)
        );
        assert_eq!(waiting[REST as usize..], [0.0; REST as usize]);
        // What was in it is still there.
        let [left, _] = worker.pass(Some([0.0; 2]), false).unwrap_or_default();
        assert!(left.abs() > 0.1, "{left}");
        // The sound is over.
        let rest = (0..).take_while(|_| worker.pass(None, false).is_some());
        assert_eq!(rest.count(), REST as usize - 1);
        let [left, _] = Worker::new(&filter)
            .pass(Some([0.0; 2]), false)
            .unwrap_or_default();
        assert!(left.abs() > 0.1, "the next sound finds it, too: {left}");
    }
}
