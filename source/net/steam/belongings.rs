//! Everything that belongs to this player (`SteamInventory.TryLoadInventory` `0xD902E0`).
//!
//! This only reads: Steam gives its list once when it is needed for the first time, and whenever
//! somebody wants to look at it. No code in this program grants, opens, exchanges, consumes, sells
//! or buys anything, and there must be none.

use super::super::lobby::LobbyEvent;
use super::super::packet::PlayerId;
use super::super::wardrobe::Stack;
use super::items::{Answer, PATIENCE, inventory};
use bevy::log::{info, warn};
use std::mem;
use std::time::{Duration, Instant};
use steamworks::sys::EResult;

/// Steam can name nothing at first. The original then asks again after a second
/// (`TryRefreshInventory` `0xD90420`), over and over. Whoever owns nothing gets an answer here.
const PAUSE: Duration = Duration::from_secs(1);
const MOST_TRIES: u32 = 5;

/// An [`Answer`] of Steam, or a stand-in for tests.
trait Reply: Send + Sync {
    fn state(&self) -> EResult;
    fn is_about(&self, player: PlayerId) -> bool;
    fn stacks(&self) -> Vec<Stack>;
}

impl Reply for Answer {
    fn state(&self) -> EResult {
        self.state()
    }

    fn is_about(&self, player: PlayerId) -> bool {
        self.is_about(player)
    }

    fn stacks(&self) -> Vec<Stack> {
        self.stacks()
    }
}

/// `None`: Steam does not even take the question.
fn ask_steam() -> Option<Box<dyn Reply>> {
    let is_there = !inventory().is_null();
    let answer = is_there.then(Answer::about_everything).flatten()?;
    Some(Box::new(answer))
}

#[derive(Default)]
enum Question {
    #[default]
    Nobody,
    /// It is time to ask Steam then.
    Wanted(Instant),
    Asked {
        answer: Box<dyn Reply>,
        since: Instant,
    },
}

#[derive(Default)]
pub struct Belongings {
    question: Question,
    tries_left: u32,
}

impl Belongings {
    /// The original asks once when it starts (`SteamInventory.Start` `0xD8FD60`). Here Steam only
    /// starts with online play or with the page of the player's things. So what has been sold is
    /// known in a lobby, too, when nobody has opened the page.
    pub fn start() -> Self {
        let mut belongings = Self::default();
        belongings.ask();
        belongings
    }

    /// Somebody wants to see it. Whoever asks again before the answer is there gets only one.
    pub fn ask(&mut self) {
        self.tries_left = MOST_TRIES;
        if matches!(self.question, Question::Nobody) {
            self.question = Question::Wanted(Instant::now());
        }
    }

    /// Runs once in every frame.
    pub fn update(&mut self, me: PlayerId) -> Option<LobbyEvent> {
        self.go_on(me, Instant::now(), ask_steam)
    }

    fn go_on(
        &mut self,
        me: PlayerId,
        now: Instant,
        ask: impl FnOnce() -> Option<Box<dyn Reply>>,
    ) -> Option<LobbyEvent> {
        match mem::take(&mut self.question) {
            Question::Wanted(when) if now >= when => {
                self.tries_left = self.tries_left.saturating_sub(1);
                let Some(answer) = ask() else {
                    warn!("Steam does not want to say what belongs to this player");
                    return Some(LobbyEvent::Belongings(None));
                };
                self.question = Question::Asked { answer, since: now };
                None
            }
            Question::Asked { answer, since } if !is_over(&*answer, now - since) => {
                self.question = Question::Asked { answer, since };
                None
            }
            Question::Asked { answer, .. } => self.take(&*answer, me, now),
            waiting => {
                self.question = waiting;
                None
            }
        }
    }

    /// `0xD90F70`.
    fn take(&mut self, answer: &dyn Reply, me: PlayerId, now: Instant) -> Option<LobbyEvent> {
        let state = answer.state();
        if state != EResult::k_EResultOK || !answer.is_about(me) {
            warn!("Steam cannot say what belongs to this player: {state:?}");
            return Some(LobbyEvent::Belongings(None));
        }
        let stacks = answer.stacks();
        if stacks.is_empty() && self.tries_left > 0 {
            self.question = Question::Wanted(now + PAUSE);
            return None;
        }
        info!("{} things belong to this player", stacks.len());
        Some(LobbyEvent::Belongings(Some(stacks)))
    }
}

