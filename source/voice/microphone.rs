//! Records the own voice and packs it for sending.
//!
//! As in the original the microphone is open for as long as the player can take part in the
//! voice chat, so that the filters know the room and the voice before the first word. What it
//! hears stays in this module until the player is on air. When the system uses another
//! microphone by default, this program changes over to it. The original begins anew whenever
//! Unity reports another sound device (`0x130FA10`) and when the recording has stopped
//! (`0x131C390`).

use super::babble::babble;
use super::clean::{BLOCK, Cleaner};
use super::resample::Resampler;
use super::speech::{FRAME, Packer, RATE};
use bevy::log::{info, warn};
#[cfg(windows)]
use cpal::platform::DeviceInner;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig, StreamError};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// A gap in the recording that is longer than this (in seconds) is filled with silence,
/// because the listeners take the number of a piece for its time.
const GAP: f64 = 0.1;
/// Beyond this the numbers are only skipped, because the listeners have closed the speech by
/// then. A computer that has slept leaves hours behind.
const LONGEST_GAP: f64 = 2.0;
/// Samples from before the player was on air that are sent, too, if the voice itself has
/// opened the way (80 ms). It takes 30 ms to be sure of a voice.
const HEAD: usize = 2 * FRAME;
/// So many pieces wait to be sent. Older ones would come too late anyway.
const MOST_PIECES: usize = 25;
/// How often the thread looks whether the microphone is still wanted, and whether the system
/// uses another one by now.
const LOOK_AROUND: Duration = Duration::from_millis(200);
const LOOK_FOR_ANOTHER: Duration = Duration::from_secs(2);
/// A device that has recorded nothing for so long, not even silence, has died without saying so.
const STILL: Duration = Duration::from_secs(5);
/// Seconds that a microphone that does not exist speaks, and that it is silent.
const TURN: f64 = 3.0;

/// What the player wants, and what the microphone has heard.
#[derive(Default)]
struct Desk {
    is_on_air: AtomicBool,
    /// The voice has opened the way, and not a key.
    keeps_head: AtomicBool,
    has_voice: AtomicBool,
    is_broken: AtomicBool,
    pieces: Mutex<Pieces>,
}

impl Desk {
    fn pieces(&self) -> MutexGuard<'_, Pieces> {
        self.pieces.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Pieces of speech in the order of their recording.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pieces {
    /// The microphone has been opened since the last time. Nobody has counted how long that
    /// took, so nothing before them belongs to the same speech.
    pub is_new: bool,
    /// So many before them have been given up.
    pub skipped: u16,
    pub sounds: Vec<Vec<u8>>,
}

impl Pieces {
    fn push(&mut self, sound: Vec<u8>) {
        if self.sounds.len() == MOST_PIECES {
            self.sounds.remove(0);
            self.skipped = self.skipped.wrapping_add(1);
        }
        self.sounds.push(sound);
    }

    /// Only counts them, so that whatever comes after them keeps its time.
    pub fn give_up(&mut self) {
        self.skipped = self.skipped.wrapping_add(self.sounds.len() as u16);
        self.sounds.clear();
    }
}

/// The microphone that the system uses by default. It is closed when this is dropped.
pub struct Microphone(Arc<Desk>);

impl Microphone {
    /// Opens it in a thread of its own, because that can take a moment.
    pub fn open() -> Self {
        Self::start(listen)
    }

    /// One that only exists in this program and speaks by itself. No device is asked.
    pub fn pretend() -> Self {
        Self::start(pretend)
    }

    fn start(listen: fn(&Arc<Desk>) -> Result<(), String>) -> Self {
        let desk = Arc::new(Desk::default());
        let own = desk.clone();
        let thread = thread::Builder::new().name("microphone".into());
        let result = thread.spawn(move || {
            while Arc::strong_count(&own) > 1 {
                own.has_voice.store(false, Ordering::Relaxed);
                let mut pieces = own.pieces();
                pieces.give_up();
                pieces.is_new = true;
                drop(pieces);
                // Devices can deliver anything, and the codec was translated from C, so a
                // mistake in it is a panic.
                let result = catch_unwind(AssertUnwindSafe(|| listen(&own)));
                if let Err(problem) = result.unwrap_or_else(|_| Err("this program failed".into())) {
                    warn!("Voice chat: the microphone does not work: {problem}");
                    own.is_broken.store(true, Ordering::Relaxed);
                    break;
                }
            }
        });
        if result.is_err() {
            desk.is_broken.store(true, Ordering::Relaxed);
        }
        Self(desk)
    }

