//! The reverberation of a place, as an `AudioReverbFilter` of the original makes it.
//!
//! Behind that component is the effect "SFX Reverb" of the sound library FMOD, whose settings
//! follow the I3DL2 guideline for reverberation. Two parts of it can be heard. The reflections
//! are eight single echoes behind two all-pass filters. The reverberation proper is a feedback
//! delay network: eight delay lines whose ends are mixed with each other and flow back into
//! their beginnings, quieter and duller each time.
//!
//! All numbers were read from `UnityPlayer.dll`: levels `0x10C8FF0`, decay `0x10C79B0`, density
//! `0x10C7BC0`, diffusion `0x10C7C70`, delays `0x1119EF0`, `0x1119FF0` and `0x111A320`, and the
//! sound itself `0x1118DC0`. The tests compare this file with what that function answers.

use serde::Deserialize;
use std::{
    array,
    f32::consts::FRAC_PI_4,
    f64::consts::TAU,
    fmt,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

/// Delay lines of the network, and echoes of the reflections.
const LINES: usize = 8;

/// The first echo comes at once, each other one so many times later than the one before.
const FIRST_ECHO: f64 = 0.005;
const ECHO_GROWTH: f64 = 1.59;
/// Seconds and strength of the all-pass filters that smear the reflections.
const SMEARS: [f64; 2] = [0.0059, 0.0077];
const SMEAR: f32 = 0.63;

/// Seconds of the shortest line at full density. Each other one is so many times longer.
const SHORTEST_LINE: f64 = 0.061;
const LINE_GROWTH: f64 = 1.32;
/// Where the lines are heard, in seconds from their beginnings.
const FIRST_TAP: f64 = 0.0015;
const TAP_GROWTH: f64 = 1.47;
/// The sound flows into the second line so many seconds after the first one.
const SECOND_ENTRY: f64 = 0.0187;
const ENTRY_GROWTH: f64 = 1.29;
/// What is left of the lengths of the lines at a density of 0.
const LEAST_DENSITY: f64 = 0.1;
/// No filter against high tones is stronger.
const DULLEST: f64 = 0.99;
/// 60 dB quieter, as a power of ten.
const DECAYED: f64 = -3.0;

/// Keeps the numbers in the network from becoming so small that the processor needs many times
/// as long for them. It is 360 dB below the loudest sound.
const WHISPER: f32 = 1e-18;

/// The settings of an `AudioReverbFilter`. All levels are in hundredths of a decibel.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Acoustics {
    /// The sound itself.
    #[serde(default)]
    pub dry: f32,
    /// Everything but the sound itself, and the same for high tones on top of that.
    pub room: f32,
    pub room_hf: f32,
    /// Seconds until the reverberation is 60 dB quieter, and how that is for high tones.
    pub decay: f32,
    pub decay_hf_ratio: f32,
    pub reflections: f32,
    /// Seconds.
    pub reflections_delay: f32,
    pub reverb: f32,
    /// Seconds after the reflections.
    pub reverb_delay: f32,
    /// How much the lines are mixed with each other, in percent.
    pub diffusion: f32,
    /// How long the lines are, in percent.
    pub density: f32,
    /// Tones are high from here on, in Hz.
    pub hf_edge: f32,
}

impl Acoustics {
    /// Five of the presets of Unity's component (`AudioReverbPreset`). The files of the original
    /// contain their numbers, too.
    pub const ROOM: Self = Self::preset(
        [-1000.0, -454.0],
        [0.4, 0.83],
        -1646.0,
        [53.0, 0.003],
        100.0,
    );
    pub const CAVE: Self =
        Self::preset([-1000.0, 0.0], [2.91, 1.3], -602.0, [-302.0, 0.022], 100.0);
    pub const ARENA: Self = Self::preset(
        [-1000.0, -698.0],
        [7.24, 0.33],
        -1166.0,
        [16.0, 0.03],
        100.0,
    );
    pub const HANGAR: Self = Self::preset(
        [-1000.0, -1000.0],
        [10.05, 0.23],
        -602.0,
        [198.0, 0.03],
        100.0,
    );
    pub const MOUNTAINS: Self = Self::preset(
        [-1000.0, -2500.0],
        [1.49, 0.21],
        -2780.0,
        [-1434.0, 0.1],
        27.0,
    );

    const fn preset(
        [room, room_hf]: [f32; 2],
        [decay, decay_hf_ratio]: [f32; 2],
        reflections: f32,
        [reverb, reverb_delay]: [f32; 2],
        diffusion: f32,
    ) -> Self {
        Self {
            dry: 0.0,
            room,
            room_hf,
            decay,
            decay_hf_ratio,
            reflections,
            reflections_delay: 0.0,
            reverb,
            reverb_delay,
            diffusion,
            density: 100.0,
            hf_edge: 5000.0,
        }
    }
}

