//! Turns the messages of a speaker into sound: brings the pieces of a speech into their order,
//! waits a moment for those that are late and fills in for those that get lost.
//!
//! A [`Speaker`] lives where the messages arrive, and its [`Stream`] in the thread that fills
//! the loudspeakers. They share the speeches that have not been played to their end.
//!
//! The number of a piece is its time: there is one for every 40 ms, and whatever comes after
//! its turn is too late. The original loses the whole rest of a speech when its way becomes
//! longer than the first pause has allowed for. Here the speech pauses once more and goes on.

use super::filter::SteepLowPass;
use super::session::Heard;
use super::speech::{RATE, Unpacker};
use super::wire::Packing;
use opus1::pcm_soft_clip;
use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A speech is over after so many seconds without a piece (`0xC05C70`).
const PATIENCE: f64 = 1.5;
/// The number of the last speech says nothing about the next one after so many seconds.
const MEMORY: f64 = 2.0;
/// Seconds that a speech waits for late pieces while nothing is known about their way, and the
/// longest wait.
const USUAL_WAIT: f64 = 0.1;
const LONGEST_WAIT: f64 = 0.75;
/// The shortest wait, in pieces.
const SHORTEST_WAIT: f64 = 1.5;
/// How many times the irregularity of the arrivals a speech waits.
const CAUTION: f64 = 2.5;
/// What has piled up before a speech begins is skipped from so many waits on, and so many
/// seconds.
const PILE: f64 = 3.0;
const PILE_REST: f64 = 0.033;
/// So many lost pieces in a row are filled in for. Opus gets quieter from one to the next.
const MOST_GUESSES: u32 = 5;
/// What can wait of a speaker: the pieces of a speech, and speeches.
const MOST_PIECES: usize = 128;
const MOST_SPEECHES: usize = 8;
/// Seconds after its end until a speech is given up that no loudspeaker has asked for.
const GRACE: f64 = 1.0;
/// Samples of silence between two looks for a new speech.
const SILENCE: usize = RATE / 200;
/// The low pass behind every voice (asset `CustomAudioPrefab`): Hz and quality.
const DULL: (f64, f64) = (6493.0, 2.0);

/// How irregularly the pieces of a speaker arrive (`0xDBD9E0`).
#[derive(Default)]
struct Rhythm {
    /// By how many seconds the last ones were late, compared with the first one of their
    /// speech.
    lateness: VecDeque<f64>,
}

impl Rhythm {
    const LENGTH: usize = 128;

    fn note(&mut self, lateness: f64) {
        if self.lateness.len() == Self::LENGTH {
            self.lateness.pop_front();
        }
        self.lateness.push_back(lateness);
    }

    /// Seconds that a speech waits until it sounds, if its pieces are so long (`0xE41600`).
    fn wait(&self, piece: f64) -> f64 {
        let count = self.lateness.len().max(1) as f64;
        let mean = self.lateness.iter().sum::<f64>() / count;
        let squares = self.lateness.iter().map(|late| late * late).sum::<f64>() / count;
        let jitter = (squares - mean * mean).max(0.0).sqrt();
        let trust = self.lateness.len() as f64 / Self::LENGTH as f64;
        let wait = USUAL_WAIT + (CAUTION * jitter - USUAL_WAIT) * trust;
        let wait = wait.clamp(SHORTEST_WAIT * piece, LONGEST_WAIT);
        (wait * 1000.0).round() / 1000.0
    }
}

/// A piece that waits for its turn.
struct Piece {
    volume: f32,
    sound: Vec<u8>,
}

struct Speech {
    packing: Packing,
    pieces: BTreeMap<u32, Piece>,
    /// One more than the last place that has been filled.
    end: u32,
    /// No more will come.
    is_complete: bool,
    /// When it became the next one.
    front_since: Option<f64>,
    stage: Stage,
}

#[derive(Clone, Copy)]
enum Stage {
    /// Late pieces are waited for since this moment, or there is nothing left to play and the
    /// next piece begins the wait.
    Waits(Option<f64>),
    Sounds {
        since: f64,
        /// Its first place, and the next one.
        first: u32,
        next: u32,
        /// How many pieces have been missing last.
        guesses: u32,
    },
}

