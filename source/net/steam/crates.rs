//! What players have got out of their crates. Whoever opens one sends Steam's signed answer around
//! (`ClientHandle.ReceiveSerializedDrop` `0xD40840`), and Steam reads it here. Nothing in this
//! file opens a crate or changes what anybody owns.

use super::super::loot::Loot;
use super::super::packet::{PlayerId, short};
use super::items::{Answer, PATIENCE, inventory};
use bevy::log::info;
use std::collections::VecDeque;
use std::time::Instant;
use steamworks::sys::EResult;

/// So many lists can wait for Steam. More come only from a changed host.
const MOST_WAITING: usize = 16;

struct Question {
    /// Who says that the crate was theirs.
    owner: PlayerId,
    answer: Answer,
    since: Instant,
}

/// The lists of the lobby that this player is in.
#[derive(Default)]
pub struct Crates {
    unread: VecDeque<(PlayerId, Vec<u8>)>,
    asked: Option<Question>,
    /// What has been read and has not been fetched.
    pub read: Vec<(PlayerId, Vec<Loot>)>,
}

impl Crates {
    /// Lets Steam read a list, unless too many wait already.
    pub fn ask(&mut self, owner: PlayerId, list: Vec<u8>) {
        if self.unread.len() < MOST_WAITING {
            self.unread.push_back((owner, list));
        }
    }

    /// Runs once in every frame.
    pub fn update(&mut self) {
        if self.asked.is_none() {
            self.asked = self.next_question();
        }
        let Some(question) = &self.asked else {
            return;
        };
        let owner = question.owner;
        match question.answer.state() {
            EResult::k_EResultPending if question.since.elapsed() < PATIENCE => return,
            EResult::k_EResultOK | EResult::k_EResultExpired if question.answer.is_about(owner) => {
                let items = question.answer.items().into_iter();
                let items = items.map(|(item, tags)| Loot::read(item, &tags));
                self.read.push((owner, items.collect()));
            }
            state => info!(
                "Nobody knows what was in the crate of player {}: {state:?}",
                short(owner)
            ),
        }
        self.asked = None;
    }

    fn next_question(&mut self) -> Option<Question> {
        if self.unread.is_empty() || inventory().is_null() {
            return None;
        }
        let (owner, list) = self.unread.pop_front()?;
        Some(Question {
            owner,
            answer: Answer::about(&list)?,
            since: Instant::now(),
        })
    }
}
