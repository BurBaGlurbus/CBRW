//! Shared PCM audio decoding, UI hover/scroll/click sound effects, and menu music handles.

pub mod filters;
mod listener;
pub mod loudspeaker;
pub mod placed;
pub mod reverb;

use bevy::{
    audio::{PlaybackMode, Volume},
    prelude::*,
};
use rodio::{Source, buffer::SamplesBuffer};
use std::io::{self, Read};

/// Decoded stereo or mono PCM clip playable through Bevy's `AudioPlayer`.
#[derive(Asset, TypePath, Clone)]
pub struct PcmClip(pub SamplesBuffer);

impl Decodable for PcmClip {
    type Decoder = SamplesBuffer;

    fn decoder(&self) -> SamplesBuffer {
        self.0.clone()
    }
}

/// Minimum spacing between consecutive UI hover/scroll tick sounds so sweeping
/// quickly across menu rows sounds crisp without stacking or clipping.
const HOVER_SFX_COOLDOWN_SECS: f64 = 0.035;
const SCROLL_SFX_COOLDOWN_SECS: f64 = 0.045;

/// Tracks debouncing and UI-rebuild suppression for hover/scroll audio cues.
#[derive(Resource, Default)]
pub struct UiSfxCooldown {
    last_hover_secs: f64,
    last_scroll_secs: f64,
    suppress_until_secs: f64,
}

impl UiSfxCooldown {
    /// Suppress hover SFX briefly when spawning or rebuilding a menu overlay so
    /// whatever button starts under the stationary cursor does not chirp.
    pub fn suppress_briefly(&mut self, now: f64) {
        self.suppress_until_secs = self.suppress_until_secs.max(now + 0.08);
    }
}

/// Seconds that a sound may wait until it begins. Later it would not fit any more.
const PATIENCE: f32 = 1.0;

/// How long a sound has been waiting to begin.
#[derive(Component)]
struct Waiting(f32);

/// A sound goes at its end. Before the sound device is open none ever begins, and they would
/// pile up.
fn drop_unplayed(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut sounds: Query<(Entity, &PlaybackSettings, Option<&mut Waiting>), Without<AudioSink>>,
) {
    for (entity, settings, waiting) in &mut sounds {
        if !matches!(settings.mode, PlaybackMode::Despawn) {
            continue;
        }
        let Some(mut waiting) = waiting else {
            commands.entity(entity).try_insert(Waiting(0.0));
            continue;
        };
        waiting.0 += time.delta_secs();
        if waiting.0 > PATIENCE {
            commands.entity(entity).try_despawn();
        }
    }
}

/// Register the shared `PcmClip` audio source type and UI SFX cooldown state once.
pub fn install(app: &mut App) {
    app.init_resource::<UiSfxCooldown>()
        .add_systems(Update, drop_unplayed);
    loudspeaker::install(app);
    loudspeaker::add_source::<PcmClip>(app);
    placed::install(app);
    listener::install(app);
}

/// Decode one `[channels: u16][rate: u32][byte_len: u32][i16 PCM...]` record from an importer cache.
pub fn decode_pcm_chunk(bytes: &mut &[u8], err_msg: &str) -> io::Result<PcmClip> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, err_msg);
    let mut header = [0u8; 10];
    bytes.read_exact(&mut header).map_err(|_| invalid())?;
    let channels = u16::from_le_bytes(header[..2].try_into().unwrap());
    let rate = u32::from_le_bytes(header[2..6].try_into().unwrap());
    let len = u32::from_le_bytes(header[6..10].try_into().unwrap()) as usize;
    if !(1..=2).contains(&channels)
        || !(8000..=192000).contains(&rate)
        || len == 0
        || len % (2 * channels as usize) != 0
    {
        return Err(invalid());
    }
    let (pcm, rest) = bytes.split_at_checked(len).ok_or_else(invalid)?;
    *bytes = rest;
    let samples: Vec<f32> = pcm
        .chunks_exact(2)
        .map(|v| i16::from_le_bytes([v[0], v[1]]) as f32 / 32768.0)
        .collect();
    Ok(PcmClip(SamplesBuffer::new(
        channels.try_into().unwrap(),
        rate.try_into().unwrap(),
        samples,
    )))
}