impl Speech {
    /// Lets it sound if it has waited for long enough (`0xF044E0`).
    fn begin(&mut self, now: f64, rhythm: &Rhythm) {
        let front_since = *self.front_since.get_or_insert(now);
        let Stage::Waits(Some(since)) = self.stage else {
            return;
        };
        let piece = self.packing.seconds();
        let wait = rhythm.wait(piece);
        if since + wait >= now {
            return;
        }
        // While the speech before this one sounded, more could pile up (`0xE40700`).
        let extra = (front_since - since - wait).max(0.0);
        let waiting = self.pieces.len() as f64 * piece;
        let surplus = if waiting > PILE * wait + PILE_REST + extra {
            ((waiting - wait) / piece) as usize
        } else {
            0
        };
        if let Some(&first) = self.pieces.keys().nth(surplus) {
            self.stage = Stage::Sounds {
                since: now,
                first,
                next: first,
                guesses: 0,
            };
        }
    }

    /// Nobody has to play it any more.
    fn is_over(&self, now: f64) -> bool {
        self.is_complete
            && match self.stage {
                Stage::Waits(_) => self.pieces.is_empty(),
                Stage::Sounds { since, first, .. } => {
                    let length = f64::from(self.end - first) * self.packing.seconds();
                    now > since + length + GRACE
                }
            }
    }
}

/// What the loudspeaker plays next.
struct Turn {
    packing: Packing,
    /// Nothing if it has been lost.
    piece: Option<Piece>,
    /// Silence follows.
    fades: bool,
    /// It was the end of the speech.
    is_end: bool,
}

struct Queue {
    speeches: VecDeque<Speech>,
    /// How loud this player wants to hear the speaker.
    volume: f32,
}

impl Queue {
    /// The next piece of the speech that sounds (`0xA8A4C0`).
    fn turn(&mut self) -> Option<Turn> {
        let speech = self.speeches.front_mut()?;
        let Stage::Sounds {
            since,
            first,
            next,
            guesses,
        } = speech.stage
        else {
            return None;
        };
        // Something else has been played at the places before.
        speech.pieces = speech.pieces.split_off(&next);
        let piece = speech.pieces.remove(&next);
        let guesses = if piece.is_some() { 0 } else { guesses + 1 };
        let gives_up = guesses >= MOST_GUESSES;
        let next = match speech.pieces.keys().next() {
            Some(&place) if gives_up => place,
            _ => next + 1,
        };
        speech.stage = if gives_up && speech.pieces.is_empty() {
            Stage::Waits(None)
        } else {
            Stage::Sounds {
                since,
                first,
                next,
                guesses: if gives_up { 0 } else { guesses },
            }
        };
        let is_end = speech.is_complete && speech.pieces.is_empty();
        let packing = speech.packing;
        if is_end {
            self.speeches.pop_front();
        }
        Some(Turn {
            packing,
            piece,
            fades: is_end || gives_up,
            is_end,
        })
    }
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Queue>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How far a count that starts again after 127 has gone on, from -64 to 63 (`0xE429F0`).
fn speeches_since(last: u8, now: u8) -> i8 {
    let ahead = now.wrapping_sub(last) % 128;
    if ahead < 64 {
        ahead as i8
    } else {
        ahead as i8 - 127 - 1
    }
}

fn pieces_since(last: u16, now: u16) -> i16 {
    now.wrapping_sub(last) as i16
}

/// The speech that goes on.
struct Open {
    since: f64,
    /// Where the last message belongs, and when it came.
    place: u32,
    heard_at: f64,
}

/// Somebody else who can be heard.
pub struct Speaker {
    /// Their number in the voice chat. With another one they have begun anew.
    number: u16,
    /// The numbers of the last speech and piece.
    last: Option<(u8, u16)>,
    open: Option<Open>,
    quiet_since: f64,
    rhythm: Rhythm,
    queue: Shared,
}

impl Speaker {
    pub fn new(number: u16) -> Self {
        let queue = Queue {
            speeches: VecDeque::new(),
            volume: 1.0,
        };
        Self {
            number,
            last: None,
            open: None,
            quiet_since: 0.0,
            rhythm: Rhythm::default(),
            queue: Shared(Arc::new(Mutex::new(queue))),
        }
    }

