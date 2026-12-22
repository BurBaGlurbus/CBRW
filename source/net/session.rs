//! One player's way through a lobby: connect to the host, learn the map, load it, ask to be
//! let in, spawn, play, and follow the host to the next map.
//!
//! A [`Session`] only knows the protocol. It tells the game what to do through [`Event`]s,
//! and the game tells it when the slow parts are done ([`Session::map_loaded`],
//! [`Session::scene_started`]).

use super::clock::Repeat;
use super::lobby::key;
use super::movement::Movement;
use super::packet::{
    CHANNEL_FROM_HOST, CHANNEL_TO_HOST, ClientPacket, HostPacket, LeaveReason, LoadingState,
    PeerPacket, PlayerId,
};
use super::tables::net_mode;
use super::transport::{Connection, Incoming, Link};
use super::wire::Blob;
use bevy::math::Vec3;
use std::collections::{BTreeMap, VecDeque};

/// `SteamManager.updateConnectionsRate`: seconds between two looks for broken connections.
const CONNECTION_CHECK: f64 = 10.0;
/// Seconds between two requests for the map. The original asks with every connection check;
/// today's Steam often loses the first messages of a new connection, so this asks sooner.
const MAP_REQUEST: f64 = 3.0;
/// `Transition.StartTransition` `0x15F31D0`: the old map fades out before the new one loads.
/// The host fades as well and would mix up the two maps if anybody were faster.
const FADE: f64 = 0.5;
/// `LoadingScreen.RequestEnterGame` `0x12AC400`.
const ENTER_REQUEST: f64 = 1.0;
/// Seconds after which a player enters although the host does not say that it is there.
const ENTER_PATIENCE: f64 = 4.0;
/// `GameManager.RequestSpawn` `0xE2B0F0`.
const SPAWN_REQUEST: f64 = 5.0;
/// `NetStatus.SlowUpdate` `0xE0EFF0`.
const PING: f64 = 2.5;
/// `NetStatus.SlowerUpdate` `0xE13CC0`.
const PING_REPORT: f64 = 2.0;
/// `NetStatus.pingBuffer`: the reported ping is the average of this many.
const PING_SAMPLES: usize = 10;
/// The host comes first. The other members are contacted once it has answered, or after this
/// many seconds if it does not.
const HOST_FIRST: f64 = 10.0;

/// Items that no game mode hands out. An unmodified host bans whoever uses them
/// (`ServerHandle.UseItem` `0xBFB4E0`): the Rifle and the Double Barrel.
pub const FORBIDDEN_ITEMS: [i32; 2] = [0, 3];
/// `item` of [`ClientPacket::DamagePlayer`] when the world hurts the player: no other
/// negative number is accepted, and only against oneself.
const LOWEST_DAMAGE_SOURCE: i32 = -2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The host has not said yet which map is played.
    WaitingForMap,
    /// This computer loads the map.
    Loading,
    /// The map is ready, but the host has not let this player in yet.
    WaitingToEnter,
    /// The host lets this player in; the world is being built.
    Entering,
    InRound,
    /// The game is over and its winner is shown until the host goes back to the lobby.
    WinScreen,
    /// The lobby is over for this player.
    Left,
}

/// Why the lobby is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    /// The host said so.
    Told(LeaveReason),
    /// The host is gone. Steam hands the lobby to somebody else, but the game ends.
    HostLeft,
}

/// What the game has to do or show.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    MemberJoined(PlayerId),
    MemberLeft(PlayerId),
    /// Load this map (`net::tables`), then call [`Session::map_loaded`].
    LoadMap {
        map: i32,
        mode: i32,
    },
    /// Why the loading screen is still there.
    Waiting(LoadingState),
    /// Show the loaded map, then call [`Session::scene_started`].
    EnterMap,
    /// Everything the host says while a round runs, and a few settings before.
    Host(HostPacket),
    Moved {
        player: PlayerId,
        position: Vec3,
    },
    Turned {
        player: PlayerId,
        yaw: f32,
        pitch: f32,
    },
    Left(Leaving),
}

struct Member {
    /// This player has opened the connection.
    greeted: bool,
}

