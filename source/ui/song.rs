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
        music::Loudness,
        placed::{Fading, Reach, Spot, Tone, Track, Voice, hush},
    },
};
use bevy::prelude::*;
use fps_controller::settings::GameSettings;

const WIND: f32 = 0.35;
/// Seconds before the song begins, in which whatever plays has to fade (`PlaySong` `0x13A9AA0`).
/// Something plays already when the program starts, because `MusicController.Start`
/// (`0x13A9DC0`) comes before `MenuUI.Start` (`0x12A47D0`), and nothing between two rounds.
const PAUSE: f32 = 1.0;
/// Seconds in which it rises then, and in which it falls silent after the menu
/// (`MenuUI.OnDestroy` `0x12A45A0`).
const FADE: f32 = 1.0;

#[derive(Component)]
struct Wind;

#[derive(Component)]
enum Song {
    /// For silence.
    Waits,
    /// The number that [`Loudness`] knows it by.
    Plays(u32),
}

fn begin(
    mut commands: Commands,
    menu: Res<MenuAssets>,
    mut loudness: ResMut<Loudness>,
    mut tracks: ResMut<Assets<Track>>,
) {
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
    commands.spawn((Song::Waits, sound(song, 0.0)));
    loudness.make_room(PAUSE);
}

fn leave(
    mut commands: Commands,
    winds: Query<Entity, With<Wind>>,
    songs: Query<(Entity, &Song)>,
    mut loudness: ResMut<Loudness>,
) {
    for wind in &winds {
        hush(&mut commands, wind);
    }
    for (entity, song) in &songs {
        if matches!(song, Song::Waits) {
            hush(&mut commands, entity);
        }
    }
    loudness.fall(FADE);
}

fn play(
    mut commands: Commands,
    settings: Res<GameSettings>,
    mut loudness: ResMut<Loudness>,
    mut songs: Query<(Entity, &mut Song, &mut Voice), Without<Fading>>,
) {
    for (entity, mut song, mut voice) in &mut songs {
        if matches!(*song, Song::Waits) && loudness.has_room() {
            *song = Song::Plays(loudness.rise(settings.music_volume(), FADE));
        }
        let Song::Plays(number) = *song else {
            voice.pauses = true;
            continue;
        };
        voice.pauses = false;
        let volume = loudness.of(number);
        voice.tone.volume = volume.unwrap_or(0.0);
        if volume.is_none() {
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
    use crate::sound::music;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::time::TimeUpdateStrategy;
    use rodio::buffer::SamplesBuffer;
    use std::time::Duration;

    /// A quarter of a second passes from one frame to the next, and the setting is 5.
    fn hall() -> (App, Entity) {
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
        music::install(&mut app);
        app.update();
        let tone = Tone {
            volume: 0.0,
            pitch: 1.0,
            reach: Reach::Everywhere,
            blend: 0.0,
            doppler: 0.0,
        };
        let (voice, _) = Voice::new(&PcmClip(clip), true, tone, Spot::At(Vec3::ZERO));
        let song = app.world_mut().spawn((Song::Waits, voice)).id();
        (app, song)
    }

    fn loudness(app: &mut App) -> Mut<'_, Loudness> {
        app.world_mut().resource_mut()
    }

    /// How loud the song is after so many quarters of a second, and whether it still waits.
    fn heard(app: &mut App, song: Entity, quarters: usize) -> (f32, bool) {
        for _ in 0..quarters {
            app.update();
        }
        let voice = app.world().get::<Voice>(song).unwrap();
        (voice.tone.volume, voice.pauses)
    }

    #[test]
    fn the_song_waits_rises_and_outlives_the_menu() {
        let (mut app, song) = hall();
        loudness(&mut app).make_room(PAUSE);
        assert_eq!(heard(&mut app, song, 3), (0.0, true));
        assert_eq!(heard(&mut app, song, 3), (0.125, false));
        // Half of the loudness is a quarter of it in the end.
        assert_eq!(heard(&mut app, song, 10), (0.25, false));
        app.world_mut().run_system_once(leave).unwrap();
        assert_eq!(heard(&mut app, song, 1), (0.1875, false));
        assert!(!app.world().entity(song).contains::<Fading>());
        assert_eq!(heard(&mut app, song, 3), (0.0, false));
        assert!(app.world().entity(song).contains::<Fading>());
    }

    #[test]
    fn after_the_end_of_a_round_the_song_is_there_at_once() {
        let (mut app, song) = hall();
        loudness(&mut app).rise(0.5, 0.0);
        app.update();
        loudness(&mut app).cut_off();
        loudness(&mut app).make_room(PAUSE);
        assert_eq!(heard(&mut app, song, 2), (0.25, false));
    }
}
