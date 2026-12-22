//! What the protocol needs from the network, so that the same session code runs over Steam
//! ([`super::steam`]) and over a lobby inside one process ([`MemoryLobby`]) in the tests.

use super::packet::{Delivery, PlayerId};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// One received message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    pub from: PlayerId,
    pub channel: u32,
    pub bytes: Vec<u8>,
}

/// State of the direct connection to another player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    /// Never opened, closed or failed.
    Closed,
    /// Steam is still looking for a route or waiting for the other side.
    Opening,
    Open,
}

/// The lobby this player is in and the direct connections to its members.
pub trait Link: Send + Sync {
    fn me(&self) -> PlayerId;

    /// Everybody in the lobby, this player included.
    fn members(&self) -> Vec<PlayerId>;

    /// How often this player has left the lobby since we came in. Whoever goes and returns
    /// between two looks at [`members`](Self::members) is new for everybody, although the
    /// list is the same. The connection to them ends when they go.
    fn departures(&self, player: PlayerId) -> u32;

    /// The lobby owner, who is the host.
    fn owner(&self) -> PlayerId;

    /// A player's Steam name; empty until Steam knows it.
    fn name(&self, player: PlayerId) -> String;

    /// A lobby setting, `None` when it is missing or empty.
    fn lobby_data(&self, key: &str) -> Option<String>;

    /// Changes a lobby setting. Only the owner can.
    fn set_lobby_data(&mut self, key: &str, value: &str);

    /// Sends one message. A message to this player arrives in the next
    /// [`receive`](Self::receive), because the host is also a player. Failures are not
    /// reported here; Steam learns of them later and [`connection`](Self::connection)
    /// shows them.
    fn send(&mut self, to: PlayerId, channel: u32, delivery: Delivery, message: &[u8]);

    /// Everything that arrived since the last call. Reliable messages of one sender on one
    /// channel are in the order they were sent.
    fn receive(&mut self) -> Vec<Incoming>;

    fn connection(&self, player: PlayerId) -> Connection;

    /// Lets a player open a connection to us (`SteamManager.NewAcceptP2P` `0x114EE90`).
    fn accept(&mut self, player: PlayerId);

    /// Ends the connection to a player (`SteamManager.StopP2P` `0x114F9D0`). What is still on
    /// its way to them gets lost.
    fn close(&mut self, player: PlayerId);
}

/// A lobby inside one process. Clones share the same lobby.
#[derive(Clone, Default)]
pub struct MemoryLobby(Arc<Mutex<LobbyState>>);

#[derive(Default)]
struct LobbyState {
    members: Vec<PlayerId>,
    names: HashMap<PlayerId, String>,
    data: HashMap<String, String>,
    departures: HashMap<PlayerId, u32>,
    inbox: HashMap<PlayerId, VecDeque<Incoming>>,
    /// Pairs that cannot reach each other, lower id first.
    blocked: HashSet<(PlayerId, PlayerId)>,
    drop_every: Option<u32>,
    unreliable_sent: u32,
    /// Everything that has been sent, if somebody wants to know.
    log: Option<Vec<Sent>>,
}

/// A message that went through a [`MemoryLobby`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub from: PlayerId,
    pub to: PlayerId,
    pub channel: u32,
    pub delivery: Delivery,
    pub bytes: Vec<u8>,
}

fn pair(a: PlayerId, b: PlayerId) -> (PlayerId, PlayerId) {
    (a.min(b), a.max(b))
}

impl MemoryLobby {
    pub fn new() -> Self {
        Self::default()
    }

    /// Remembers all messages for [`Self::take_sent`].
    pub fn recorded() -> Self {
        let lobby = Self::default();
        lobby.state().log = Some(Vec::new());
        lobby
    }

    fn state(&self) -> MutexGuard<'_, LobbyState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a player; the first one owns the lobby, like the player who creates it.
    pub fn join(&self, player: PlayerId, name: &str) -> MemoryLink {
        let mut lobby = self.state();
        lobby.members.push(player);
        lobby.names.insert(player, name.to_owned());
        lobby.inbox.entry(player).or_default();
        MemoryLink {
            me: player,
            lobby: self.clone(),
        }
    }