/// Hundredths of a decibel as a factor.
fn factor(level: f32) -> f64 {
    10.0_f64.powf(f64::from(level) / 2000.0)
}

/// What a filter `last += (1 - share) * (now - last)` has to keep of its last value so that
/// tones of this pitch are `gain` times as loud behind it.
fn share_to_keep(gain: f64, edge: f32, rate: f64) -> f64 {
    if gain >= 1.0 {
        return 0.0;
    }
    let power = gain * gain;
    let a = power - 1.0;
    let b = 2.0 * (1.0 - (TAU * f64::from(edge) / rate).cos() * power);
    let root = (b * b - 4.0 * a * a).max(0.0).sqrt();
    ((root - b) / (2.0 * a)).clamp(0.0, DULLEST)
}

/// Keeps the last values of something. Several of them share one clock.
struct Ring<T> {
    values: Vec<T>,
    mask: usize,
}

impl<T: Copy + Default> Ring<T> {
    /// It reaches back at least so many samples.
    fn new(reach: usize) -> Self {
        let length = (reach + 1).next_power_of_two();
        Self {
            values: vec![T::default(); length],
            mask: length - 1,
        }
    }

    /// The value from `back` samples ago.
    fn at(&self, now: usize, back: usize) -> T {
        self.values[now.wrapping_sub(back) & self.mask]
    }

    fn set(&mut self, now: usize, value: T) {
        let place = now & self.mask;
        self.values[place] = value;
    }
}

/// What follows from the settings for one number of samples per second. Delays are in samples.
struct Plan {
    dry: f32,
    /// How fast the filter in front of everything follows, for the level of the high tones.
    opens: f32,
    early_delay: usize,
    early_level: f32,
    smears: [usize; 2],
    echoes: [usize; LINES],
    entries: [usize; LINES],
    late_level: f32,
    lengths: [usize; LINES],
    taps: [usize; LINES],
    /// What is left of the sound after one way through its line.
    remains: [f32; LINES],
    /// How fast the filters in the lines follow, for the decay of the high tones.
    bright: [f32; LINES],
    /// How the lines are mixed: each takes this much of its partner, and then all get as loud
    /// as they were.
    blend: f32,
    settle: f32,
}

impl Plan {
    fn new(acoustics: &Acoustics, rate: u32) -> Self {
        let rate = f64::from(rate);
        let all = [0, 1, 2, 3, 4, 5, 6, 7];
        // The original calculates with less precision here, cuts off what is behind the point and
        // then takes one off.
        let samples = |seconds: f64| ((seconds as f32 * rate as f32) as usize).max(1) - 1;
        let rounded = |seconds: f64| ((seconds * rate + 0.5) as usize).max(1) - 1;
        let grown = |first: f64, growth: f64, line: usize| first * growth.powi(line as i32);
        // Both parts are spread over so many lines.
        let spread = (LINES as f64).sqrt();

        let share = f64::from(acoustics.density) / 100.0;
        let density = LEAST_DENSITY + (1.0 - LEAST_DENSITY) * share.powi(3);
        let shortest = SHORTEST_LINE * density.clamp(LEAST_DENSITY, 1.0);
        let seconds = all.map(|line| grown(shortest, LINE_GROWTH, line));
        let decay = f64::from(acoustics.decay);
        let remains = seconds.map(|seconds| 10.0_f64.powf(DECAYED * seconds / decay));
        let duller = 1.0 / f64::from(acoustics.decay_hf_ratio) - 1.0;
        let bright = seconds.map(|seconds| {
            let gain = 10.0_f64.powf(DECAYED * seconds / decay * duller);
            1.0 - share_to_keep(gain, acoustics.hf_edge, rate)
        });
        // The longer a sound goes round in the lines, the more of it is there at once.
        let power: f64 = remains.iter().map(|gain| gain * gain).sum();
        let settled = (1.0 - power / LINES as f64).max(0.0).sqrt();

        let early = f64::from(acoustics.reflections_delay);
        let late = early + f64::from(acoustics.reverb_delay);
        let turn = acoustics.diffusion / 100.0 * FRAC_PI_4;
        Self {
            dry: factor(acoustics.dry) as f32,
            opens: (1.0 - share_to_keep(factor(acoustics.room_hf / 2.0), acoustics.hf_edge, rate))
                as f32,
            early_delay: samples(early),
            early_level: (factor(acoustics.room + acoustics.reflections) / spread) as f32,
            smears: SMEARS.map(samples),
            echoes: all.map(|echo| match echo {
                0 => 0,
                _ => samples(grown(FIRST_ECHO, ECHO_GROWTH, echo - 1)),
            }),
            entries: all.map(|line| match line {
                0 => samples(late),
                _ => samples(late + grown(SECOND_ENTRY, ENTRY_GROWTH, line - 1)),
            }),
            late_level: (factor(acoustics.room + acoustics.reverb) * settled / spread) as f32,
            lengths: seconds.map(rounded),
            taps: all.map(|line| rounded(grown(FIRST_TAP, TAP_GROWTH, line))),
            remains: remains.map(|gain| gain as f32),
            bright: bright.map(|share| share as f32),
            blend: turn.tan(),
            settle: turn.cos().powi(3),
        }
    }
}

