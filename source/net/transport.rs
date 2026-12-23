//! What the protocol needs from the network, so that the same session code runs over Steam
//! ([`super::steam`]) and over a lobby inside one process ([`MemoryLobby`]) in the tests.

use super::loot::Loot;
use super::outfit::{Look, Worn};
use super::packet::{Delivery, PlayerId};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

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

/// Width and height of a player's picture, in points.
pub const PORTRAIT: usize = 32;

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

    /// The small picture that a player has on Steam: [`PORTRAIT`] times [`PORTRAIT`] points of
    /// red, green, blue and opacity, the top row first. `None` as long as Steam has none.
    /// Nothing waits here.
    fn portrait(&self, player: PlayerId) -> Option<Vec<u8>>;

    /// A lobby setting, `None` when it is missing or empty.
    fn lobby_data(&self, key: &str) -> Option<String>;

    /// Changes a lobby setting. Only the owner can.
    fn set_lobby_data(&mut self, key: &str, value: &str);

    /// How many players may be in the lobby. `None` as long as that is not known.
    fn member_limit(&self) -> Option<usize>;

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

    /// The list of what this player wears, signed by Steam. It is empty until Steam has made it.
    fn own_outfit(&self) -> Vec<u8> {
        Vec::new()
    }

    /// Asks Steam what stands on the list of a player. The answer comes with
    /// [`outfits`](Self::outfits).
    fn read_outfit(&mut self, _owner: PlayerId, _list: Vec<u8>) {}

    /// What has become of the lists since the last call: the items, or nothing if there was no
    /// answer. A list that belongs to somebody else is not among them.
    fn outfits(&mut self) -> Vec<(PlayerId, Option<Vec<Worn>>)> {
        Vec::new()
    }

    /// Asks Steam what stands on the list that a player sends around after they have opened a
    /// crate: first the crate, which is used up, and then what was in it. The answer comes with
    /// [`crates`](Self::crates).
    fn read_crate(&mut self, owner: PlayerId, list: Vec<u8>);

    /// The lists that have been read since the last call. One without an answer, or of somebody
    /// else, is not among them.
    fn crates(&mut self) -> Vec<(PlayerId, Vec<Loot>)>;
}

/// A lobby inside one process. Clones share the same lobby.
#[derive(Clone, Default)]
pub struct MemoryLobby(Arc<Mutex<LobbyState>>);

#[derive(Default)]
struct LobbyState {
    members: Vec<PlayerId>,
    member_limit: Option<usize>,
    names: HashMap<PlayerId, String>,
    portraits: HashMap<PlayerId, Vec<u8>>,
    data: HashMap<String, String>,
    departures: HashMap<PlayerId, u32>,
    /// What the players wear, as [`signed`] lists.
    outfits: HashMap<PlayerId, Vec<u8>>,
    inbox: HashMap<PlayerId, VecDeque<Incoming>>,
    /// How many seconds a message to somebody else needs, at least and at most. Without it
    /// everything is there at once.
    distance: Option<[f64; 2]>,
    /// In the order of sending.
    on_the_way: Vec<Travelling>,
    /// Pairs that cannot reach each other, lower id first.
    blocked: HashSet<(PlayerId, PlayerId)>,
    drop_every: Option<u32>,
    unreliable_sent: u32,
    /// Everything that has been sent, if somebody wants to know.
    log: Option<Vec<Sent>>,
}

/// A message that has not arrived yet.
struct Travelling {
    arrives: Instant,
    to: PlayerId,
    delivery: Delivery,
    message: Incoming,
}

impl LobbyState {
    fn deliver(&mut self, to: PlayerId, delivery: Delivery, message: Incoming) {
        let Some([shortest, longest]) = self.distance.filter(|_| to != message.from) else {
            return self.arrive(to, message);
        };
        let way = shortest + (longest - shortest) * fastrand::f64();
        let mut arrives = Instant::now() + Duration::from_secs_f64(way);
        if delivery == Delivery::Reliable {
            let others = self.on_the_way.iter().filter(|other| {
                (other.delivery, other.to, other.message.from) == (delivery, to, message.from)
            });
            arrives = others
                .map(|other| other.arrives)
                .fold(arrives, Instant::max);
        }
        self.on_the_way.push(Travelling {
            arrives,
            to,
            delivery,
            message,
        });
    }

    fn arrive(&mut self, to: PlayerId, message: Incoming) {
        if let Some(inbox) = self.inbox.get_mut(&to) {
            inbox.push_back(message);
        }
    }