    /// Removes a player. When the owner leaves, Steam gives the lobby to somebody else.
    pub fn leave(&self, player: PlayerId) {
        let mut lobby = self.state();
        lobby.members.retain(|&member| member != player);
        lobby.inbox.remove(&player);
        *lobby.departures.entry(player).or_default() += 1;
    }

    pub fn set_data(&self, key: &str, value: &str) {
        self.state().data.insert(key.to_owned(), value.to_owned());
    }

    /// Breaks or repairs the direct connection between two players.
    pub fn block(&self, a: PlayerId, b: PlayerId, blocked: bool) {
        let mut lobby = self.state();
        if blocked {
            lobby.blocked.insert(pair(a, b));
        } else {
            lobby.blocked.remove(&pair(a, b));
        }
    }

    /// Loses every n-th unreliable message.
    pub fn drop_every(&self, n: Option<u32>) {
        self.state().drop_every = n;
    }

    /// Takes the log of everything sent since the last call.
    pub fn take_sent(&self) -> Vec<Sent> {
        let mut lobby = self.state();
        lobby.log.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Puts raw bytes into a player's inbox, for damaged and forged messages.
    pub fn inject(&self, to: PlayerId, message: Incoming) {
        if let Some(inbox) = self.state().inbox.get_mut(&to) {
            inbox.push_back(message);
        }
    }
}

/// One player's end of a [`MemoryLobby`].
pub struct MemoryLink {
    me: PlayerId,
    lobby: MemoryLobby,
}

impl Link for MemoryLink {
    fn me(&self) -> PlayerId {
        self.me
    }

    fn members(&self) -> Vec<PlayerId> {
        self.lobby.state().members.clone()
    }

    fn departures(&self, player: PlayerId) -> u32 {
        let lobby = self.lobby.state();
        lobby.departures.get(&player).copied().unwrap_or(0)
    }

    fn owner(&self) -> PlayerId {
        self.lobby.state().members.first().copied().unwrap_or(0)
    }

    fn name(&self, player: PlayerId) -> String {
        self.lobby
            .state()
            .names
            .get(&player)
            .cloned()
            .unwrap_or_default()
    }

    fn lobby_data(&self, key: &str) -> Option<String> {
        let lobby = self.lobby.state();
        lobby.data.get(key).filter(|v| !v.is_empty()).cloned()
    }

    fn set_lobby_data(&mut self, key: &str, value: &str) {
        if self.owner() == self.me {
            self.lobby.set_data(key, value);
        }
    }

    fn send(&mut self, to: PlayerId, channel: u32, delivery: Delivery, message: &[u8]) {
        let from = self.me;
        let mut lobby = self.lobby.state();
        if let Some(log) = &mut lobby.log {
            log.push(Sent {
                from,
                to,
                channel,
                delivery,
                bytes: message.to_vec(),
            });
        }
        if lobby.blocked.contains(&pair(from, to)) || !lobby.members.contains(&from) {
            return;
        }
        if delivery == Delivery::Unreliable {
            lobby.unreliable_sent += 1;
            let sent = lobby.unreliable_sent;
            if lobby.drop_every.is_some_and(|n| sent.is_multiple_of(n)) {
                return;
            }
        }
        if let Some(inbox) = lobby.inbox.get_mut(&to) {
            inbox.push_back(Incoming {
                from,
                channel,
                bytes: message.to_vec(),
            });
        }
    }

    fn receive(&mut self) -> Vec<Incoming> {
        let mut lobby = self.lobby.state();
        lobby
            .inbox
            .get_mut(&self.me)
            .map(|inbox| inbox.drain(..).collect())
            .unwrap_or_default()
    }

    fn connection(&self, player: PlayerId) -> Connection {
        let lobby = self.lobby.state();
        if lobby.members.contains(&player) && !lobby.blocked.contains(&pair(self.me, player)) {
            Connection::Open
        } else {
            Connection::Closed
        }
    }

    fn accept(&mut self, _player: PlayerId) {}

    fn close(&mut self, player: PlayerId) {
        if let Some(inbox) = self.lobby.state().inbox.get_mut(&player) {
            inbox.retain(|message| message.from != self.me);
        }
    }
}