fn longest(delays: &[usize]) -> usize {
    delays.iter().copied().max().unwrap_or(0)
}

/// One such effect at work.
pub struct Reverb {
    plan: Plan,
    now: usize,
    dulled: [f32; 2],
    sound: Ring<f32>,
    smeared: [Ring<f32>; 2],
    reflections: Ring<f32>,
    damped: [f32; LINES],
    lines: Ring<[f32; LINES]>,
}

impl Reverb {
    pub fn new(acoustics: &Acoustics, rate: u32) -> Self {
        let plan = Plan::new(acoustics, rate);
        Self {
            now: 0,
            dulled: [0.0; 2],
            sound: Ring::new(plan.early_delay.max(longest(&plan.entries))),
            smeared: plan.smears.map(Ring::new),
            reflections: Ring::new(longest(&plan.echoes)),
            damped: [0.0; LINES],
            lines: Ring::new(longest(&plan.lengths).max(longest(&plan.taps))),
            plan,
        }
    }

    /// The next sample of both channels with everything that is heard of the ones before.
    pub fn pass(&mut self, [left, right]: [f32; 2]) -> [f32; 2] {
        let plan = &self.plan;
        let now = self.now;
        self.now = now.wrapping_add(1);
        // Both channels go into the room together.
        let [first, second] = &mut self.dulled;
        *first += plan.opens * (left + right + WHISPER - *first);
        *second += plan.opens * (*first - *second);
        self.sound.set(now, *second);

        let mut echo = plan.early_level * self.sound.at(now, plan.early_delay);
        for (ring, delay) in self.smeared.iter_mut().zip(plan.smears) {
            let later = ring.at(now, delay) - SMEAR * echo;
            ring.set(now, SMEAR * later + echo);
            echo = later;
        }
        self.reflections.set(now, echo);

        let mut flow = [0.0_f32; LINES];
        for (line, flow) in flow.iter_mut().enumerate() {
            let back = plan.remains[line] * self.lines.at(now, plan.lengths[line])[line];
            let fresh = plan.late_level * self.sound.at(now, plan.entries[line]);
            let damped = &mut self.damped[line];
            *damped += plan.bright[line] * (plan.settle * (back + fresh) - *damped);
            *flow = *damped;
        }
        for distance in [1, 2, 4] {
            flow = array::from_fn(|line| {
                let partner = plan.blend * flow[line ^ distance];
                let is_first = line & distance == 0;
                flow[line] + if is_first { partner } else { -partner }
            });
        }
        // Whatever comes out of a line goes on in the one before it.
        let turned = array::from_fn(|line| flow[(line + 1) % LINES]);
        self.lines.set(now, turned);

        let mut sides = [plan.dry * left, plan.dry * right];
        for line in 0..LINES {
            sides[line % 2] += self.reflections.at(now, plan.echoes[line])
                + self.lines.at(now, plan.taps[line])[line];
        }
        sides
    }
}

/// The reverberation of one `AudioSource`, for everything that it plays.
///
/// The original switches the filters of a source off while it plays nothing
/// (`m_VirtualizeEffects`, `AudioSource::Update` `0xABEE90`), and they keep what they have heard.
/// So a sound does not ring out after its clip has ended, but the next one of the same source
/// begins with the rest of it.
#[derive(Clone)]
pub struct Echo(Arc<Room>);

struct Room {
    acoustics: Acoustics,
    /// Number of the last sound that has come in.
    guest: AtomicU32,
    reverb: Mutex<Reverb>,
}

impl Echo {
    pub fn new(acoustics: Acoustics, rate: u32) -> Self {
        Self(Arc::new(Room {
            acoustics,
            guest: AtomicU32::new(0),
            reverb: Mutex::new(Reverb::new(&acoustics, rate)),
        }))
    }