/// Steam has made up its mind, or it takes too long.
fn is_over(answer: &dyn Reply, waited: Duration) -> bool {
    answer.state() != EResult::k_EResultPending || waited >= PATIENCE
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: PlayerId = 7;

    #[derive(Clone)]
    struct Said {
        state: EResult,
        owner: PlayerId,
        stacks: Vec<Stack>,
    }

    impl Reply for Said {
        fn state(&self) -> EResult {
            self.state
        }

        fn is_about(&self, player: PlayerId) -> bool {
            self.owner == player
        }

        fn stacks(&self) -> Vec<Stack> {
            self.stacks.clone()
        }
    }

    /// Steam with one answer to everything.
    struct Steam {
        belongings: Belongings,
        start: Instant,
        says: Option<Said>,
        questions: usize,
    }

    impl Steam {
        fn new(state: EResult, things: usize) -> Self {
            let says = Said {
                state,
                owner: ME,
                stacks: vec![Stack::default(); things],
            };
            Self {
                belongings: Belongings::default(),
                start: Instant::now(),
                says: Some(says),
                questions: 0,
            }
        }

        fn ask(&mut self) {
            self.belongings.ask();
            // The time of these tests begins now.
            self.start = Instant::now();
        }

        /// The number of things in the answer that has come after so many seconds.
        fn after(&mut self, seconds: f32) -> Option<Option<usize>> {
            let now = self.start + Duration::from_secs_f32(seconds);
            let answer = self.belongings.go_on(ME, now, || {
                self.questions += 1;
                let says = self.says.clone()?;
                Some(Box::new(says))
            });
            answer.map(|event| match event {
                LobbyEvent::Belongings(stacks) => stacks.map(|stacks| stacks.len()),
                other => panic!("{other:?}"),
            })
        }
    }

    #[test]
    fn steam_is_only_asked_when_somebody_wants_to_know() {
        let mut steam = Steam::new(EResult::k_EResultOK, 3);
        assert_eq!((steam.after(0.0), steam.after(5.0)), (None, None));
        assert_eq!(steam.questions, 0);
        steam.ask();
        steam.belongings.ask();
        assert_eq!((steam.after(0.0), steam.after(0.1)), (None, Some(Some(3))));
        assert_eq!((steam.after(0.2), steam.questions), (None, 1));
    }

    #[test]
    fn steam_is_asked_once_when_it_starts() {
        let mut steam = Steam::new(EResult::k_EResultOK, 3);
        steam.belongings = Belongings::start();
        steam.start = Instant::now();
        assert_eq!((steam.after(0.0), steam.after(0.1)), (None, Some(Some(3))));
        assert_eq!((steam.after(60.0), steam.questions), (None, 1));
    }

    #[test]
    fn nobody_waits_for_steam_for_ever() {
        let mut steam = Steam::new(EResult::k_EResultPending, 0);
        steam.ask();
        assert_eq!((steam.after(0.0), steam.after(19.0)), (None, None));
        assert_eq!((steam.after(20.1), steam.questions), (Some(None), 1));

        steam.says = None;
        steam.ask();
        assert_eq!(steam.after(0.0), Some(None));
    }

    #[test]
    fn a_list_of_somebody_else_does_not_count() {
        let mut steam = Steam::new(EResult::k_EResultOK, 3);
        steam.says.as_mut().unwrap().owner = ME + 1;
        steam.ask();
        assert_eq!((steam.after(0.0), steam.after(0.1)), (None, Some(None)));
    }

    #[test]
    fn steam_is_asked_again_when_it_names_nothing() {
        let mut steam = Steam::new(EResult::k_EResultOK, 0);
        steam.ask();
        let mut now = 0.0;
        for question in 1..=MOST_TRIES as usize {
            assert_eq!((steam.after(now), steam.questions), (None, question));
            let answer = steam.after(now + 0.1);
            let is_last = question == MOST_TRIES as usize;
            assert_eq!(answer, is_last.then_some(Some(0)));
            // Not before the next second.
            assert_eq!((steam.after(now + 1.0), steam.questions), (None, question));
            now += 1.2;
        }
        assert_eq!(
            (steam.after(60.0), steam.questions),
            (None, MOST_TRIES as usize)
        );
    }
}
