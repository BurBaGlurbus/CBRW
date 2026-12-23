//! How loud the music is. In the original one `MusicController` plays all of it, the song of the
//! menu as well as those of the rounds, so what the last song left behind decides how the next one
//! begins.

use bevy::prelude::*;
use fps_controller::settings::GameSettings;

/// What `MusicController` knows about the loudness of its one source.
#[derive(Resource, Debug, Clone, Default)]
pub struct Loudness {
    now: f32,
    from: f32,
    /// The player's setting at the moment when the song began, and nothing if it is to fall
    /// silent. The setting of now counts as well.
    begun_with: f32,
    /// Seconds since then, and how many the way from the old loudness to the new one takes.
    time: f32,
    fade: f32,
    is_ending: bool,
    /// The last song was stopped at once, and none has begun since.
    is_cut_off: bool,
    /// How many songs have begun.
    song: u32,
}

impl Loudness {
    /// A song begins, and is told apart from the others by the number (`PlaySong` `0x13A9AA0`,
    /// `NextSong` `0x13AA040`).
    pub fn rise(&mut self, setting: f32, seconds: f32) -> u32 {
        self.turn_to(setting, seconds);
        (self.is_ending, self.is_cut_off) = (false, false);
        self.song += 1;
        self.song
    }

    /// The song fades (`StopSong` `0x13A9E40`).
    pub fn fall(&mut self, seconds: f32) {
        self.turn_to(0.0, seconds);
        self.is_ending = true;
    }

    fn turn_to(&mut self, begun_with: f32, seconds: f32) {
        (self.from, self.begun_with) = (self.now, begun_with);
        (self.time, self.fade) = (0.0, seconds);
    }

    /// The song stops at once (`ImmediateStop` `0x13A9A80`). The source stays as loud as it was.
    pub fn cut_off(&mut self) {
        self.is_cut_off = true;
    }

    /// Asks for silence, because a song wants to begin. Where nothing plays, it need not wait
    /// for that (`PlaySong`).
    pub fn make_room(&mut self, seconds: f32) {
        if !self.is_cut_off {
            self.fall(seconds);
        }
    }

    pub fn has_room(&self) -> bool {
        self.is_cut_off || self.is_silent()
    }

    fn is_silent(&self) -> bool {
        self.is_ending && self.time >= self.fade
    }

    /// Whether the song is on its way to silence.
    pub fn is_ending(&self) -> bool {
        self.is_ending
    }

    /// How loud this song is, or nothing once it is over.
    pub fn of(&self, song: u32) -> Option<f32> {
        (song == self.song && !self.is_silent()).then_some(self.now)
    }

    /// `MusicController.Update` `0x13AABB0`
    fn step(&mut self, seconds: f32, setting: f32) {
        self.time += seconds;
        let way = if self.time < self.fade {
            self.time / self.fade
        } else {
            1.0
        };
        self.now = self.from.lerp(setting * self.begun_with, way);
    }
}

fn step(time: Res<Time>, settings: Res<GameSettings>, mut loudness: ResMut<Loudness>) {
    loudness.step(time.delta_secs(), settings.music_volume());
}

pub fn install(app: &mut App) {
    app.init_resource::<Loudness>().add_systems(PreUpdate, step);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_rises_and_falls_evenly() {
        let mut loudness = Loudness::default();
        let song = loudness.rise(1.0, 0.5);
        loudness.step(0.25, 1.0);
        assert_eq!(loudness.of(song), Some(0.5));
        loudness.step(9.0, 1.0);
        assert_eq!(loudness.of(song), Some(1.0));
        loudness.fall(2.0);
        loudness.step(0.5, 1.0);
        assert_eq!(loudness.of(song), Some(0.75));
        loudness.step(1.5, 1.0);
        assert_eq!(loudness.of(song), None);

        let next = loudness.rise(1.0, 0.0);
        loudness.step(0.01, 1.0);
        assert_eq!((loudness.of(song), loudness.of(next)), (None, Some(1.0)));
    }

    #[test]
    fn a_song_remembers_the_setting_it_began_with() {
        let mut loudness = Loudness::default();
        let song = loudness.rise(0.5, 0.0);
        loudness.step(0.1, 0.5);
        assert_eq!(loudness.of(song), Some(0.25));
        loudness.step(0.1, 1.0);
        assert_eq!(loudness.of(song), Some(0.5));
        let next = loudness.rise(1.0, 0.0);
        loudness.step(0.1, 1.0);
        assert_eq!(loudness.of(next), Some(1.0));

        // Whoever turns the music on again waits for the next song.
        let silent = loudness.rise(0.0, 0.0);
        loudness.step(0.1, 1.0);
        assert_eq!(loudness.of(silent), Some(0.0));
    }

    #[test]
    fn a_song_after_a_sudden_end_begins_as_loud_as_the_last_one() {
        let mut loudness = Loudness::default();
        loudness.rise(1.0, 0.0);
        loudness.step(0.1, 1.0);
        loudness.cut_off();
        loudness.step(30.0, 1.0);
        loudness.make_room(1.0);
        assert!(loudness.has_room());
        let next = loudness.rise(1.0, 1.0);
        loudness.step(0.25, 1.0);
        assert_eq!(loudness.of(next), Some(1.0));

        // This one plays on until the next one has its room.
        loudness.make_room(1.0);
        assert!(!loudness.has_room());
        loudness.step(0.75, 1.0);
        assert_eq!(loudness.of(next), Some(0.25));
        loudness.step(0.25, 1.0);
        assert!(loudness.has_room());
    }
}
