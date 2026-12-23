//! The music of the rounds (`MusicController`, `GameMode`). No packet says anything about it:
//! it begins with the round, gets higher while the time passes, and ends with the round.

use super::sounds::{OfScene, Sound, Speaker};
use crate::{
    lobby::art::Art,
    sound::{
        music::Loudness,
        placed::{Spot, Voice},
    },
};
use bevy::{ecs::system::SystemParam, prelude::*};
use fps_controller::{
    net::{
        client::News,
        packet::{HostPacket, ModeState},
        round::{Effect, Round},
        tables::ModeKind,
    },
    online::{Online, OnlineNews},
    settings::GameSettings,
};

/// `MusicController.SongType`: one of the clips plays, at random. The main menu has its own
/// music.
const SONGS: [&[&str]; 6] = [
    &[],
    &["Intense1", "Intense2", "SmallFunky"],
    &[],
    &["CrabFunk", "SmallFunky", "BigFunky", "CrabGroove"],
    &["Scary"],
    &["Karslonvibe"],
];
const FUNKY: usize = 3;
const SCARY: usize = 4;
pub const WIN_MUSIC: usize = 5;

/// How much higher the music is at the end of a round (`GameMode.Update` `0x105D330`).
const RISE: f32 = 0.75;
const FUNKY_RISE: f32 = 0.5;
/// The music of Bomb Tag ends so many seconds before the round
/// (`GameModeBombTag.ModeUpdate` `0x134B640`).
const BEFORE_THE_BOMB: f32 = 5.0;

/// What is playing, if anything is.
#[derive(Resource, Debug, Default)]
struct Music {
    /// Its voice, and the number that [`Loudness`] knows it by.
    playing: Option<(Entity, u32)>,
    /// Seconds that the round was planned with.
    round: f32,
    /// How much higher it gets until the end of the round.
    rise: f32,
}

impl Music {
    /// The pitch when so many seconds of the round are left.
    fn pitch(&self, left: f32) -> f32 {
        let passed = 1.0 - left / self.round.max(1e-3);
        1.0 + passed.clamp(0.0, 1.0) * self.rise
    }
}

/// Whoever changes the music.
#[derive(SystemParam)]
pub struct Conductor<'w> {
    music: ResMut<'w, Music>,
    loudness: ResMut<'w, Loudness>,
    settings: Res<'w, GameSettings>,
}

impl Conductor<'_> {
    /// `MusicController.PlaySong` `0x13A9AA0`. After so many seconds the song is as loud as the
    /// player has set it.
    pub fn begin(&mut self, song: usize, seconds: f32, speaker: &mut Speaker) {
        self.silence(speaker);
        let clips = SONGS.get(song).copied().unwrap_or_default();
        let sound = Sound::flat(clips, 0.0).looping();
        let Some(mut voice) = speaker.play_from(sound, Spot::At(Vec3::ZERO)) else {
            return;
        };
        voice.remove::<OfScene>();
        let number = self.loudness.rise(self.settings.music_volume(), seconds);
        *self.music = Music {
            playing: Some((voice.id(), number)),
            ..default()
        };
    }

    pub fn fade_out(&mut self, seconds: f32) {
        self.loudness.fall(seconds);
    }

    /// `GameMode.EndMusic` `0x105D290`: at once.
    fn end(&mut self, speaker: &mut Speaker) {
        self.silence(speaker);
        self.loudness.cut_off();
    }

    fn silence(&mut self, speaker: &mut Speaker) {
        if let Some((voice, _)) = self.music.playing.take() {
            speaker.stop(voice);
        }
    }

    fn is_playing(&self) -> bool {
        self.music.playing.is_some()
    }
}

/// The music that a mode begins with, and how much higher it gets.
fn song_of(art: &Art, round: &Round) -> (usize, f32) {
    let mode = round
        .mode
        .kind
        .number()
        .and_then(|mode| art.mode(mode as i32));
    let song = mode.map_or(0, |mode| mode.music);
    let rise = match song {
        FUNKY => FUNKY_RISE,
        SCARY => 0.0,
        _ => RISE,
    };
    (song, rise)
}

fn follow(
    (online, art): (Res<Online>, Res<Art>),
    mut news: MessageReader<OnlineNews>,
    mut conductor: Conductor,
    mut speaker: Speaker,
) {
    let Some(round) = online.round() else {
        return news.clear();
    };
    let left = round.seconds_left().unwrap_or(0.0);
    let is_playing = round.phase() == ModeState::Playing;
    for OnlineNews(item) in news.read() {
        let starts = match item {
            News::Round(Effect::Phase(ModeState::Playing)) => Some(song_of(&art, round)),
            // `GameModeLights.ToggleLights` `0xD69280`: only the first time.
            News::Round(Effect::Mode(
                HostPacket::ToggleLights { .. } | HostPacket::StrobeLights,
            )) if !conductor.is_playing() && is_playing => Some((SCARY, RISE)),
            News::Round(Effect::Phase(ModeState::Ended) | Effect::GameOver { .. })
            | News::LoadMap { .. } => {
                conductor.end(&mut speaker);
                None
            }
            _ => None,
        };
        if let Some((song, rise)) = starts {
            conductor.begin(song, 0.0, &mut speaker);
            let music = &mut *conductor.music;
            (music.round, music.rise) = (round.length(), rise);
        }
    }
    let is_bomb_near = round.mode.kind == ModeKind::BombTag && left <= BEFORE_THE_BOMB;
    if is_playing && is_bomb_near && conductor.is_playing() {
        conductor.end(&mut speaker);
    }
}

fn play(
    mut commands: Commands,
    loudness: Res<Loudness>,
    online: Option<Res<Online>>,
    mut music: ResMut<Music>,
    mut voices: Query<&mut Voice>,
) {
    let Some((entity, number)) = music.playing else {
        return;
    };
    let Some(volume) = loudness.of(number) else {
        commands.entity(entity).try_despawn();
        music.playing = None;
        return;
    };
    let Ok(mut voice) = voices.get_mut(entity) else {
        return;
    };
    voice.tone.volume = volume;
    let round = online.as_ref().and_then(|online| online.round());
    let round = round.filter(|round| round.phase() == ModeState::Playing);
    if let Some(left) = round.and_then(|round| round.seconds_left()) {
        voice.tone.pitch = music.pitch(left);
    } else if loudness.is_ending() {
        // The menu has asked for its own song, and `PlaySong` puts the pitch back at once.
        voice.tone.pitch = 1.0;
    }
}

pub fn install(app: &mut App) {
    let follow = follow.run_if(resource_exists::<Online>);
    app.init_resource::<Music>()
        .add_systems(Update, (follow, play).chain());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_music_gets_higher() {
        let music = Music {
            round: 60.0,
            rise: FUNKY_RISE,
            ..default()
        };
        assert_eq!(
            [60.0, 30.0, 0.0].map(|left| music.pitch(left)),
            [1.0, 1.25, 1.5]
        );
        // The host may give more time than there was at the start.
        assert_eq!(music.pitch(90.0), 1.0);
    }
}
