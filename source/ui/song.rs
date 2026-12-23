//! What is heard in the Main Menu (`level0`): its song and the wind.
//!
//! The song belongs to `MusicController` (#4460), which outlives every scene. So it goes on
//! while the curtain falls, and only fades when the next scene is there. The wind,
//! `===AMBIENCE===` (#1648), ends with the menu.

use super::menu::MenuAssets;
use crate::{
    AppMode,
    sound::{
        PcmClip,
        placed::{Fading, Reach, Spot, Tone, Track, Voice, hush},
    },
};
use bevy::prelude::*;
use fps_controller::settings::GameSettings;

const WIND: f32 = 0.35;
/// Seconds of silence before the song begins. `MusicController.Start` (`0x13A9DC0`) has already
/// begun it when `MenuUI.Start` (`0x12A47D0`) asks for it, and what plays has to fade first
/// (`PlaySong` `0x13A9AA0`).
const PAUSE: f32 = 1.0;
/// Seconds in which it rises then, and in which it falls silent after the menu
/// (`MenuUI.OnDestroy` `0x12A45A0`).
const FADE: f32 = 1.0;

#[derive(Component)]
struct Wind;

#[derive(Component, Default)]
struct Song {
    /// Seconds since the menu has come, or since it has gone.
    time: f32,
    /// How loud the song was when the menu went.
    left_at: Option<f32>,
}

impl Song {
    /// Its share of the loudness in the settings (`MusicController.Update` `0x13AABB0`).
    fn level(&self) -> f32 {
        match self.left_at {
            Some(level) => level * (1.0 - self.time / FADE).max(0.0),
            None => ((self.time - PAUSE) / FADE).clamp(0.0, 1.0),
        }
    }

    fn leave(&mut self) {
        let left_at = Some(self.level());
        *self = Self { time: 0.0, left_at };
    }
}

fn begin(mut commands: Commands, menu: Res<MenuAssets>, mut tracks: ResMut<Assets<Track>>) {
    let mut sound = |clip: &PcmClip, volume| {
        let tone = Tone {
            volume,
            pitch: 1.0,
            reach: Reach::Everywhere,
            blend: 0.0,
            doppler: 0.0,
        };
        let (voice, track) = Voice::new(clip, true, tone, Spot::At(Vec3::ZERO));
        (
            voice,
            AudioPlayer(tracks.add(track)),
            PlaybackSettings::ONCE,
        )
    };
    let [_, wind, song] = &menu.clips;
    commands.spawn((Wind, sound(wind, WIND)));
    commands.spawn((Song::default(), sound(song, 0.0)));
}

fn leave(mut commands: Commands, winds: Query<Entity, With<Wind>>, mut songs: Query<&mut Song>) {
    for wind in &winds {
        hush(&mut commands, wind);
    }
    for mut song in &mut songs {
        song.leave();
    }
}

fn play(
    mut commands: Commands,
    time: Res<Time>,
    settings: Res<GameSettings>,
    mut songs: Query<(Entity, &mut Song, &mut Voice), Without<Fading>>,
) {
    for (entity, mut song, mut voice) in &mut songs {
        song.time += time.delta_secs();
        voice.pauses = song.left_at.is_none() && song.time < PAUSE;
        // The setting counts twice: `PlaySong` aims at it, and `Update` multiplies that by it.
        voice.tone.volume = settings.music_volume().powi(2) * song.level();
        if song.left_at.is_some() && song.level() <= 0.0 {
            hush(&mut commands, entity);
        }
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(OnEnter(AppMode::Menu), begin)
        .add_systems(OnExit(AppMode::Menu), leave)
        .add_systems(Update, play);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use rodio::buffer::SamplesBuffer;
    use std::time::Duration;

    #[test]
    fn the_song_waits_rises_and_outlives_the_menu() {
        let clip = SamplesBuffer::new(2.try_into().unwrap(), 48_000.try_into().unwrap(), [0.5; 96]);
        let settings = GameSettings {
            music: 5,
            ..default()
        };
        let quarter = TimeUpdateStrategy::ManualDuration(Duration::from_millis(250));
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(settings)
            .insert_resource(quarter)
            .add_systems(Update, play);
        app.update();
        let tone = Tone {
            volume: 0.0,
            pitch: 1.0,
            reach: Reach::Everywhere,
            blend: 0.0,
            doppler: 0.0,
        };
        let (voice, _) = Voice::new(&PcmClip(clip), true, tone, Spot::At(Vec3::ZERO));
        let song = app.world_mut().spawn((Song::default(), voice)).id();
        let heard = |app: &mut App, quarters| {
            for _ in 0..quarters {
                app.update();
            }
            let voice = app.world().get::<Voice>(song).unwrap();
            (voice.tone.volume, voice.pauses)
        };
        assert_eq!(heard(&mut app, 3), (0.0, true));
        assert_eq!(heard(&mut app, 3), (0.125, false));
        // Half of the loudness is a quarter of it in the end.
        assert_eq!(heard(&mut app, 10), (0.25, false));
        app.world_mut().get_mut::<Song>(song).unwrap().leave();
        assert_eq!(heard(&mut app, 1), (0.1875, false));
        assert!(!app.world().entity(song).contains::<Fading>());
        assert_eq!(heard(&mut app, 3), (0.0, false));
        assert!(app.world().entity(song).contains::<Fading>());
    }
}