    /// Takes a piece of a speech (`0xA86620`).
    pub fn hear(&mut self, now: f64, heard: &Heard) {
        if heard.number != self.number {
            self.close(now);
            (self.number, self.last) = (heard.number, None);
        }
        if self.open.is_none() && now - self.quiet_since > MEMORY {
            self.last = None;
        }
        let speeches = self
            .last
            .map(|(speech, _)| speeches_since(speech, heard.speech));
        if speeches.is_some_and(|speeches| speeches < 0) {
            return;
        }
        if speeches != Some(0) {
            self.close(now);
        }
        if self.open.is_none() {
            // The end of a speech can overtake other pieces of it.
            let is_late = speeches == Some(0)
                && self
                    .last
                    .is_some_and(|(_, count)| pieces_since(count, heard.count) <= 0);
            if heard.is_last || is_late || !self.begin(now, heard) {
                return;
            }
        }
        let (Some(open), Some((_, count))) = (&mut self.open, self.last) else {
            return;
        };
        let step = pieces_since(count, heard.count);
        let Some(place) = open.place.checked_add_signed(step.into()) else {
            return;
        };
        self.last = Some((heard.speech, heard.count));
        (open.place, open.heard_at) = (place, now);
        let expected = open.since + f64::from(place) * heard.packing.seconds();
        self.rhythm.note(now - expected);
        if let Some(speech) = self.queue.lock().speeches.back_mut()
            && speech.pieces.len() < MOST_PIECES
        {
            let piece = Piece {
                volume: heard.volume,
                sound: heard.sound.clone(),
            };
            speech.pieces.insert(place, piece);
            speech.end = speech.end.max(place + 1);
            if let Stage::Waits(since @ None) = &mut speech.stage {
                *since = Some(now);
            }
        }
        if heard.is_last {
            self.close(now);
        }
    }

    /// Whether a speech could begin.
    fn begin(&mut self, now: f64, heard: &Heard) -> bool {
        let speeches = &mut self.queue.lock().speeches;
        if speeches.len() >= MOST_SPEECHES || !Unpacker::knows(heard.packing) {
            return false;
        }
        speeches.push_back(Speech {
            packing: heard.packing,
            pieces: BTreeMap::new(),
            end: 0,
            is_complete: false,
            front_since: None,
            stage: Stage::Waits(None),
        });
        self.last = Some((heard.speech, heard.count));
        self.open = Some(Open {
            since: now,
            place: 0,
            heard_at: now,
        });
        true
    }

    /// Ends the speech that goes on. What has arrived is still played.
    fn close(&mut self, now: f64) {
        if self.open.take().is_some() {
            self.quiet_since = now;
            if let Some(speech) = self.queue.lock().speeches.back_mut() {
                speech.is_complete = true;
            }
        }
    }

    /// Runs once in every frame, after the messages have been heard.
    pub fn update(&mut self, now: f64) {
        let is_silent = |open: &Open| now - open.heard_at > PATIENCE;
        if self.open.as_ref().is_some_and(is_silent) {
            self.close(now);
        }
        let speeches = &mut self.queue.lock().speeches;
        while speeches
            .pop_front_if(|speech| speech.is_over(now))
            .is_some()
        {}
        if let Some(speech) = speeches.front_mut() {
            speech.begin(now, &self.rhythm);
        }
    }

    /// How loud this player wants to hear the speaker. It is reached within one piece.
    pub fn set_volume(&self, volume: f32) {
        self.queue.lock().volume = volume;
    }

    /// Whether something has arrived that is not over yet.
    pub fn is_busy(&self) -> bool {
        !self.queue.lock().speeches.is_empty()
    }

    /// Whether the voice sounds right now (`0xE4FE10`).
    pub fn is_sounding(&self) -> bool {
        let queue = self.queue.lock();
        let speech = queue.speeches.front();
        speech.is_some_and(|speech| matches!(speech.stage, Stage::Sounds { .. }))
    }

