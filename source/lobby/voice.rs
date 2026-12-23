//! The voice chat as the player uses it: the own microphone and its key, and the voices of the
//! others in the world.

use super::{WindowInput, demo, field::Typing, is_hidden, preview};
use crate::{
    effect::curve::Key,
    sound::placed::{Reach, Spot, Tone, Track, Voice},
};
use bevy::{
    input::{InputSystems, keyboard::KeyboardFocusLost},
    prelude::*,
};
use fps_controller::{
    controller::FpsCamera,
    net::packet::PlayerId,
    online::{Online, OnlineSystems},
    settings::{GameSettings, MIC_BY_VOICE, MIC_OFF},
    voice::microphone::{Microphone, Pieces},
};
use std::collections::BTreeSet;

/// Seconds until a microphone that does not work is tried again.
const RETRY: f64 = 10.0;
/// More pieces than this at once come after a long frame, and can be from after the key was let
/// go. The original throws away all of them then (`0xF28E50`).
const MOST_AT_ONCE: usize = 4;
/// After so many seconds of silence a voice is taken out of the world.
const REST: f32 = 5.0;

/// The source of every voice (asset `CustomAudioPrefab`), with the strength that both groups of
/// the original's mixer have together ("Goons" and "Master"). The filter behind it is a part of
/// [`Stream`](fps_controller::voice::playback::Stream).
const TONE: Tone = Tone {
    volume: 1.16233,
    pitch: 1.0,
    reach: Reach::Curve {
        far: 42.0,
        keys: &DISTANCES,
    },
    blend: 1.0,
    doppler: 0.0,
};
const DISTANCES: [Key; 4] = [
    (0.21970826, 1.0, -1.050706),
    (0.6496301, 0.74834394, -0.4770769),
    (0.90474856, 0.5402069, -1.6972547),
    (1.0, 0.19586182, -3.2030315),
];

/// The own microphone. It is open as long as somebody could hear it, as in the original, so
/// that it knows the noise of the room before the first word.
#[derive(Resource)]
struct OwnVoice {
    /// Nothing if this run must not listen to anybody.
    open: Option<fn() -> Microphone>,
    microphone: Option<Microphone>,
    /// When it has been opened.
    since: f64,
}

impl Default for OwnVoice {
    /// A lobby that only exists in this program has a microphone of the same kind, and nobody
    /// is listened to while they cannot see it.
    fn default() -> Self {
        let open: Option<fn() -> Microphone> = if demo::is_wanted() {
            demo::has_voices().then_some(Microphone::pretend)
        } else {
            (!is_hidden()).then_some(Microphone::open)
        };
        Self {
            open,
            microphone: None,
            since: 0.0,
        }
    }
}

impl OwnVoice {
    /// The microphone if it works.
    fn keep_open(&mut self, now: f64, is_wanted: bool) -> Option<&Microphone> {
        let is_useless = |microphone: &mut Microphone| {
            !is_wanted || microphone.is_broken() && now - self.since > RETRY
        };
        self.microphone.take_if(is_useless);
        if is_wanted && self.microphone.is_none() {
            self.microphone = self.open.map(|open| open());
            self.since = now;
        }
        let microphone = self.microphone.as_ref();
        microphone.filter(|microphone| !microphone.is_broken())
    }
}

/// A mouse button that is let go over another window does not come up here, and the microphone
/// would stay open. Bevy only thinks of the keys.
fn let_go(
    mut windows: MessageReader<KeyboardFocusLost>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
) {
    if windows.read().count() > 0 {
        mouse.release_all();
    }
}

/// `VoiceBroadcastTrigger` asks for the key in every frame. The original does so even while the
/// player writes a message.
fn speak(
    time: Res<Time<Real>>,
    (settings, typing): (Res<GameSettings>, Res<Typing>),
    (keys, mouse): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    cameras: Query<&GlobalTransform, With<FpsCamera>>,
    mut own: ResMut<OwnVoice>,
    online: Option<ResMut<Online>>,
) {
    let Some(mut online) = online else {
        own.microphone = None;
        return;
    };
    online.voice_mut().set_deaf(settings.deaf);
    let is_wanted = settings.mic_setting != MIC_OFF
        && !settings.deaf
        && online.client().rules().proximity_chat
        && online.voice().has_company();
    let Some(microphone) = own.keep_open(time.elapsed_secs_f64(), is_wanted) else {
        online.speak(None, &Pieces::default());
        return;
    };
    let by_voice = settings.mic_setting == MIC_BY_VOICE;
    let wants_to = if by_voice {
        microphone.has_voice()
    } else {
        typing.0.is_none() && settings.keys.voip_key.pressed(&keys, &mouse)
    };
    let mut pieces = microphone.take();
    if !by_voice && !wants_to && pieces.sounds.len() > MOST_AT_ONCE {
        pieces.give_up();
    }
    let eyes = cameras.iter().next().map(GlobalTransform::translation);
    online.speak(eyes.filter(|_| wants_to), &pieces);
    microphone.set_on_air(online.voice().is_on_air(), by_voice);
}