pub struct Session {
    me: PlayerId,
    /// The lobby owner when this player came in. Later owners are not hosts.
    host: PlayerId,
    /// The host passes movement on, so nobody else needs to be contacted.
    relay: bool,
    stage: Stage,
    map: Option<(i32, i32)>,
    members: BTreeMap<PlayerId, Member>,
    streamer_mode: bool,
    /// When to tell the host that this computer loads the map.
    loading_starts: Option<f64>,
    /// When the host opened the door, which the loading screen notices at its next request.
    admitted_at: Option<f64>,
    /// Requests to enter that the host has not answered.
    unanswered: u32,
    /// The host's last answer was that it still loads the map itself.
    host_loads: bool,
    /// The host needs this player's cosmetics.
    inventory_wanted: bool,
    /// This player has a body or watches.
    spawned: bool,
    entered_at: f64,
    now: f64,
    connection_check: Repeat,
    map_request: Repeat,
    enter_request: Repeat,
    spawn_request: Repeat,
    ping: Repeat,
    ping_report: Repeat,
    /// Round trip times in milliseconds, newest first.
    pings: VecDeque<i32>,
}

impl Session {
    /// Starts in a lobby that this player has just entered.
    pub fn new(now: f64, link: &dyn Link, streamer_mode: bool) -> Self {
        Self {
            me: link.me(),
            host: link.owner(),
            relay: link.lobby_data(key::MOVEMENT_RELAY).is_some(),
            stage: Stage::WaitingForMap,
            map: None,
            members: BTreeMap::new(),
            streamer_mode,
            loading_starts: None,
            admitted_at: None,
            unanswered: 0,
            host_loads: false,
            inventory_wanted: true,
            spawned: false,
            entered_at: now,
            now,
            connection_check: Repeat::after(now, CONNECTION_CHECK),
            map_request: Repeat::after(now, MAP_REQUEST),
            enter_request: Repeat::at_once(ENTER_REQUEST),
            spawn_request: Repeat::at_once(SPAWN_REQUEST),
            ping: Repeat::after(now, PING),
            ping_report: Repeat::after(now, PING_REPORT),
            pings: VecDeque::new(),
        }
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn host(&self) -> PlayerId {
        self.host
    }

    /// Numbers of the current map and mode (`net::tables`).
    pub fn map(&self) -> Option<(i32, i32)> {
        self.map
    }

    /// Everybody in the lobby except this player.
    pub fn others(&self) -> impl Iterator<Item = PlayerId> + '_ {
        self.members.keys().copied().filter(|&id| id != self.me)
    }

    /// Whether the host passes movement on instead of the players sending it to each other.
    pub fn relayed(&self) -> bool {
        self.relay
    }

    /// Average round trip to the host in milliseconds (`NetStatus.GetPing` `0xE0EF40`).
    pub fn ping(&self) -> i32 {
        match self.pings.len() as i32 {
            0 => 0,
            count => self.pings.iter().sum::<i32>() / count,
        }
    }

    /// Runs once in every frame with everything that `link` has received.
    pub fn update(&mut self, now: f64, link: &mut dyn Link, incoming: &[Incoming]) -> Vec<Event> {
        self.now = now;
        let mut events = Vec::new();
        if self.stage != Stage::Left {
            self.follow_members(link, &mut events);
        }
        for message in incoming {
            if self.stage == Stage::Left {
                break;
            }
            match message.channel {
                CHANNEL_FROM_HOST if message.from == self.host => {
                    if let Ok(packet) = HostPacket::decode(&message.bytes) {
                        self.hear_host(packet, &mut events);
                    }
                }
                CHANNEL_TO_HOST => events.extend(self.hear_player(message)),
                _ => {}
            }
        }
        if self.stage != Stage::Left {
            self.connect(link);
            self.repeat_requests(link, &mut events);
        }
        events
    }

    /// The map from [`Event::LoadMap`] is ready to be shown.
    pub fn map_loaded(&mut self) {
        if self.stage == Stage::Loading {
            self.stage = Stage::WaitingToEnter;
            self.enter_request = Repeat::at_once(ENTER_REQUEST);
        }
    }

    /// The world from [`Event::EnterMap`] exists (`GameManager.Start` `0xE2A7C0`). Returns
    /// `false` when the host has moved on in the meantime.
    pub fn scene_started(&mut self, link: &mut dyn Link) -> bool {
        if self.stage != Stage::Entering {
            return false;
        }
        self.stage = Stage::InRound;
        self.spawn_request = Repeat::after(self.now, SPAWN_REQUEST);
        let mode = self.map.and_then(|(_, mode)| net_mode(mode));
        if mode.is_some_and(|mode| !mode.kind.is_free_play()) {
            // `GameMode.Init` `0x105C880`; the lobby and practice have their own.
            self.send(link, &ClientPacket::RequestFreezeTime);
            self.send(link, &ClientPacket::GameModeLoaded);
        }
        self.request_spawn(link);
        self.send(link, &ClientPacket::VoiceEnabled { enabled: false });
        true
    }