    /// The sound for a loudspeaker. Only one of them can play a speaker at a time.
    pub fn stream(&self) -> Stream {
        Stream {
            queue: self.queue.clone(),
            unpacker: None,
            loudness: 1.0,
            gain: 0.0,
            bend: [0.0],
            filter: SteepLowPass::new(DULL.0, DULL.1),
            sound: Vec::new(),
            place: 0,
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.queue.lock().speeches.clear();
    }
}

/// The voice of a [`Speaker`] without an end, [`RATE`] samples per second.
pub struct Stream {
    queue: Shared,
    unpacker: Option<Unpacker>,
    /// What the last piece has said about its volume.
    loudness: f32,
    /// How loud the last piece ended.
    gain: f32,
    /// What the soft limit has to remember between two pieces.
    bend: [f32; 1],
    filter: SteepLowPass,
    sound: Vec<f32>,
    /// The next sample in `sound`.
    place: usize,
}

impl Stream {
    fn refill(&mut self) {
        self.place = 0;
        let (turn, volume) = {
            let mut queue = self.queue.lock();
            (queue.turn(), queue.volume)
        };
        let Some(turn) = turn else {
            self.sound.clear();
            self.sound.resize(SILENCE, 0.0);
            return;
        };
        self.sound = self.unpack(&turn);
        if let Some(piece) = &turn.piece {
            self.loudness = piece.volume;
        }
        let gain = if turn.fades {
            0.0
        } else {
            self.loudness * volume
        };
        fade(&mut self.sound, self.gain, gain);
        self.gain = gain;
        // The original's limit (`0xF2B150`): twice the loudness would otherwise be too much.
        let _ = pcm_soft_clip(&mut self.sound, 1, &mut self.bend);
        if turn.is_end {
            self.unpacker = None;
            self.bend = [0.0];
        }
    }

    fn unpack(&mut self, turn: &Turn) -> Vec<f32> {
        if self.unpacker.is_none() {
            self.unpacker = Unpacker::new(turn.packing);
        }
        let piece = turn.piece.as_ref();
        let piece = piece.map_or(&[][..], |piece| &piece.sound);
        let unpacker = self.unpacker.as_mut();
        // An error in the codec must not end the thread of all sounds.
        let sound = catch_unwind(AssertUnwindSafe(|| {
            unpacker.map(|unpacker| unpacker.unpack(piece))
        }));
        match sound {
            Ok(Some(sound)) if !sound.is_empty() => sound,
            _ => {
                self.unpacker = None;
                vec![0.0; SILENCE]
            }
        }
    }
}

impl Iterator for Stream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.place >= self.sound.len() {
            self.refill();
        }
        let sample = self.sound.get(self.place).copied();
        self.place += 1;
        Some(self.filter.pass(sample.unwrap_or(0.0)))
    }
}

/// Goes from one volume to the other. The original does not get louder than 1 on this way and
/// jumps at the end (`0xC85A20`).
fn fade(sound: &mut [f32], from: f32, to: f32) {
    let length = sound.len() as f32;
    for (number, sample) in sound.iter_mut().enumerate() {
        *sample *= from + (to - from) * (number + 1) as f32 / length;
    }
}

#[cfg(test)]
mod tests {
    use super::super::speech::{FRAME, Packer};
    use super::*;
    use std::f32::consts::TAU;

    const PIECE: f64 = 0.04;
    /// The program looks at its speakers so often.
    const TICK: f64 = 0.01;

    fn heard(speech: u8, count: u16) -> Heard {
        Heard {
            from: 2,
            number: 1,
            packing: Packing::OPUS,
            speech,
            count,
            volume: 1.0,
            is_last: false,
            sound: vec![count as u8],
        }
    }

    fn last(speech: u8, count: u16) -> Heard {
        Heard {
            is_last: true,
            volume: 0.0,
            ..heard(speech, count)
        }
    }

    /// A speaker, and a loudspeaker that notes what it has played: the second byte of every
    /// piece, -1 for a guess.
    struct Scene {
        speaker: Speaker,
        now: f64,
        next_turn: f64,
        played: Vec<i32>,
        /// When the first piece began to sound.
        began: Option<f64>,
    }

    impl Scene {
        fn new() -> Self {
            Self {
                speaker: Speaker::new(1),
                now: 10.0,
                next_turn: 0.0,
                played: Vec::new(),
                began: None,
            }
        }

        fn hear(&mut self, heard: &Heard) {
            self.speaker.hear(self.now, heard);
        }