    /// Brings what has been on its way for long enough.
    fn bring(&mut self) {
        let now = Instant::now();
        let due = self.on_the_way.extract_if(.., |other| other.arrives <= now);
        let mut due: Vec<Travelling> = due.collect();
        due.sort_by_key(|other| other.arrives);
        for Travelling { to, message, .. } in due {
            self.arrive(to, message);
        }
    }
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

/// Stands for a list that Steam has signed: its owner, then a line for every item with its
/// number and its tags.
pub fn signed(owner: PlayerId, items: &[(i32, &str)]) -> Vec<u8> {
    let items = items.iter().map(|(item, tags)| format!("\n{item} {tags}"));
    format!("{owner}{}", items.collect::<String>()).into_bytes()
}

/// Reads a [`signed`] list, every item with `read` from its number and its tags. Like Steam, it
/// only believes the owner.
fn read_signed<T>(owner: PlayerId, list: &[u8], read: impl Fn(i32, &str) -> T) -> Option<Vec<T>> {
    let mut lines = str::from_utf8(list).ok()?.lines();
    if lines.next()? != owner.to_string() {
        return None;
    }
    let items = lines.map(|line| {
        let (item, tags) = line.split_once(' ')?;
        Some(read(item.parse().ok()?, tags))
    });
    items.collect()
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
            read: Vec::new(),
            crates: Vec::new(),
        }
    }

    /// Gives a player a picture.
    pub fn paint(&self, player: PlayerId, portrait: Vec<u8>) {
        self.state().portraits.insert(player, portrait);
    }

    /// Lets a player wear these items, each with its number and its tags.
    pub fn dress(&self, player: PlayerId, items: &[(i32, &str)]) {
        self.state().outfits.insert(player, signed(player, items));
    }

    /// Removes a player. When the owner leaves, Steam gives the lobby to somebody else.
    pub fn leave(&self, player: PlayerId) {
        let mut lobby = self.state();
        lobby.members.retain(|&member| member != player);
        lobby.inbox.remove(&player);
        lobby.on_the_way.retain(|other| other.to != player);
        *lobby.departures.entry(player).or_default() += 1;
    }

    pub fn set_data(&self, key: &str, value: &str) {
        self.state().data.insert(key.to_owned(), value.to_owned());
    }

    /// Says how many players may be in the lobby. Nobody is turned away here if there are more.
    pub fn limit_members(&self, limit: usize) {
        self.state().member_limit = Some(limit);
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

    /// Lets everything that is sent to others travel for so many seconds of the real clock, at
    /// least and at most. Unreliable messages overtake each other then.
    pub fn keep_apart(&self, seconds: Option<[f64; 2]>) {
        self.state().distance = seconds;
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
    /// The lists that have been read and not been fetched.
    read: Vec<(PlayerId, Option<Vec<Worn>>)>,
    crates: Vec<(PlayerId, Vec<Loot>)>,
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

    fn portrait(&self, player: PlayerId) -> Option<Vec<u8>> {
        self.lobby.state().portraits.get(&player).cloned()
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

    fn member_limit(&self) -> Option<usize> {
        self.lobby.state().member_limit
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
        let bytes = message.to_vec();
        let message = Incoming {
            from,
            channel,
            bytes,
        };
        lobby.deliver(to, delivery, message);
    }

    fn receive(&mut self) -> Vec<Incoming> {
        let mut lobby = self.lobby.state();
        lobby.bring();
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
        let mut lobby = self.lobby.state();
        lobby
            .on_the_way
            .retain(|other| (other.to, other.message.from) != (player, self.me));
        if let Some(inbox) = lobby.inbox.get_mut(&player) {
            inbox.retain(|message| message.from != self.me);
        }
    }

    fn own_outfit(&self) -> Vec<u8> {
        let lobby = self.lobby.state();
        lobby.outfits.get(&self.me).cloned().unwrap_or_default()
    }

    fn read_outfit(&mut self, owner: PlayerId, list: Vec<u8>) {
        let items = read_signed(owner, &list, |item, tags| Worn {
            item,
            look: Look::read(tags),
        });
        self.read.extend(items.map(|items| (owner, Some(items))));
    }

    fn outfits(&mut self) -> Vec<(PlayerId, Option<Vec<Worn>>)> {
        std::mem::take(&mut self.read)
    }

    fn read_crate(&mut self, owner: PlayerId, list: Vec<u8>) {
        let items = read_signed(owner, &list, Loot::read);
        self.crates.extend(items.map(|items| (owner, items)));
    }

    fn crates(&mut self) -> Vec<(PlayerId, Vec<Loot>)> {
        std::mem::take(&mut self.crates)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_way_keeps_reliable_messages_in_order_and_loses_nothing() {
        let lobby = MemoryLobby::new();
        let [mut here, mut there] = [1, 2].map(|id| lobby.join(id, "Somebody"));
        lobby.keep_apart(Some([0.02, 0.05]));
        for number in 0..100 {
            here.send(2, 0, Delivery::Reliable, &[number]);
            here.send(2, 1, Delivery::Unreliable, &[number]);
        }
        here.send(1, 0, Delivery::Reliable, &[7]);
        assert_eq!(here.receive().len(), 1);
        assert_eq!(there.receive(), []);

        let start = Instant::now();
        let mut arrived = [Vec::new(), Vec::new()];
        while start.elapsed() < Duration::from_secs(5) && arrived.iter().any(|a| a.len() < 100) {
            for message in there.receive() {
                arrived[message.channel as usize].push(message.bytes[0]);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let sent: Vec<u8> = (0..100).collect();
        assert_eq!(arrived[0], sent);
        assert_ne!(arrived[1], sent);
        arrived[1].sort_unstable();
        assert_eq!(arrived[1], sent);
    }

    #[test]
    fn what_is_on_its_way_is_lost_when_the_line_is_closed() {
        let lobby = MemoryLobby::new();
        let [mut here, mut there] = [1, 2].map(|id| lobby.join(id, "Somebody"));
        lobby.keep_apart(Some([0.0, 0.0]));
        here.send(2, 0, Delivery::Reliable, &[1]);
        here.close(2);
        assert_eq!(there.receive(), []);
        here.send(2, 0, Delivery::Reliable, &[2]);
        lobby.leave(2);
        let mut there = lobby.join(2, "Somebody");
        assert_eq!(there.receive(), []);
        here.send(2, 0, Delivery::Reliable, &[3]);
        assert_eq!(there.receive().len(), 1);
    }
}
