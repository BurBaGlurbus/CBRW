//! The loudspeaker, in the place of Bevy's own.
//!
//! Bevy opens the sound device once, when the program starts, and plays into nothing as soon as
//! that device vanishes. A headset that is unplugged does so, and one with Bluetooth may do so
//! whenever its microphone is opened or closed, which is what the voice chat does. The engine of
//! the original changes over to the new device by itself.
//!
//! Here all sounds go into a mixer that belongs to the program, and the device that the system
//! uses by default reads it. When that is another one, the sounds go on where they were.

use bevy::{
    audio::{GlobalVolume, PlaybackMode},
    prelude::*,
};
use cpal::{
    DeviceId, StreamError,
    traits::{DeviceTrait, HostTrait},
};
use fps_controller::voice::microphone::name_of;
use rodio::{
    DeviceSinkBuilder, DeviceSinkError, MixerDeviceSink, Player, Source,
    mixer::{Mixer, MixerSource, mixer},
};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    num::{NonZeroU16, NonZeroU32},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const MONO: NonZeroU16 = NonZeroU16::new(1).unwrap();
const STEREO: NonZeroU16 = NonZeroU16::new(2).unwrap();
/// Samples per second if there is no device that prefers others.
const RATE: NonZeroU32 = NonZeroU32::new(48_000).unwrap();
/// So many samples are mixed at once (2.7 ms).
const BLOCK: usize = 256;
/// How often somebody looks whether the device still works and is the right one.
const LOOK_AROUND: Duration = Duration::from_secs(1);
/// A device that has not asked for sound for so long has died without saying so.
const STILL: Duration = Duration::from_secs(3);

/// Everything that is played right now.
struct Desk {
    mixer: Mixer,
    sounds: Mutex<MixerSource>,
    rate: NonZeroU32,
    is_open: AtomicBool,
    /// Since the last look.
    is_read: AtomicBool,
}

impl Desk {
    fn new(rate: NonZeroU32) -> Self {
        let (mixer, sounds) = mixer(STEREO, rate);
        Self {
            mixer,
            sounds: Mutex::new(sounds),
            rate,
            is_open: AtomicBool::new(false),
            is_read: AtomicBool::new(false),
        }
    }

    fn read(&self, block: &mut [f32; BLOCK]) {
        self.is_read.store(true, Ordering::Relaxed);
        let mut sounds = self.sounds.lock().unwrap_or_else(PoisonError::into_inner);
        // The mixer has nothing to give while nobody plays.
        block.fill_with(|| sounds.next().unwrap_or_default());
    }
}

/// Reads the mixer for a device, until the program ends.
struct Tap {
    desk: Weak<Desk>,
    rate: NonZeroU32,
    is_mono: bool,
    block: [f32; BLOCK],
    place: usize,
}

impl Tap {
    fn new(desk: &Arc<Desk>, channels: NonZeroU16) -> Self {
        Self {
            desk: Arc::downgrade(desk),
            rate: desk.rate,
            is_mono: channels == MONO,
            block: [0.0; BLOCK],
            place: BLOCK,
        }
    }

    fn read(&mut self) -> Option<f32> {
        if self.place == BLOCK {
            self.desk.upgrade()?.read(&mut self.block);
            self.place = 0;
        }
        self.place += 1;
        Some(self.block[self.place - 1])
    }
}

impl Iterator for Tap {
    type Item = f32;

    /// `rodio` would leave out the right side for a device with one channel, for example that of
    /// a headset whose microphone is open.
    fn next(&mut self) -> Option<f32> {
        let sample = self.read()?;
        if self.is_mono {
            Some(0.5 * (sample + self.read()?))
        } else {
            Some(sample)
        }
    }
}

impl Source for Tap {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> NonZeroU16 {
        if self.is_mono { MONO } else { STEREO }
    }