    /// There is none, or it has been taken away.
    pub fn is_broken(&self) -> bool {
        self.0.is_broken.load(Ordering::Relaxed)
    }

    /// Whether somebody speaks into it right now.
    pub fn has_voice(&self) -> bool {
        self.0.has_voice.load(Ordering::Relaxed)
    }

    /// Pieces are only made for a player who is on air. The first one begins at this moment,
    /// or a little earlier if it is the voice that has opened the way.
    pub fn set_on_air(&self, is_on_air: bool, by_voice: bool) {
        self.0.keeps_head.store(by_voice, Ordering::Relaxed);
        self.0.is_on_air.store(is_on_air, Ordering::Relaxed);
    }

    /// Everything that has been packed since the last time.
    pub fn take(&self) -> Pieces {
        std::mem::take(&mut self.0.pieces())
    }
}

/// What the device has recorded, and when it has said so.
type Delivery = (Instant, Vec<f32>);

fn default_device() -> Option<Device> {
    cpal::default_host().default_input_device()
}

/// What the system calls the microphone that this program would use. This does not open it.
pub fn name() -> Option<String> {
    default_device().as_ref().map(name_of)
}

/// The name that the system shows for a sound device.
pub fn name_of(device: &Device) -> String {
    let Ok(description) = device.description() else {
        return "without a name".into();
    };
    // On Windows the first one only says what kind of device it is.
    let whole = description.extended().first();
    whole.map_or(description.name(), String::as_str).into()
}

/// Whether two of them are the same device. Their ids would tell that as well, but `cpal` never
/// frees the text that it gets from Windows for one.
#[cfg(windows)]
pub fn is_same(one: &Device, other: &Device) -> bool {
    let DeviceInner::Wasapi(one) = one.as_inner();
    let DeviceInner::Wasapi(other) = other.as_inner();
    one == other
}

/// Whether two of them are the same device.
#[cfg(not(windows))]
pub fn is_same(one: &Device, other: &Device) -> bool {
    match (one.id(), other.id()) {
        (Ok(one), Ok(other)) => one == other,
        _ => true,
    }
}

/// Runs until nobody holds the other end of `desk`, or until the system uses another
/// microphone by default.
fn listen(desk: &Arc<Desk>) -> Result<(), String> {
    let (sender, sounds) = channel();
    let (failure, failures) = channel();
    let device = default_device().ok_or("there is none")?;
    let (stream, rate) = start(&device, sender, failure)?;
    let mut recorder = Recorder::new(rate);
    let begin = Instant::now();
    let (mut heard, mut looked) = (begin, begin);
    while Arc::strong_count(desk) > 1 {
        if let Ok(problem) = failures.try_recv() {
            return Err(problem);
        }
        match sounds.recv_timeout(LOOK_AROUND) {
            Ok((moment, sound)) => {
                heard = moment;
                let moment = moment.saturating_duration_since(begin).as_secs_f64();
                recorder.record(desk, moment, &sound);
            }
            Err(RecvTimeoutError::Timeout) if heard.elapsed() > STILL => {
                return Err("it does not record anything".into());
            }
            Err(RecvTimeoutError::Timeout) => desk.has_voice.store(false, Ordering::Relaxed),
            Err(RecvTimeoutError::Disconnected) => {
                let problem = failures.try_recv();
                return Err(problem.unwrap_or_else(|_| "it has ended".into()));
            }
        }
        if looked.elapsed() > LOOK_FOR_ANOTHER {
            looked = Instant::now();
            if default_device().is_some_and(|default| !is_same(&default, &device)) {
                break;
            }
        }
    }
    drop(stream);
    Ok(())
}

/// Speaks and is silent in turns, for [`TURN`] seconds each.
fn pretend(desk: &Arc<Desk>) -> Result<(), String> {
    let speech = babble(TURN as f32, 140.0);
    let mut recorder = Recorder::new(RATE as u32);
    let begin = Instant::now();
    let mut blocks = 0;
    while Arc::strong_count(desk) > 1 {
        let moment = (blocks * BLOCK) as f64 / RATE as f64;
        if begin.elapsed().as_secs_f64() < moment {
            thread::sleep(Duration::from_millis(5));
            continue;
        }
        let place = blocks * BLOCK % (2 * speech.len());
        let sound = speech.get(place..place + BLOCK);
        recorder.record(desk, moment, sound.unwrap_or(&[0.0; BLOCK]));
        blocks += 1;
    }
    Ok(())
}

/// Lets the device record, and gives its samples per second.
fn start(
    device: &Device,
    sounds: Sender<Delivery>,
    failures: Sender<String>,
) -> Result<(Stream, u32), String> {
    let format = device.default_input_config();
    let format = format.map_err(|error| error.to_string())?;
    info!(
        "Voice chat: listening to the microphone \"{}\", {} Hz, {} channels, {}",
        name_of(device),
        format.sample_rate(),
        format.channels(),
        format.sample_format()
    );
    let open = match format.sample_format() {
        SampleFormat::F32 => open::<f32>,
        SampleFormat::I16 => open::<i16>,
        SampleFormat::I24 => open::<cpal::I24>,
        SampleFormat::I32 => open::<i32>,
        SampleFormat::U8 => open::<u8>,
        SampleFormat::U16 => open::<u16>,
        SampleFormat::F64 => open::<f64>,
        other => return Err(format!("its samples are {other}")),
    };
    let stream = open(device, &format.config(), sounds, failures)?;
    stream.play().map_err(|error| error.to_string())?;
    Ok((stream, format.sample_rate()))
}

fn open<T: SizedSample>(
    device: &Device,
    format: &StreamConfig,
    sounds: Sender<Delivery>,
    failures: Sender<String>,
) -> Result<Stream, String>
where
    f32: FromSample<T>,
{
    let channels = usize::from(format.channels.max(1));
    let hear = move |samples: &[T], _: &_| {
        // Fails only when the thread has ended.
        let _ = sounds.send((Instant::now(), mix(samples, channels)));
    };
    let fail = move |error: StreamError| {
        // Some sound is missing then, which the recorder notices by itself.
        if !matches!(error, StreamError::BufferUnderrun) {
            let _ = failures.send(error.to_string());
        }
    };
    let stream = device.build_input_stream(format, hear, fail, None);
    stream.map_err(|error| error.to_string())
}

/// One channel out of all. A single sample that is not a number would stay in the filters for
/// ever.
fn mix<T: SizedSample>(samples: &[T], channels: usize) -> Vec<f32>
where
    f32: FromSample<T>,
{
    let moments = samples.chunks_exact(channels);
    moments
        .map(|moment| {
            let sum: f32 = moment.iter().map(|&sample| f32::from_sample_(sample)).sum();
            let sample = sum / channels as f32;
            if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        })
        .collect()
}

/// Makes pieces of speech out of a recording.
struct Recorder {
    resampler: Resampler,
    cleaner: Cleaner,
    /// Sound with [`RATE`] that does not fill a block yet.
    rest: Vec<f32>,
    /// The end of the clean sound while the player is not on air.
    head: Vec<f32>,
    speech: Option<Speech>,
}

/// The time that the player is on air.
struct Speech {
    since: f64,
    /// Samples since then.
    recorded: usize,
    /// The listeners begin with a new decoder, and so this is a new encoder.
    packer: Packer,
    /// Clean sound that does not fill a piece yet.
    sound: Vec<f32>,
}

impl Recorder {
    fn new(rate: u32) -> Self {
        Self {
            resampler: Resampler::new(rate, RATE as u32),
            cleaner: Cleaner::default(),
            rest: Vec::new(),
            head: Vec::new(),
            speech: None,
        }
    }