        fn run(&mut self, seconds: f64) {
            for _ in 0..(seconds / TICK).round() as usize {
                self.now += TICK;
                self.speaker.update(self.now);
                if self.now < self.next_turn {
                    continue;
                }
                if let Some(turn) = self.speaker.queue.lock().turn() {
                    self.next_turn = self.now + PIECE - 0.5 * TICK;
                    self.began.get_or_insert(self.now);
                    let piece = turn.piece.map(|piece| i32::from(piece.sound[0]));
                    self.played.push(piece.unwrap_or(-1));
                }
            }
        }

        /// Lets the pieces come, one every 40 ms.
        fn say(&mut self, speech: u8, counts: impl IntoIterator<Item = u16>) {
            for count in counts {
                self.hear(&heard(speech, count));
                self.run(PIECE);
            }
        }

        fn take_played(&mut self) -> Vec<i32> {
            std::mem::take(&mut self.played)
        }
    }

    #[test]
    fn counts_start_again_after_their_largest_number() {
        for (last, now, ahead) in [
            (127, 0, 1),
            (0, 63, 63),
            (0, 64, -64),
            (5, 5, 0),
            (5, 4, -1),
        ] {
            assert_eq!(speeches_since(last, now), ahead);
        }
        for (last, now, ahead) in [(u16::MAX, 0, 1), (0, u16::MAX, -1), (10, 32_778, i16::MIN)] {
            assert_eq!(pieces_since(last, now), ahead);
        }
    }

    #[test]
    fn the_wait_follows_the_rhythm_of_the_pieces() {
        // The table of the original's formula.
        let wait = |jitter: f64, count: usize| {
            let mut rhythm = Rhythm::default();
            for number in 0..count {
                let side = if number % 2 == 0 { 1.0 } else { -1.0 };
                rhythm.note(0.5 + side * jitter);
            }
            (rhythm.wait(PIECE) * 1000.0) as i32
        };
        for (jitter, count, milliseconds) in [
            (0.0, 0, 100),
            (0.0, 32, 75),
            (0.0, 128, 60),
            (0.04, 64, 100),
            (0.1, 64, 175),
            (0.1, 128, 250),
            (0.1, 500, 250),
            (0.4, 128, 750),
        ] {
            assert_eq!(wait(jitter, count), milliseconds, "{jitter}, {count}");
        }
    }

    #[test]
    fn a_speech_waits_and_is_played_in_order() {
        let mut scene = Scene::new();
        let start = scene.now;
        for count in [70, 71, 73, 72, 73, 60, 74] {
            scene.hear(&heard(5, count));
            scene.run(0.02);
        }
        assert!(scene.speaker.is_sounding());
        scene.hear(&last(5, 75));
        scene.run(0.4);
        // Number 60 is from before the beginning, and one 73 is too much.
        assert_eq!(scene.take_played(), [70, 71, 72, 73, 74, 75]);
        let wait = scene.began.unwrap() - start;
        assert!((0.09..0.13).contains(&wait), "{wait}");
        assert!(!scene.speaker.is_busy());
    }

    #[test]
    fn a_lost_piece_is_filled_in_and_a_late_one_ignored() {
        let mut scene = Scene::new();
        scene.say(0, [0, 1, 2, 4, 5, 6, 7, 3, 8]);
        scene.hear(&last(0, 9));
        scene.run(0.5);
        assert_eq!(scene.take_played(), [0, 1, 2, -1, 4, 5, 6, 7, 8, 9]);
    }

    #[test]
    fn a_long_gap_is_cut_short() {
        let mut scene = Scene::new();
        scene.say(0, 0..5);
        // Here half a minute is missing, as if somebody wanted to block their own voice.
        scene.say(0, 700..720);
        scene.hear(&last(0, 720));
        scene.run(1.0);
        let played = scene.take_played();
        assert_eq!(played[..5], [0, 1, 2, 3, 4]);
        assert_eq!(played[5..10], [-1; 5]);
        assert_eq!(played[10], i32::from(700_u16 as u8));
        assert_eq!(played.len(), 31);
    }