    /// Sends a packet to the host. Returns `false` for what an unmodified game never sends:
    /// the host would ban this player for it.
    pub fn send(&self, link: &mut dyn Link, packet: &ClientPacket) -> bool {
        let allowed = match *packet {
            ClientPacket::UseItem { item, .. } => item >= 0 && !FORBIDDEN_ITEMS.contains(&item),
            ClientPacket::DamagePlayer { target, item, .. } => {
                let by_world = target == self.me && item >= LOWEST_DAMAGE_SOURCE;
                (item >= 0 || by_world) && !FORBIDDEN_ITEMS.contains(&item)
            }
            _ => true,
        };
        if allowed {
            let message = packet.encode();
            link.send(self.host, CHANNEL_TO_HOST, packet.delivery(), &message);
        }
        allowed
    }

    /// Sends this player's movement to other players.
    pub fn send_movement(&self, link: &mut dyn Link, movement: &Movement) {
        let message = movement.packet.encode();
        for &player in &movement.to {
            link.send(
                player,
                CHANNEL_TO_HOST,
                movement.packet.delivery(),
                &message,
            );
        }
    }

    /// Notices who came and who left (`SteamManager.PlayerJoinOrLeave` `0x1156F20`).
    fn follow_members(&mut self, link: &mut dyn Link, events: &mut Vec<Event>) {
        let present = link.members();
        let gone: Vec<PlayerId> = self
            .members
            .keys()
            .copied()
            .filter(|player| !present.contains(player))
            .collect();
        for player in gone {
            self.members.remove(&player);
            link.close(player);
            events.push(Event::MemberLeft(player));
            if player == self.host {
                self.stage = Stage::Left;
                events.push(Event::Left(Leaving::HostLeft));
                return;
            }
        }
        for player in present {
            self.members.entry(player).or_insert_with(|| {
                events.push(Event::MemberJoined(player));
                Member { greeted: false }
            });
        }
    }

    /// Opens connections: to the host at once, to the others when the host has answered.
    /// Broken ones are opened again (`SteamManager` `0x114FBD0`).
    fn connect(&mut self, link: &mut dyn Link) {
        let look_for_broken = self.connection_check.is_due(self.now);
        let host_answered = self.map.is_some() || self.now - self.entered_at > HOST_FIRST;
        for (&player, member) in &mut self.members {
            let wanted = player == self.host || (host_answered && !self.relay);
            if player == self.me || !wanted {
                continue;
            }
            if member.greeted {
                if !look_for_broken || link.connection(player) != Connection::Closed {
                    continue;
                }
                link.close(player);
            }
            member.greeted = true;
            link.accept(player);
            let hello = PeerPacket::HandShake;
            link.send(player, CHANNEL_TO_HOST, hello.delivery(), &hello.encode());
        }
    }

    fn repeat_requests(&mut self, link: &mut dyn Link, events: &mut Vec<Event>) {
        // The original sends its cosmetics as soon as it enters the lobby. A host that has
        // not registered the player by then fails to handle them and drops what other players
        // sent in the same moment, so this waits for the host's first word.
        if self.inventory_wanted && self.map.is_some() {
            self.inventory_wanted = false;
            // The equipped cosmetics, signed by Steam. This client has none to show.
            let inventory = Blob(Vec::new());
            self.send(link, &ClientPacket::SerializedInventory { inventory });
        }
        if self.loading_starts.is_some_and(|due| self.now >= due) {
            self.loading_starts = None;
            self.send(link, &ClientPacket::StartedLoading);
        }
        match self.stage {
            Stage::WaitingForMap if self.map_request.is_due(self.now) => {
                self.send(link, &ClientPacket::RequestLoadMap);
            }
            Stage::WaitingToEnter
                if self.loading_starts.is_none() && self.enter_request.is_due(self.now) =>
            {
                if self.may_enter() {
                    self.stage = Stage::Entering;
                    events.push(Event::EnterMap);
                } else {
                    self.unanswered += 1;
                    self.send(link, &ClientPacket::RequestEnterGame);
                }
            }
            Stage::InRound => {
                if !self.spawned && self.spawn_request.is_due(self.now) {
                    self.request_spawn(link);
                }
                if self.ping.is_due(self.now) {
                    let stamp = format!("{:.3}", self.now);
                    self.send(link, &ClientPacket::Ping { stamp });
                }
                if self.ping_report.is_due(self.now) {
                    let milliseconds = self.ping();
                    self.send(link, &ClientPacket::ClientPing { milliseconds });
                }
            }
            _ => {}
        }
    }

