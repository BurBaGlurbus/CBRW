//! The music of the rounds (`MusicController`, `GameMode`). No packet says anything about it:
//! it begins with the round, gets higher while the time passes, and ends with the round.

use super::sounds::{OfScene, Sound, Speaker};
use crate::{
    lobby::art::Art,
    sound::placed::{Spot, Voice},
};
use bevy::prelude::*;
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
/// The menu asks for its own song (`MenuUI.Start` `0x12A47D0`), and what plays fades so long.
const FAREWELL: f32 = 1.0;

/// What is playing, if anything is.
#[derive(Resource, Debug, Default)]
pub struct Music {
    voice: Option<Entity>,
    /// Its share of the loudness in the settings, where that goes, and how fast.
    level: f32,
    goal: f32,
    speed: f32,
    /// Seconds that the round was planned with.
    round: f32,
    /// How much higher it gets until the end of the round.
    rise: f32,
}

impl Music {
    /// `MusicController.PlaySong` `0x13A9AA0`, after silence.
    pub fn begin(&mut self, song: usize, fade: f32, speaker: &mut Speaker) {
        self.end(speaker);
        let clips = SONGS.get(song).copied().unwrap_or_default();
        let sound = Sound::flat(clips, 0.0).looping();
        let Some(mut voice) = speaker.play_from(sound, Spot::At(Vec3::ZERO)) else {
            return;
        };
        voice.remove::<OfScene>();
        *self = Self {
            voice: Some(voice.id()),
            ..default()
        };
        self.fade_to(1.0, fade);
    }

    fn fade_to(&mut self, goal: f32, seconds: f32) {
        self.goal = goal;
        if seconds > 0.0 {
            self.speed = (goal - self.level).abs() / seconds;
        } else {
            self.level = goal;
        }
    }

    pub fn fade_out(&mut self, seconds: f32) {
        self.fade_to(0.0, seconds);
    }

    /// `GameMode.EndMusic`: at once.
    pub fn end(&mut self, speaker: &mut Speaker) {
        if let Some(voice) = self.voice.take() {
            speaker.stop(voice);
        }
    }

    fn step(&mut self, seconds: f32) {
        let way = self.goal - self.level;
        self.level += way.clamp(-self.speed * seconds, self.speed * seconds);
    }

    /// The pitch when so many seconds of the round are left.
    fn pitch(&self, left: f32) -> f32 {
        let passed = 1.0 - left / self.round.max(1e-3);
        1.0 + passed.clamp(0.0, 1.0) * self.rise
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
    mut music: ResMut<Music>,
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
            )) if music.voice.is_none() && is_playing => Some((SCARY, RISE)),
            News::Round(Effect::Phase(ModeState::Ended) | Effect::GameOver { .. })
            | News::LoadMap { .. } => {
                music.end(&mut speaker);
                None
            }
            _ => None,
        };
        if let Some((song, rise)) = starts {
            music.begin(song, 0.0, &mut speaker);
            (music.round, music.rise) = (round.length(), rise);
        }
    }
    let is_bomb_near = round.mode.kind == ModeKind::BombTag && left <= BEFORE_THE_BOMB;
    if is_playing && is_bomb_near && music.voice.is_some() {
        music.end(&mut speaker);
    }
}

fn play(
    mut commands: Commands,
    time: Res<Time<Real>>,
    settings: Res<GameSettings>,
    online: Option<Res<Online>>,
    mut music: ResMut<Music>,
    mut voices: Query<&mut Voice>,
) {
    let Some(entity) = music.voice else { return };
    music.step(time.delta_secs());
    if music.level <= 0.0 && music.goal <= 0.0 {
        commands.entity(entity).try_despawn();
        music.voice = None;
        return;
    }
    let Ok(mut voice) = voices.get_mut(entity) else {
        return;
    };
    // `MusicController.Update` `0x13AABB0` multiplies the setting by itself.
    voice.tone.volume = settings.music_volume().powi(2) * music.level;
    let round = online.as_ref().and_then(|online| online.round());
    let round = round.filter(|round| round.phase() == ModeState::Playing);
    if let Some(left) = round.and_then(|round| round.seconds_left()) {
        voice.tone.pitch = music.pitch(left);
    }
}

fn say_farewell(mut music: ResMut<Music>) {
    music.fade_out(FAREWELL);
}

pub fn install(app: &mut App) {
    app.init_resource::<Music>().add_systems(
        Update,
        (
            follow.run_if(resource_exists::<Online>),
            say_farewell.run_if(resource_removed::<Online>),
            play,
        )
            .chain(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_music_fades_and_gets_higher() {
        let mut music = Music::default();
        music.fade_to(1.0, 0.5);
        music.step(0.25);
        assert_eq!(music.level, 0.5);
        music.step(9.0);
        assert_eq!(music.level, 1.0);
        music.fade_out(2.0);
        music.step(0.5);
        assert_eq!(music.level, 0.75);
        music.fade_to(1.0, 0.0);
        assert_eq!(music.level, 1.0);

        (music.round, music.rise) = (60.0, FUNKY_RISE);
        assert_eq!(
            [60.0, 30.0, 0.0].map(|left| music.pitch(left)),
            [1.0, 1.25, 1.5]
        );
        // The host may give more time than there was at the start.
        assert_eq!(music.pitch(90.0), 1.0);
    }
}