    /// The source begins with another sound. What it played before is cut off, and if that still
    /// fades, it does so without the room.
    pub fn enter(&self) -> u32 {
        self.0.guest.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn pass(&self, guest: u32, sound: [f32; 2]) -> [f32; 2] {
        let mut reverb = self.0.reverb.lock().unwrap_or_else(PoisonError::into_inner);
        if guest == self.0.guest.load(Ordering::Relaxed) {
            reverb.pass(sound)
        } else {
            sound.map(|side| reverb.plan.dry * side)
        }
    }
}

impl fmt::Debug for Echo {
    fn fmt(&self, text: &mut fmt::Formatter) -> fmt::Result {
        self.0.acoustics.fmt(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// The room loop of the glass maps.
    const HALLWAY: Acoustics = Acoustics::preset(
        [-1000.0, -300.0],
        [1.49, 0.59],
        -1219.0,
        [441.0, 0.011],
        100.0,
    );

    /// What comes back from a click in the left channel, without the click.
    fn answer(acoustics: &Acoustics, seconds: f32) -> Vec<[f32; 2]> {
        let mut reverb = Reverb::new(acoustics, RATE);
        reverb.plan.dry = 0.0;
        (0..(seconds * RATE as f32) as usize)
            .map(|sample| reverb.pass([f32::from(u8::from(sample == 0)), 0.0]))
            .collect()
    }

    fn energy(sound: &[[f32; 2]]) -> f64 {
        let samples = sound.as_flattened().iter();
        samples.map(|sample| f64::from(*sample).powi(2)).sum()
    }

    /// The function of the original (`0x1118DC0`) got the same click, and these are the
    /// greatest value and the energy of the first half second of its answer.
    #[test]
    fn it_answers_as_the_original_does() {
        // The only one with numbers of its own.
        let statue = Acoustics::preset(
            [-716.0, -2355.0],
            [2.18, 0.498],
            -2560.0,
            [430.0, 0.0619],
            79.0,
        );
        for (acoustics, greatest, strength) in [
            (Acoustics::ARENA, 0.005_977_307, 0.008_133_343),
            (Acoustics::CAVE, 0.022_188_915, 0.070_947_83),
            (Acoustics::HANGAR, 0.006_638_723, 0.009_778_362),
            (Acoustics::ROOM, 0.011_900_777, 0.013_232_628),
            (Acoustics::MOUNTAINS, 0.000_826_745_35, 0.000_067_139_554),
            (statue, 0.007_944_34, 0.019_454_949),
            (HALLWAY, 0.017_584_458, 0.036_798_39),
        ] {
            let sound = answer(&acoustics, 0.5);
            let samples = sound.as_flattened().iter();
            let loudest = samples.fold(0.0_f32, |most, sample| most.max(sample.abs()));
            assert!(
                (loudest / greatest - 1.0).abs() < 1e-4,
                "{loudest}: {acoustics:?}"
            );
            let energy = energy(&sound);
            assert!(
                (energy / strength - 1.0).abs() < 1e-4,
                "{energy}: {acoustics:?}"
            );
        }
    }

    /// Seconds in which the reverberation gets 60 dB quieter, from its fall between two times.
    fn decay(sound: &[[f32; 2]], from: f32, to: f32) -> f64 {
        let rest = |second: f32| energy(&sound[(second * RATE as f32) as usize..]);
        let fall = 10.0 * (rest(from) / rest(to)).log10();
        60.0 * f64::from(to - from) / fall
    }

    #[test]
    fn it_fades_as_fast_as_it_should() {
        // High tones fade faster, and there are fewer and fewer of them. Without them all fade
        // in the time that is asked for.
        for acoustics in [Acoustics::ARENA, HALLWAY, Acoustics::MOUNTAINS] {
            let seconds = acoustics.decay;
            let bright = Acoustics {
                room_hf: 0.0,
                decay_hf_ratio: 1.0,
                ..acoustics
            };
            let sound = answer(&bright, 2.0 * seconds);
            let measured = decay(&sound, 0.3 * seconds, 0.9 * seconds);
            let share = measured / f64::from(seconds);
            assert!((share - 1.0).abs() < 0.06, "{measured} s, not {seconds} s");
        }
    }

    #[test]
    fn a_room_waits_for_the_next_sound_of_its_source() {
        let echo = Echo::new(HALLWAY, RATE);
        let mut alone = Reverb::new(&HALLWAY, RATE);
        let first = echo.enter();
        for sample in 0..4000 {
            let click = [f32::from(u8::from(sample == 0)), 0.0];
            assert_eq!(echo.pass(first, click), alone.pass(click));
        }
        // The next sound begins with the rest of the first one, which has left the room.
        let second = echo.clone().enter();
        for _ in 0..4000 {
            assert_eq!(echo.pass(first, [0.5; 2]), [0.5; 2]);
            assert_eq!(echo.pass(second, [0.0; 2]), alone.pass([0.0; 2]));
        }
    }
}