/// Derive a short, lighter hover/scroll UI tick clip from Crab Game's decoded
/// `BtnPress` (`sa0#581`) PCM by pitch-shifting up 1.42x and applying a clean tail fade.
pub fn derive_hover_clip(btn_press: &PcmClip) -> PcmClip {
    let channels = btn_press.0.channels().get() as usize;
    let rate = btn_press.0.sample_rate().get();
    let src: Vec<f32> = btn_press.0.clone().collect();
    let frames = src.len() / channels.max(1);
    if frames < 4 {
        return btn_press.clone();
    }
    let pitch = 1.42_f32;
    let max_out_frames = ((rate as f32 * 0.085) as usize).max(16);
    let out_frames = (((frames as f32) / pitch) as usize)
        .min(max_out_frames)
        .max(1);
    let mut out = Vec::with_capacity(out_frames * channels);
    for f in 0..out_frames {
        let pos = (f as f32) * pitch;
        let i0 = (pos.floor() as usize).min(frames - 1);
        let i1 = (i0 + 1).min(frames - 1);
        let frac = pos - i0 as f32;
        // Fast attack, smooth exponential/linear tail decay over final 35% of the tick.
        let t = f as f32 / out_frames as f32;
        let env = if t > 0.65 {
            ((1.0 - t) / 0.35).clamp(0.0, 1.0)
        } else {
            1.0
        };
        for c in 0..channels {
            let s0 = src[i0 * channels + c];
            let s1 = src[i1 * channels + c];
            out.push((s0 + (s1 - s0) * frac) * env);
        }
    }
    PcmClip(SamplesBuffer::new(
        (channels as u16).try_into().unwrap(),
        rate.try_into().unwrap(),
        out,
    ))
}

/// Persistent handles to Crab Game's decoded Main Menu & UI audio clips.
#[derive(Resource)]
pub struct MenuAudioHandles {
    pub btn_press: Handle<PcmClip>,
    pub btn_hover: Handle<PcmClip>,
    pub lobby: Handle<PcmClip>,
    pub main_theme: Handle<PcmClip>,
}

/// Play Crab Game's UI click sound (`BtnPress`, `sa0#581`).
/// `GlobalVolume` already scales all playback by `settings.master_volume()`.
pub fn play_btn_sfx(commands: &mut Commands, handles: &MenuAudioHandles, master_volume: f32) {
    if master_volume <= 0.001 {
        return;
    }
    commands.spawn((
        AudioPlayer(handles.btn_press.clone()),
        PlaybackSettings::DESPAWN.with_volume(Volume::Linear(0.85)),
    ));
}

/// Play the subtle debounced UI hover tick when moving the pointer onto a menu option.
pub fn play_hover_sfx(
    commands: &mut Commands,
    handles: &MenuAudioHandles,
    cooldown: &mut UiSfxCooldown,
    now: f64,
    master_volume: f32,
) {
    if master_volume <= 0.001
        || now < cooldown.suppress_until_secs
        || now - cooldown.last_hover_secs < HOVER_SFX_COOLDOWN_SECS
    {
        return;
    }
    cooldown.last_hover_secs = now;
    commands.spawn((
        AudioPlayer(handles.btn_hover.clone()),
        PlaybackSettings::DESPAWN.with_volume(Volume::Linear(0.32)),
    ));
}

/// Play the subtle debounced UI scroll tick when wheel-scrolling lists or settings.
pub fn play_scroll_sfx(
    commands: &mut Commands,
    handles: &MenuAudioHandles,
    cooldown: &mut UiSfxCooldown,
    now: f64,
    master_volume: f32,
) {
    if master_volume <= 0.001 || now - cooldown.last_scroll_secs < SCROLL_SFX_COOLDOWN_SECS {
        return;
    }
    cooldown.last_scroll_secs = now;
    commands.spawn((
        AudioPlayer(handles.btn_hover.clone()),
        PlaybackSettings::DESPAWN.with_volume(Volume::Linear(0.26)),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

    #[test]
    fn sounds_do_not_pile_up_without_a_sound_device() {
        let step = Duration::from_secs_f32(0.4 * PATIENCE);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(step))
            .add_systems(Update, drop_unplayed);
        let sounds = [PlaybackSettings::DESPAWN, PlaybackSettings::LOOP]
            .map(|settings| app.world_mut().spawn(settings).id());
        let are_there = |app: &App| sounds.map(|sound| app.world().get_entity(sound).is_ok());
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(are_there(&app), [true, true]);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(are_there(&app), [false, true]);
    }
}
