//! Everybody the host has registered (`LobbyManager.clients`).

use super::super::budget::Budget;
use super::super::items::Inventory;
use super::super::packet::PlayerId;
use super::super::wire::Blob;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

/// Places in the original's list; it is larger than any Steam lobby of the game.
const PLACES: usize = 256;

/// Players who cannot come back while the program runs (`LobbyManager.bannedPlayers`,
/// which is static). Every lobby that the program opens gets a copy of the same list.
#[derive(Debug, Clone, Default)]
pub struct BanList(Arc<Mutex<BTreeSet<PlayerId>>>);

impl BanList {
    pub(super) fn add(&self, player: PlayerId) {
        let mut players = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        players.insert(player);
    }

    pub fn contains(&self, player: PlayerId) -> bool {
        let players = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        players.contains(&player)
    }
}

/// `Client`: what the host remembers about a player over all maps.
pub(super) struct Member {
    pub id: PlayerId,
    /// `activePlayer`: gets a body in the next round instead of watching.
    pub takes_part: bool,
    /// `isLoading`: has begun to load the current map.
    pub loading: bool,
    /// `readyToLoad`: has loaded the current map.
    pub loaded: bool,
    /// Shows the current map.
    pub in_scene: bool,
    /// Round trip in milliseconds, as reported by the player.
    pub ping: i32,
    pub streamer_mode: bool,
    /// The player's cosmetics as Steam signed them, unread.
    pub cosmetics: Option<Blob>,
    pub inventory: Inventory,
    pub may_punch_at: f64,
    pub may_chat_at: f64,
    /// When this player can be told once more about the own body and about everybody's.
    pub shows_own_at: f64,
    pub shows_all_at: f64,
    pub budget: Budget,
}

impl Member {
    fn new(id: PlayerId) -> Self {
        Self {
            id,
            takes_part: false,
            loading: false,
            loaded: false,
            in_scene: false,
            ping: 0,
            streamer_mode: false,
            cosmetics: None,
            inventory: Inventory::default(),
            may_punch_at: f64::NEG_INFINITY,
            may_chat_at: f64::NEG_INFINITY,
            shows_own_at: f64::NEG_INFINITY,
            shows_all_at: f64::NEG_INFINITY,
            budget: Budget::default(),
        }
    }
}

#[derive(Default)]
pub(super) struct Members {
    /// The place in this list is the player's number minus one.
    places: Vec<Option<Member>>,
}

impl Members {
    /// Registers a player in the first free place. `None` when the list is full.
    pub fn add(&mut self, id: PlayerId) -> Option<&mut Member> {
        let index = match self.places.iter().position(Option::is_none) {
            Some(free) => free,
            None if self.places.len() < PLACES => {
                self.places.push(None);
                self.places.len() - 1
            }
            None => return None,
        };
        Some(self.places[index].insert(Member::new(id)))
    }

    pub fn remove(&mut self, id: PlayerId) -> bool {
        let place = self
            .places
            .iter_mut()
            .find(|place| place.as_ref().is_some_and(|member| member.id == id));
        place.is_some_and(|place| place.take().is_some())
    }

    pub fn all(&self) -> impl Iterator<Item = &Member> {
        self.places.iter().flatten()
    }

    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Member> {
        self.places.iter_mut().flatten()
    }

    pub fn get(&self, id: PlayerId) -> Option<&Member> {
        self.all().find(|member| member.id == id)
    }

    pub fn get_mut(&mut self, id: PlayerId) -> Option<&mut Member> {
        self.all_mut().find(|member| member.id == id)
    }

    /// The number shown in front of a player's name, starting at 1.
    pub fn number(&self, id: PlayerId) -> Option<i32> {
        let place = self
            .places
            .iter()
            .position(|place| place.as_ref().is_some_and(|member| member.id == id))?;
        i32::try_from(place + 1).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_free_number_goes_to_the_next_player() {
        let mut members = Members::default();
        for id in [10, 20, 30] {
            assert!(members.add(id).is_some());
        }
        assert_eq!(members.number(20), Some(2));
        assert!(members.remove(20));
        assert!(!members.remove(20));
        assert_eq!(members.number(30), Some(3));
        members.add(40);
        assert_eq!(members.number(40), Some(2));
        let order: Vec<PlayerId> = members.all().map(|member| member.id).collect();
        assert_eq!(order, [10, 40, 30]);
    }
}