    #[test]
    fn a_speech_goes_on_when_its_way_has_become_longer() {
        let mut scene = Scene::new();
        scene.say(0, 0..10);
        // From now on everything needs 300 ms more.
        scene.run(0.3);
        scene.say(0, 10..40);
        scene.hear(&last(0, 40));
        scene.run(1.0);
        let played = scene.take_played();
        assert_eq!(played[..10], [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let guesses = played.iter().filter(|&&piece| piece == -1).count();
        assert_eq!(guesses, 5);
        let rest: Vec<i32> = played.into_iter().skip(15).collect();
        assert_eq!(rest, (10..=40).collect::<Vec<_>>());
    }

    #[test]
    fn a_pile_is_skipped_at_the_beginning() {
        let mut scene = Scene::new();
        for count in 0..12 {
            scene.hear(&heard(0, count));
        }
        scene.run(PIECE);
        scene.say(0, 12..20);
        scene.hear(&last(0, 20));
        scene.run(1.0);
        let played = scene.take_played();
        assert!((8..13).contains(&played[0]), "{played:?}");
        assert_eq!(*played.last().unwrap(), 20);
        // A few pieces are no pile.
        for count in 21..26 {
            scene.hear(&heard(1, count));
        }
        scene.run(1.0);
        assert_eq!(scene.take_played()[..5], [21, 22, 23, 24, 25]);
    }

    #[test]
    fn a_new_speech_follows_the_last_one() {
        let mut scene = Scene::new();
        scene.say(1, 0..3);
        scene.hear(&last(1, 3));
        scene.say(2, 4..6);
        // The number alone ends a speech whose last message has been lost.
        scene.say(3, 7..9);
        scene.hear(&last(3, 9));
        scene.run(1.0);
        assert_eq!(scene.take_played(), [0, 1, 2, 3, 4, 5, 7, 8, 9]);
        assert!(!scene.speaker.is_busy());
    }

    #[test]
    fn old_speeches_are_ignored_but_not_for_ever() {
        let mut scene = Scene::new();
        scene.say(70, 0..3);
        scene.hear(&last(70, 3));
        scene.say(69, 1..3);
        // The end has overtaken this one.
        scene.say(70, [2]);
        scene.run(0.5);
        assert_eq!(scene.take_played(), [0, 1, 2, 3]);
        // The same speech goes on when the listener comes back into reach.
        scene.say(70, 10..12);
        scene.hear(&last(70, 12));
        scene.run(0.5);
        assert_eq!(scene.take_played(), [10, 11, 12]);
        // Whoever has missed very many speeches would hear nothing in the original.
        scene.run(2.0);
        scene.say(10, 50..52);
        scene.run(0.5);
        assert_eq!(scene.take_played()[..2], [50, 51]);
    }

    #[test]
    fn whoever_begins_anew_is_heard_at_once() {
        let mut scene = Scene::new();
        scene.say(90, 500..503);
        let anew = |count| Heard {
            number: 7,
            ..heard(0, count)
        };
        for count in 0..3 {
            scene.hear(&anew(count));
            scene.run(PIECE);
        }
        scene.run(0.3);
        let played = scene.take_played();
        assert_eq!(
            played[..6],
            [500, 501, 502, 0, 1, 2].map(|count| count % 256)
        );
    }

    #[test]
    fn a_speech_without_an_end_is_ended() {
        let mut scene = Scene::new();
        scene.say(0, 0..4);
        scene.run(1.4);
        assert!(scene.speaker.is_busy() && !scene.speaker.is_sounding());
        scene.run(0.2);
        assert!(!scene.speaker.is_busy());
        assert_eq!(scene.take_played(), [0, 1, 2, 3, -1, -1, -1, -1, -1]);
    }

    #[test]
    fn nothing_piles_up_without_a_loudspeaker() {
        let mut speaker = Speaker::new(1);
        let mut now = 0.0;
        for speech in 0..100_u16 {
            for step in 0..20 {
                let piece = heard(speech as u8, speech * 20 + step);
                let is_last = step == 19;
                speaker.hear(now, &Heard { is_last, ..piece });
                speaker.update(now);
                now += PIECE;
            }
        }
        assert!(speaker.queue.lock().speeches.len() <= MOST_SPEECHES);
        now += 5.0;
        for _ in 0..MOST_SPEECHES * 200 {
            now += PIECE;
            speaker.update(now);
        }
        assert!(!speaker.is_busy());
        for count in 0..1000 {
            speaker.hear(now, &heard(100, count));
        }
        assert_eq!(speaker.queue.lock().speeches[0].pieces.len(), MOST_PIECES);
    }

    /// What a loudspeaker plays, in blocks of 40 ms.
    fn listen(pieces: &[Heard], volume: f32) -> Vec<f32> {
        let mut speaker = Speaker::new(1);
        speaker.set_volume(volume);
        let mut stream = speaker.stream();
        let mut sound: Vec<f32> = Vec::new();
        for number in 0..pieces.len() + 10 {
            if let Some(piece) = pieces.get(number) {
                speaker.hear(number as f64 * PIECE, piece);
            }
            for tick in 1..=4 {
                speaker.update(number as f64 * PIECE + f64::from(tick) * TICK);
                sound.extend(stream.by_ref().take(FRAME / 4));
            }
        }
        sound
    }

    fn tone(pieces: u16, loudness: f32, volume: f32) -> Vec<Heard> {
        let mut packer = Packer::default();
        let pieces = (0..pieces).map(|count| {
            let first = usize::from(count) * FRAME;
            let sample = |number| (TAU * 300.0 * number as f32 / RATE as f32).sin();
            let sound: Vec<f32> = (first..first + FRAME)
                .map(|number| loudness * sample(number))
                .collect();
            Heard {
                sound: packer.pack(&sound).unwrap(),
                volume,
                ..heard(0, count)
            }
        });
        let mut pieces: Vec<Heard> = pieces.collect();
        if let Some(end) = pieces.last_mut() {
            (end.is_last, end.volume) = (true, 0.0);
        }
        pieces
    }

    fn loudness(sound: &[f32]) -> f32 {
        let power: f32 = sound.iter().map(|sample| sample * sample).sum();
        (power / sound.len() as f32).sqrt() * std::f32::consts::SQRT_2
    }

    #[test]
    fn a_voice_fades_in_and_out() {
        let sound = listen(&tone(10, 0.2, 2.0), 1.0);
        let blocks: Vec<f32> = sound.chunks(FRAME / 4).map(loudness).collect();
        let begin = blocks.iter().position(|&block| block > 0.005).unwrap();
        assert!((9..14).contains(&begin), "{begin}");
        assert!(blocks[begin] < 0.15 && blocks[begin] < blocks[begin + 3]);
        for block in &blocks[begin + 5..begin + 35] {
            assert!((block - 0.4).abs() < 0.08, "{blocks:?}");
        }
        assert!(
            blocks[begin + 41..].iter().all(|&block| block < 0.01),
            "{blocks:?}"
        );
        // Quieter for a listener who speaks, and not at all for one who has muted the speaker.
        let half = listen(&tone(10, 0.2, 2.0), 0.5);
        let [half, whole] = [half, sound].map(|sound| loudness(&sound));
        assert!((half / whole - 0.5).abs() < 0.03, "{half}, {whole}");
        assert_eq!(loudness(&listen(&tone(10, 0.2, 2.0), 0.0)), 0.0);
    }

    #[test]
    fn a_loud_voice_is_rounded_and_nonsense_does_no_harm() {
        let mut speaker = Speaker::new(1);
        let mut stream = speaker.stream();
        let mut pieces = tone(20, 0.9, 2.0);
        let mut random = fastrand::Rng::with_seed(3);
        for piece in &mut pieces[10..] {
            piece.sound = (0..random.usize(..90)).map(|_| random.u8(..)).collect();
        }
        for (number, piece) in pieces.iter().enumerate() {
            speaker.hear(number as f64 * PIECE, piece);
        }
        speaker.update(0.99);
        speaker.update(1.0);
        assert!(speaker.is_sounding());
        for _ in 0..30 {
            stream.refill();
            assert!(stream.sound.iter().all(|sample| sample.abs() <= 1.0));
        }
        assert!(!speaker.is_busy());
    }

    #[test]
    fn a_format_that_nobody_knows_is_not_played() {
        let mut speaker = Speaker::new(1);
        let packing = Packing {
            frame: 0,
            ..Packing::OPUS
        };
        speaker.hear(
            0.0,
            &Heard {
                packing,
                ..heard(0, 0)
            },
        );
        assert!(!speaker.is_busy());
        assert_eq!(speaker.stream().next(), Some(0.0));
    }
}