/// The voice of another player in the world.
#[derive(Component)]
struct Mouth {
    player: PlayerId,
    /// Seconds since it last had something to say.
    silence: f32,
}

/// Where somebody is heard. Without a place they are heard everywhere, as in the original.
fn place(online: &Online, player: PlayerId) -> (Tone, Spot) {
    let everywhere = Tone {
        reach: Reach::Everywhere,
        ..TONE
    };
    match online.voice_place(player) {
        Some(place) => (TONE, Spot::At(place)),
        None => (everywhere, Spot::At(Vec3::ZERO)),
    }
}

fn listen(
    mut commands: Commands,
    time: Res<Time<Real>>,
    online: Option<Res<Online>>,
    mut tracks: ResMut<Assets<Track>>,
    mut mouths: Query<(Entity, &mut Mouth, &mut Voice)>,
) {
    let Some(online) = online else {
        for (entity, ..) in &mouths {
            commands.entity(entity).try_despawn();
        }
        return;
    };
    let mut heard = BTreeSet::new();
    for (entity, mut mouth, mut voice) in &mut mouths {
        let mut speakers = online.voice().speakers();
        let speaker = speakers.find(|(player, _)| *player == mouth.player);
        mouth.silence = match speaker {
            Some((_, speaker)) if speaker.is_busy() => 0.0,
            Some(_) => mouth.silence + time.delta_secs(),
            None => f32::INFINITY,
        };
        if mouth.silence > REST {
            commands.entity(entity).try_despawn();
        } else {
            (voice.tone, voice.spot) = place(&online, mouth.player);
        }
        heard.insert(mouth.player);
    }
    for (player, speaker) in online.voice().speakers() {
        if speaker.is_busy() && !heard.contains(&player) {
            let (tone, spot) = place(&online, player);
            let (voice, track) = Voice::speaking(speaker.stream(), tone, spot);
            let mouth = Mouth {
                player,
                silence: 0.0,
            };
            let track = AudioPlayer(tracks.add(track));
            commands.spawn((mouth, voice, track, PlaybackSettings::ONCE));
        }
    }
}

/// A tour presses no keys.
fn speak_freely(mut settings: ResMut<GameSettings>) {
    settings.mic_setting = MIC_BY_VOICE;
}

pub fn install(app: &mut App) {
    app.init_resource::<OwnVoice>()
        .add_systems(
            PreUpdate,
            let_go.after(InputSystems).before(WindowInput::Notices),
        )
        .add_systems(PreUpdate, speak.after(OnlineSystems::Exchange))
        .add_systems(Update, listen);
    if demo::has_voices() && preview::is_wanted() {
        app.add_systems(Startup, speak_freely);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voices_get_quieter_as_in_the_original() {
        let Reach::Curve { far, keys } = TONE.reach else {
            panic!("a curve");
        };
        for (distance, loudness) in [
            (0.0, 1.0),
            (9.2, 1.0),
            (10.0, 0.981),
            (15.0, 0.887),
            (20.0, 0.824),
            (30.0, 0.719),
            (38.0, 0.540),
            (40.0, 0.386),
            (42.0, 0.196),
            (80.0, 0.196),
        ] {
            let is = crate::effect::curve::value_at(keys, distance / far);
            assert!((is - loudness).abs() < 6e-4, "{distance} m: {is}");
        }
    }

    #[test]
    fn a_button_does_not_stay_pressed_in_another_window() {
        let mut app = App::new();
        app.add_message::<KeyboardFocusLost>()
            .init_resource::<ButtonInput<MouseButton>>()
            .add_systems(Update, let_go);
        let is_pressed = |app: &mut App| {
            app.update();
            let mouse = app.world().resource::<ButtonInput<MouseButton>>();
            mouse.pressed(MouseButton::Back)
        };
        let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
        mouse.press(MouseButton::Back);
        assert!(is_pressed(&mut app));
        app.world_mut().write_message(KeyboardFocusLost);
        assert!(!is_pressed(&mut app));
    }

    #[test]
    fn the_microphone_is_only_open_while_somebody_could_hear_it() {
        let mut own = OwnVoice {
            open: Some(Microphone::pretend),
            microphone: None,
            since: 0.0,
        };
        assert!(own.keep_open(1.0, false).is_none());
        assert!(own.keep_open(2.0, true).is_some());
        assert!(own.keep_open(30.0, true).is_some());
        assert_eq!(own.since, 2.0, "it stays open");
        assert!(own.keep_open(31.0, false).is_none());
        assert!(own.microphone.is_none());
        own.open = None;
        assert!(own.keep_open(32.0, true).is_none());
    }
}