    /// After ten seconds the host lets everybody in, even before it is in the map itself.
    /// It would judge a player who asks for a body then by the round before, which is over.
    /// So whoever last heard that the host still loads asks once more.
    fn may_enter(&self) -> bool {
        self.admitted_at
            .is_some_and(|at| !self.host_loads || self.now - at > ENTER_PATIENCE)
    }

    fn request_spawn(&self, link: &mut dyn Link) {
        let streamer_mode = self.streamer_mode;
        self.send(link, &ClientPacket::RequestToSpawn { streamer_mode });
        self.send(link, &ClientPacket::RequestAllPlayers);
    }

    fn hear_host(&mut self, packet: HostPacket, events: &mut Vec<Event>) {
        match packet {
            HostPacket::LoadMap { map, mode } => {
                // A host that is asked twice answers twice (`ClientHandle.LoadMap` `0xD3E920`).
                let on_the_way = matches!(self.stage, Stage::Loading | Stage::WaitingToEnter);
                if on_the_way && self.map == Some((map, mode)) {
                    return;
                }
                self.stage = Stage::Loading;
                self.map = Some((map, mode));
                self.loading_starts = Some(self.now + FADE);
                self.admitted_at = None;
                self.unanswered = 0;
                self.host_loads = false;
                self.spawned = false;
                events.push(Event::LoadMap { map, mode });
            }
            HostPacket::LoadingState { state } => {
                if self.stage == Stage::WaitingToEnter {
                    self.unanswered = self.unanswered.saturating_sub(1);
                    self.host_loads = LoadingState::WaitingForHost == state.into();
                    events.push(Event::Waiting(state.into()));
                }
            }
            // After ten seconds the host lets everybody in. Whoever still loads then must not
            // ask any more: the host would take that as too late and make them watch.
            HostPacket::EnterGame => {
                let loading = matches!(self.stage, Stage::Loading | Stage::WaitingToEnter);
                if !loading || self.loading_starts.is_some() {
                    return;
                }
                self.admitted_at.get_or_insert(self.now);
                if self.unanswered > 0 {
                    self.unanswered -= 1;
                    self.host_loads = false;
                }
            }
            HostPacket::LobbyClosed { reason } => {
                self.stage = Stage::Left;
                events.push(Event::Left(Leaving::Told(reason.into())));
            }
            HostPacket::RequestCosmetics => self.inventory_wanted = true,
            HostPacket::LobbySettings { .. } | HostPacket::SerializedInventory { .. } => {
                events.push(Event::Host(packet));
            }
            // Everything else needs the round's world, as in the original.
            _ if self.stage != Stage::InRound => {}
            HostPacket::ShowWinner { .. } => {
                self.stage = Stage::WinScreen;
                events.push(Event::Host(packet));
            }
            HostPacket::Ping { stamp } => self.measure_ping(&stamp),
            HostPacket::PlayerPosition { player, position } => {
                if player != self.me {
                    events.push(Event::Moved { player, position });
                }
            }
            HostPacket::PlayerRotation { player, yaw, pitch } => {
                if player != self.me {
                    events.push(Event::Turned { player, yaw, pitch });
                }
            }
            HostPacket::SpawnPlayer { player, .. } | HostPacket::SpawnSpectator { player } => {
                self.spawned |= player == self.me;
                events.push(Event::Host(packet));
            }
            _ => events.push(Event::Host(packet)),
        }
    }

    /// Movement straight from another player.
    fn hear_player(&self, message: &Incoming) -> Option<Event> {
        let player = message.from;
        if self.relay
            || self.stage != Stage::InRound
            || player == self.me
            || !self.members.contains_key(&player)
        {
            return None;
        }
        match PeerPacket::decode(&message.bytes).ok()? {
            PeerPacket::HandShake => None,
            PeerPacket::PlayerPosition { position } => Some(Event::Moved { player, position }),
            PeerPacket::PlayerRotation { yaw, pitch } => Some(Event::Turned { player, yaw, pitch }),
        }
    }

    /// The host returned a stamp from [`ClientPacket::Ping`].
    fn measure_ping(&mut self, stamp: &str) {
        let Ok(sent) = stamp.parse::<f64>() else {
            return;
        };
        let seconds = self.now - sent;
        if (0.0..60.0).contains(&seconds) {
            self.pings.push_front((seconds * 1000.0) as i32);
            self.pings.truncate(PING_SAMPLES);
        }
    }
}