    /// Takes what has been recorded until `moment` (in seconds).
    fn record(&mut self, desk: &Desk, moment: f64, sound: &[f32]) {
        let sound = self.resampler.resample(sound);
        if let Some(speech) = &mut self.speech {
            speech.recorded += sound.len();
            let missing = moment - speech.since - speech.recorded as f64 / RATE as f64;
            if missing > LONGEST_GAP {
                let mut pieces = desk.pieces();
                pieces.give_up();
                let missing = (missing * RATE as f64 / FRAME as f64) as u64;
                pieces.skipped = pieces.skipped.wrapping_add(missing as u16);
                self.speech = None;
            } else if missing > GAP {
                let missing = (missing * RATE as f64) as usize;
                speech.recorded += missing;
                self.rest.resize(self.rest.len() + missing, 0.0);
            }
        }
        self.rest.extend(sound);
        let rest = std::mem::take(&mut self.rest);
        let (blocks, rest) = rest.as_chunks::<BLOCK>();
        for block in blocks {
            let mut block = *block;
            let has_voice = self.cleaner.clean(&mut block);
            desk.has_voice.store(has_voice, Ordering::Relaxed);
            self.follow(desk, moment, &block);
        }
        self.rest.extend(rest);
    }

    /// Packs the next clean sound if somebody wants to hear it.
    fn follow(&mut self, desk: &Desk, moment: f64, block: &[f32]) {
        if !desk.is_on_air.load(Ordering::Relaxed) {
            self.speech = None;
            self.head.extend(block);
            let surplus = self.head.len().saturating_sub(HEAD);
            self.head.drain(..surplus);
            return;
        }
        let head = std::mem::take(&mut self.head);
        let speech = self.speech.get_or_insert_with(|| Speech {
            since: moment,
            recorded: 0,
            packer: Packer::default(),
            sound: if desk.keeps_head.load(Ordering::Relaxed) {
                head
            } else {
                Vec::new()
            },
        });
        speech.sound.extend(block);
        if speech.sound.len() >= FRAME {
            let rest = speech.sound.split_off(FRAME);
            let sound = std::mem::replace(&mut speech.sound, rest);
            if let Some(piece) = speech.packer.pack(&sound) {
                desk.pieces().push(piece);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::speech::Unpacker;
    use super::super::wire::Packing;
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// A microphone that only exists here. The tests never open a real one.
    struct Scene {
        microphone: Microphone,
        recorder: Recorder,
        now: f64,
    }

    impl Scene {
        fn new(rate: u32) -> Self {
            Self {
                microphone: Microphone(Arc::new(Desk::default())),
                recorder: Recorder::new(rate),
                now: 5.0,
            }
        }

        /// The device records 10 ms at a time.
        fn record(&mut self, sound: &[f32], rate: usize) {
            for sound in sound.chunks(rate / 100) {
                self.now += sound.len() as f64 / rate as f64;
                self.recorder.record(&self.microphone.0, self.now, sound);
            }
        }

        /// Everything that is sent, if the program looks after every delivery.
        fn send(&mut self, sound: &[f32], rate: usize) -> Vec<Vec<u8>> {
            let deliveries = sound.chunks(rate / 100);
            deliveries
                .flat_map(|sound| {
                    self.record(sound, rate);
                    self.microphone.take().sounds
                })
                .collect()
        }
    }

    fn loudest(piece: &[f32]) -> f32 {
        piece
            .iter()
            .fold(0.0, |most, sample| most.max(sample.abs()))
    }

    fn unpack(pieces: &[Vec<u8>]) -> Vec<f32> {
        let mut unpacker = Unpacker::new(Packing::OPUS).unwrap();
        pieces
            .iter()
            .flat_map(|piece| unpacker.unpack(piece))
            .collect()
    }

    #[test]
    fn nothing_leaves_before_the_player_is_on_air() {
        let mut scene = Scene::new(RATE as u32);
        let speech = babble(1.0, 150.0);
        assert_eq!(scene.send(&speech, RATE).len(), 0);
        assert!(scene.microphone.has_voice());

        scene.microphone.set_on_air(true, false);
        // One for every 40 ms.
        assert_eq!(scene.send(&speech[..RATE / 2], RATE).len(), 12);
        scene.microphone.set_on_air(false, false);
        assert_eq!(scene.send(&speech[..RATE / 2], RATE).len(), 0);
    }

    #[test]
    fn a_key_sends_nothing_from_before_and_a_voice_its_beginning() {
        for (by_voice, pieces) in [(false, 5), (true, 7)] {
            let mut scene = Scene::new(RATE as u32);
            scene.record(&babble(1.1, 150.0), RATE);
            scene.microphone.set_on_air(true, by_voice);
            let sent = scene.send(&vec![0.0; RATE / 5], RATE);
            assert_eq!(sent.len(), pieces, "{by_voice}");
            let sound = unpack(&sent);
            // The filters are 10 ms late.
            let begin = loudest(&sound[FRAME / 2..FRAME]);
            assert_eq!(begin > 0.1, by_voice, "{begin}");
        }
    }

    #[test]
    fn any_device_gives_the_same_number_of_pieces() {
        for rate in [16_000, 44_100, 96_000] {
            let mut scene = Scene::new(rate);
            scene.microphone.set_on_air(true, false);
            let rate = rate as usize;
            let pieces = scene.send(&vec![0.1; 2 * rate], rate).len();
            assert!((49..=50).contains(&pieces), "{rate}: {pieces}");
        }
    }

    #[test]
    fn a_gap_in_the_recording_becomes_silence() {
        let mut scene = Scene::new(RATE as u32);
        scene.microphone.set_on_air(true, false);
        let speech = babble(0.4, 150.0);
        let mut pieces = scene.send(&speech, RATE);
        scene.now += 0.4;
        pieces.extend(scene.send(&speech, RATE));
        assert!((29..=30).contains(&pieces.len()), "{}", pieces.len());
        let sound = unpack(&pieces);
        let second = |from: f32, to: f32| {
            loudest(&sound[(from * RATE as f32) as usize..(to * RATE as f32) as usize])
        };
        assert!(second(0.1, 0.4) > 0.1 && second(0.9, 1.1) > 0.1);
        assert!(second(0.5, 0.75) < 0.02, "{}", second(0.5, 0.75));
    }

    #[test]
    fn a_computer_that_has_slept_does_not_send_its_dreams() {
        let mut scene = Scene::new(RATE as u32);
        scene.microphone.set_on_air(true, false);
        let speech = babble(0.4, 150.0);
        scene.record(&speech, RATE);
        scene.now += 3600.0;
        scene.record(&speech, RATE);
        let pieces = scene.microphone.take();
        assert!((9..=10).contains(&pieces.sounds.len()));
        let hour = 3600 * 25;
        let skipped = pieces.skipped.wrapping_sub(hour as u16);
        assert!((9..=11).contains(&skipped), "{skipped}");
    }

    #[test]
    fn a_program_that_hangs_does_not_send_everything_later() {
        let mut scene = Scene::new(RATE as u32);
        scene.microphone.set_on_air(true, false);
        scene.record(&vec![0.0; 3 * RATE], RATE);
        let pieces = scene.microphone.take();
        assert_eq!(pieces.sounds.len(), MOST_PIECES);
        assert_eq!(usize::from(pieces.skipped), 75 - MOST_PIECES);
        assert_eq!(scene.microphone.take(), Pieces::default());

        let mut pieces = pieces;
        pieces.give_up();
        assert_eq!((pieces.skipped, pieces.sounds.len()), (75, 0));
    }

    #[test]
    fn a_microphone_is_opened_again_until_it_fails() {
        static TIMES: AtomicUsize = AtomicUsize::new(0);
        let wait = |microphone: Microphone| {
            let begin = Instant::now();
            while !microphone.is_broken() {
                assert!(
                    begin.elapsed() < Duration::from_secs(30),
                    "it goes on for ever"
                );
                thread::sleep(Duration::from_millis(1));
            }
            microphone.take()
        };
        // The system uses another one by default, and then there is none any more.
        let pieces = wait(Microphone::start(|desk| {
            let mut pieces = desk.pieces();
            assert!(pieces.is_new && pieces.sounds.is_empty());
            pieces.push(vec![1]);
            pieces.is_new = false;
            if TIMES.fetch_add(1, Ordering::Relaxed) < 2 {
                Ok(())
            } else {
                Err("there is none".into())
            }
        }));
        assert_eq!(TIMES.load(Ordering::Relaxed), 3);
        assert_eq!((pieces.skipped, pieces.sounds), (2, vec![vec![1]]));
        wait(Microphone::start(|_| panic!("on purpose")));
    }

    #[test]
    fn all_channels_become_one() {
        assert_eq!(mix(&[0.5_f32, -0.5, 1.0, 0.0], 2), [0.0, 0.5]);
        assert_eq!(mix(&[i16::MIN, 0], 1), [-1.0, 0.0]);
        assert_eq!(mix(&[128_u8, 0, 128], 1), [0.0, -1.0, 0.0]);
        let nonsense = [f32::NAN, f32::INFINITY, -1e20, 0.25];
        assert_eq!(mix(&nonsense, 1), [0.0, 0.0, -1.0, 0.25]);
    }
}