    fn sample_rate(&self) -> NonZeroU32 {
        self.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// A sound device that is open.
struct Device {
    id: Option<DeviceId>,
    has_failed: Arc<AtomicBool>,
    /// When it was last seen to play.
    moment: Instant,
    _stream: MixerDeviceSink,
}

fn default_device() -> Option<cpal::Device> {
    cpal::default_host().default_output_device()
}

impl Device {
    fn open(desk: &Arc<Desk>) -> Result<Self, DeviceSinkError> {
        let device = default_device().ok_or(DeviceSinkError::NoDevice)?;
        let (id, name) = (device.id().ok(), name_of(&device));
        let has_failed = Arc::new(AtomicBool::new(false));
        let flag = has_failed.clone();
        let fail = move |error: StreamError| {
            if !matches!(error, StreamError::BufferUnderrun) {
                flag.store(true, Ordering::Relaxed);
            }
        };
        let stream = DeviceSinkBuilder::from_device(device)?.with_error_callback(fail);
        let mut stream = stream.open_sink_or_fallback()?;
        stream.log_on_drop(false);
        let channels = stream.config().channel_count();
        stream.mixer().add(Tap::new(desk, channels));
        info!("Sound: playing on \"{name}\", {channels} channels");
        Ok(Self {
            id,
            has_failed,
            moment: Instant::now(),
            _stream: stream,
        })
    }

    /// It does not play any more, or the system uses another one by now.
    fn is_useless(&mut self, desk: &Desk) -> bool {
        if desk.is_read.swap(false, Ordering::Relaxed) {
            self.moment = Instant::now();
        }
        let default = default_device().and_then(|device| device.id().ok());
        self.has_failed.load(Ordering::Relaxed)
            || self.moment.elapsed() > STILL
            || default.is_some_and(|default| self.id.as_ref() != Some(&default))
    }
}

/// Runs until the program ends.
fn keep_open(desk: &Weak<Desk>) {
    let mut device: Option<Device> = None;
    let mut is_known_to_fail = false;
    while let Some(desk) = desk.upgrade() {
        device.take_if(|device| device.is_useless(&desk));
        if device.is_none() {
            device = match Device::open(&desk) {
                Ok(device) => Some(device),
                Err(error) => {
                    if !is_known_to_fail {
                        warn!("Sound: there is no loudspeaker: {error}");
                    }
                    None
                }
            };
            is_known_to_fail = device.is_none();
            desk.is_open.store(device.is_some(), Ordering::Relaxed);
        }
        drop(desk);
        thread::sleep(LOOK_AROUND);
    }
}

/// Begins a WAV file whose length is not known, because the program can end at any moment.
fn begin_recording(path: &str, rate: u32) -> io::Result<BufWriter<File>> {
    let mut file = BufWriter::new(File::create(path)?);
    file.write_all(b"RIFF\xff\xff\xff\xffWAVEfmt \x10\0\0\0")?;
    // Numbers with a point, two channels.
    file.write_all(b"\x03\0\x02\0")?;
    file.write_all(&rate.to_le_bytes())?;
    file.write_all(&(8 * rate).to_le_bytes())?;
    file.write_all(b"\x08\0\x20\0data\xff\xff\xff\xff")?;
    Ok(file)
}

/// Takes the sounds as fast as a device would, and nobody hears them. `--record-sound` keeps
/// them in `target/sound.wav`.
fn pretend(desk: &Weak<Desk>) {
    let begin = Instant::now();
    let mut played = Duration::ZERO;
    let mut block = [0.0; BLOCK];
    let mut recording = std::env::args_os()
        .any(|arg| arg == "--record-sound")
        .then(|| begin_recording("target/sound.wav", RATE.get()));
    while let Some(desk) = desk.upgrade() {
        desk.is_open.store(true, Ordering::Relaxed);
        while played < begin.elapsed() {
            desk.read(&mut block);
            played += Duration::from_secs_f64(0.5 * BLOCK as f64 / f64::from(desk.rate.get()));
            if let Some(Ok(file)) = &mut recording {
                let bytes = block.map(f32::to_le_bytes);
                if let Err(error) = file.write_all(bytes.as_flattened()) {
                    recording = Some(Err(error));
                }
            }
        }
        if let Some(Err(error)) = recording.take_if(|recording| recording.is_err()) {
            warn!("Sound: the recording has failed: {error}");
        }
        drop(desk);
        thread::sleep(Duration::from_millis(5));
    }
}

#[derive(Resource)]
struct Loudspeaker(Arc<Desk>);

impl Loudspeaker {
    /// The device is opened in a thread of its own, because that can take a moment.
    fn new(rate: NonZeroU32, play: fn(&Weak<Desk>)) -> Self {
        let desk = Arc::new(Desk::new(rate));
        let own = Arc::downgrade(&desk);
        let thread = thread::Builder::new().name("loudspeaker".into());
        if let Err(error) = thread.spawn(move || play(&own)) {
            warn!("Sound: there is no loudspeaker: {error}");
        }
        Self(desk)
    }
}

/// Nothing has to be converted twice if the mixer has the rate of the device.
fn usual_rate() -> NonZeroU32 {
    let format = default_device().and_then(|device| device.default_output_config().ok());
    let rate = format.and_then(|format| NonZeroU32::new(format.sample_rate()));
    rate.unwrap_or(RATE)
}

/// Bevy's `play_queued_audio_system`, for all that the sounds of this program ask for.
fn begin<T: Asset + Decodable>(
    mut commands: Commands,
    loudspeaker: Res<Loudspeaker>,
    master: Res<GlobalVolume>,
    clips: Res<Assets<T>>,
    sounds: Query<(Entity, &AudioPlayer<T>, &PlaybackSettings), Without<AudioSink>>,
) {
    let desk = &loudspeaker.0;
    if !desk.is_open.load(Ordering::Relaxed) {
        return;
    }
    for (entity, player, settings) in &sounds {
        let Some(clip) = clips.get(&player.0) else {
            continue;
        };
        // The mixer looks at once how many channels there are. An empty player has one, and then
        // the first 512 samples of a sound with two would be played at half the speed, as with
        // `Player::connect_new`.
        let (player, sound) = Player::new();
        player.set_speed(settings.speed);
        if matches!(settings.mode, PlaybackMode::Loop) {
            player.append(clip.decoder().repeat_infinite());
        } else {
            player.append(clip.decoder());
        }
        let mut sink = AudioSink::new(player);
        sink.set_volume(settings.volume * master.volume);
        desk.mixer.add(sound);
        commands.entity(entity).try_insert(sink);
    }
}

/// Bevy's `cleanup_finished_audio`.
fn clean_up(mut commands: Commands, sounds: Query<(Entity, &AudioSink, &PlaybackSettings)>) {
    for (entity, sink, settings) in &sounds {
        if matches!(settings.mode, PlaybackMode::Despawn) && sink.empty() {
            commands.entity(entity).try_despawn();
        }
    }
}

/// Plays what is an [`AudioPlayer`] of this kind, as `add_audio_source` does with Bevy's
/// loudspeaker.
pub fn add_source<T: Asset + Decodable>(app: &mut App) {
    let begin = begin::<T>.run_if(resource_exists::<Loudspeaker>);
    app.init_asset::<T>().add_systems(PostUpdate, begin);
}

pub fn install(app: &mut App) {
    app.init_resource::<GlobalVolume>()
        .add_systems(PostUpdate, clean_up);
}

/// From now on there is something to hear, or somebody who pretends that there is.
pub fn open(app: &mut App, is_silent: bool) {
    let loudspeaker = if is_silent {
        Loudspeaker::new(RATE, pretend)
    } else {
        Loudspeaker::new(usual_rate(), keep_open)
    };
    app.insert_resource(loudspeaker);
}

#[cfg(test)]
mod tests {
    use super::{super::PcmClip, *};
    use rodio::buffer::SamplesBuffer;

    fn slope(frames: usize) -> SamplesBuffer {
        let samples = (0..2 * frames).map(|number| number as f32);
        SamplesBuffer::new(STEREO, RATE, samples.collect::<Vec<_>>())
    }

    #[test]
    fn sounds_go_on_where_they_were_when_the_device_changes() {
        let desk = Arc::new(Desk::new(RATE));
        desk.mixer.add(slope(BLOCK));
        let hear = |samples| Tap::new(&desk, STEREO).take(samples).collect::<Vec<_>>();
        assert_eq!(hear(3), [0.0, 1.0, 2.0]);
        // What had been mixed for the old one is lost.
        assert_eq!(hear(2), [256.0, 257.0]);
        assert_eq!(hear(1), [0.0], "silence");
        desk.mixer.add(slope(1));
        assert_eq!(hear(3), [0.0, 1.0, 0.0]);

        let mut tap = Tap::new(&desk, STEREO);
        drop(desk);
        assert_eq!(tap.next(), None);
    }

    #[test]
    fn one_channel_has_both_sides() {
        let desk = Arc::new(Desk::new(RATE));
        desk.mixer.add(slope(BLOCK));
        let tap = Tap::new(&desk, MONO);
        assert_eq!(tap.channels(), MONO);
        assert_eq!(tap.take(3).collect::<Vec<_>>(), [0.5, 2.5, 4.5]);
    }

    #[test]
    fn a_sound_begins_with_the_loudspeaker_and_goes_at_its_end() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()));
        install(&mut app);
        add_source::<PcmClip>(&mut app);
        let desk = Arc::new(Desk::new(RATE));
        app.insert_resource(Loudspeaker(desk.clone()));
        let mut clips = app.world_mut().resource_mut::<Assets<PcmClip>>();
        let clip = clips.add(PcmClip(slope(BLOCK)));
        let sounds = [
            PlaybackSettings::DESPAWN,
            PlaybackSettings::ONCE,
            PlaybackSettings::LOOP,
        ];
        let sounds = sounds.map(|settings| {
            let sound = (AudioPlayer(clip.clone()), settings);
            app.world_mut().spawn(sound).id()
        });
        let begun = |app: &App| sounds.map(|sound| app.world().get::<AudioSink>(sound).is_some());
        app.update();
        assert_eq!(begun(&app), [false; 3]);

        desk.is_open.store(true, Ordering::Relaxed);
        app.update();
        assert_eq!(begun(&app), [true; 3]);
        let mut block = [0.0; BLOCK];
        desk.read(&mut block);
        assert_eq!(block[..3], [0.0, 3.0, 6.0], "all of them");
        app.update();
        assert_eq!(begun(&app), [true; 3]);
        for _ in 0..4 {
            desk.read(&mut block);
        }
        app.update();
        let are_there = sounds.map(|sound| app.world().get_entity(sound).is_ok());
        assert_eq!(are_there, [false, true, true]);
        assert!(block.iter().any(|sample| *sample > 0.0), "the loop goes on");
    }

    /// Plays nothing, but on the real device.
    #[test]
    #[ignore = "needs a sound device"]
    fn the_device_of_this_computer_asks_for_sound() {
        let loudspeaker = Loudspeaker::new(usual_rate(), keep_open);
        let end = Instant::now() + Duration::from_secs(20);
        while !loudspeaker.0.is_read.load(Ordering::Relaxed) {
            assert!(Instant::now() < end, "nobody has asked");
            thread::sleep(Duration::from_millis(20));
        }
        assert!(loudspeaker.0.is_open.load(Ordering::Relaxed));
    }
}
