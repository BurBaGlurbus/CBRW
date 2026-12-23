//! One player's way through a lobby: connect to the host, learn the map, load it, ask to be
//! let in, spawn, play, and follow the host to the next map.
//!
//! A [`Session`] only knows the protocol. It tells the game what to do through [`Event`]s,
//! and the game tells it when the slow parts are done ([`Session::map_loaded`],
//! [`Session::scene_started`]).

use super::clock::Repeat;
use super::items::SNOWBALL;
use super::lobby::key;
use super::movement::Movement;
use super::packet::{
    CHANNEL_FROM_HOST, CHANNEL_TO_HOST, ClientPacket, HostPacket, LeaveReason, LoadingState,
    PeerPacket, PlayerId, short,
};
use super::tables::{ModeKind, net_map, net_mode};
use super::transport::{Connection, Incoming, Link};
use super::wire::{Blob, Reader};
use bevy::log::{info, warn};
use bevy::math::Vec3;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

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
/// When its patience ends, the host opens the door before it goes through it: it notices this
/// at its own next request, fades out and builds the map.
const HOST_ARRIVAL: f64 = 2.0;
/// So many requests in a row stay without an answer only when the host does not know this
/// player, for example after a ban (`ServerHandle.PlayerRequestEnterGame` `0xBEB2C0`), or when
/// nothing reaches it at all.
const MOST_UNANSWERED: u32 = 15;
/// `GameManager.RequestSpawn` `0xE2B0F0`.
const SPAWN_REQUEST: f64 = 5.0;
/// Seconds between two questions for the platforms of The Floor Is Lava. The original asks
/// only once and then misses them when the host has not been in the map yet.
const PIECES_REQUEST: f64 = 5.0;
/// `NetStatus.SlowUpdate` `0xE0EFF0`.
const PING: f64 = 2.5;
/// `NetStatus.SlowerUpdate` `0xE13CC0`.
const PING_REPORT: f64 = 2.0;
/// `NetStatus.pingBuffer`: the reported ping is the average of this many.
const PING_SAMPLES: usize = 10;
/// The host comes first. The other members are contacted once it has answered, or after this
/// many seconds if it does not.
const HOST_FIRST: f64 = 10.0;
/// The log names so many kinds of useless packets.
const MOST_USELESS: usize = 20;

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
    /// The host has not let this player in for a long time, nor said why.
    NoAnswer,
    /// Steam no longer counts this player among the members. The original does not notice.
    LostLobby,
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
    /// [`Link::departures`] when this member was noticed.
    departures: u32,
    /// Movement has come straight from this member since the connection was opened.
    is_heard: bool,
}

pub struct Session {
    me: PlayerId,
    /// The lobby owner when this player came in. Later owners are not hosts.
    host: PlayerId,
    /// The host passes movement on, so nobody else needs to be contacted.
    relay: bool,
    stage: Stage,
    /// The world of the last round is still there while the screen gets dark.
    fading: bool,
    map: Option<(i32, i32)>,
    members: BTreeMap<PlayerId, Member>,
    /// Whom this player has sent away as the host, and how often they had left the lobby
    /// before. Steam cannot remove them, so they count as gone until they really leave.
    dismissed: BTreeMap<PlayerId, u32>,
    streamer_mode: bool,
    /// When to tell the host that this computer loads the map.
    loading_starts: Option<f64>,
    /// When the host opened the door, which the loading screen notices at its next request.
    admitted_at: Option<f64>,
    /// The host opened it for everybody while this computer was still loading.
    unasked: bool,
    /// Requests for the map, or to enter it, that the host has not answered.
    unanswered: u32,
    /// The host's last answer was that it still loads the map itself.
    host_loads: bool,
    /// What the host knows about this player's clothes, unless it wants to hear it again.
    outfit_told: Option<Vec<u8>>,
    /// This player has a body or watches.
    spawned: bool,
    /// The host has not said yet how many platforms there are.
    pieces_wanted: bool,
    entered_at: f64,
    now: f64,
    connection_check: Repeat,
    map_request: Repeat,
    enter_request: Repeat,
    spawn_request: Repeat,
    pieces_request: Repeat,
    ping: Repeat,
    ping_report: Repeat,
    /// Round trip times in milliseconds, newest first.
    pings: VecDeque<i32>,
    /// Numbers of the packets from the host that this program could do nothing with. The log
    /// names each only once.
    useless: BTreeSet<i32>,
}

impl Session {
    /// Starts in a lobby that this player has just entered.
    pub fn new(now: f64, link: &dyn Link, streamer_mode: bool) -> Self {
        Self {
            me: link.me(),
            host: link.owner(),
            relay: link.lobby_data(key::MOVEMENT_RELAY).is_some(),
            stage: Stage::WaitingForMap,
            fading: false,
            map: None,
            members: BTreeMap::new(),
            dismissed: BTreeMap::new(),
            streamer_mode,
            loading_starts: None,
            admitted_at: None,
            unasked: false,
            unanswered: 0,
            host_loads: false,
            outfit_told: None,
            spawned: false,
            pieces_wanted: false,
            entered_at: now,
            now,
            connection_check: Repeat::after(now, CONNECTION_CHECK),
            map_request: Repeat::after(now, MAP_REQUEST),
            enter_request: Repeat::at_once(ENTER_REQUEST),
            spawn_request: Repeat::at_once(SPAWN_REQUEST),
            pieces_request: Repeat::at_once(PIECES_REQUEST),
            ping: Repeat::after(now, PING),
            ping_report: Repeat::after(now, PING_REPORT),
            pings: VecDeque::new(),
            useless: BTreeSet::new(),
        }
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// Whether the world of a round goes on. It does so for another half second after the
    /// host has announced the next map, but then nothing that happens there counts.
    pub fn world_runs(&self) -> bool {
        self.stage == Stage::InRound || self.fading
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

    pub fn is_member(&self, player: PlayerId) -> bool {
        self.members.contains_key(&player)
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
                    match HostPacket::decode(&message.bytes) {
                        Ok(packet) => self.hear_host(packet, &mut events),
                        Err(error) => {
                            let number = Reader::open(&message.bytes).map_or(-1, |(id, _)| id);
                            let length = message.bytes.len();
                            self.wonder(number, &format!("{length} bytes, {error}"));
                        }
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

    /// The host has sent something that this program can do nothing with.
    fn wonder(&mut self, packet: i32, why: &str) {
        if self.useless.len() < MOST_USELESS && self.useless.insert(packet) {
            warn!("The host's packet {packet} is of no use: {why}");
        }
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
        self.pieces_request = Repeat::after(self.now, PIECES_REQUEST);
        let mode = self.map.and_then(|(_, mode)| net_mode(mode));
        self.pieces_wanted = mode.is_some_and(|mode| mode.kind == ModeKind::FallingPlatforms);
        if mode.is_some_and(|mode| !mode.kind.is_free_play()) {
            // `GameMode.Init` `0x105C880`; the lobby and practice have their own.
            self.send(link, &ClientPacket::RequestFreezeTime);
            self.send(link, &ClientPacket::GameModeLoaded);
        }
        self.request_spawn(link);
        // Whether the own voice has any volume. Nobody reads it.
        self.send(link, &ClientPacket::VoiceEnabled { enabled: true });
        true
    }

    /// The host, who is this player, has sent somebody away.
    pub fn dismiss(&mut self, link: &dyn Link, player: PlayerId) {
        self.dismissed.insert(player, link.departures(player));
    }

    /// Sends a packet to the host. Returns `false` for what must not be sent now or at all.
    pub fn send(&self, link: &mut dyn Link, packet: &ClientPacket) -> bool {
        let allowed = self.may_send(packet);
        if allowed {
            let message = packet.encode();
            link.send(self.host, CHANNEL_TO_HOST, packet.delivery(), &message);
        }
        allowed
    }

    fn may_send(&self, packet: &ClientPacket) -> bool {
        let in_round = self.stage == Stage::InRound;
        match *packet {
            // An unmodified game never uses these items or numbers, and an unmodified host
            // bans whoever does.
            ClientPacket::UseItem { item, .. } => item >= 0 && !FORBIDDEN_ITEMS.contains(&item),
            ClientPacket::DamagePlayer { target, item, .. } => {
                let by_world = target == self.me && item >= LOWEST_DAMAGE_SOURCE;
                in_round && (item >= 0 || by_world) && !FORBIDDEN_ITEMS.contains(&item)
            }
            ClientPacket::DamageCrab { item, .. } => item == SNOWBALL,
            // They say that Steam has given something to this player. This program never asks
            // Steam for things, so there is nothing to tell.
            ClientPacket::SerializedDrop { .. } | ClientPacket::ReceivedDrop { .. } => false,
            // Between two maps the host would judge these by the round that is over, and
            // whoever dies then only watches the next one.
            ClientPacket::RequestAllPlayers
            | ClientPacket::RequestToSpawn { .. }
            | ClientPacket::TryInteract { .. }
            | ClientPacket::PlayerDied { .. }
            | ClientPacket::RequestFreezeTime
            | ClientPacket::SpectatingWho { .. }
            | ClientPacket::GameModeLoaded => in_round,
            _ => true,
        }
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
        let in_lobby = link.members();
        if !in_lobby.contains(&self.me) {
            return self.leave(Leaving::LostLobby, events);
        }
        self.dismissed.retain(|player, departures| {
            in_lobby.contains(player) && link.departures(*player) == *departures
        });
        let is_wanted = |player: &PlayerId| !self.dismissed.contains_key(player);
        let present: Vec<PlayerId> = in_lobby.iter().copied().filter(is_wanted).collect();
        let mut gone: Vec<PlayerId> = Vec::new();
        for (&player, member) in &self.members {
            let returned = player != self.me && link.departures(player) != member.departures;
            if returned || !present.contains(&player) {
                gone.push(player);
            }
        }
        for player in &gone {
            self.members.remove(player);
            // Whoever is still there may just get a message: the first one of the host after
            // they came back, or the last one before they go.
            if !in_lobby.contains(player) {
                link.close(*player);
            }
            events.push(Event::MemberLeft(*player));
        }
        // The host can also leave before this player has seen anybody.
        if gone.contains(&self.host) || !present.contains(&self.host) {
            return self.leave(Leaving::HostLeft, events);
        }
        for player in present {
            self.members.entry(player).or_insert_with(|| {
                events.push(Event::MemberJoined(player));
                Member {
                    greeted: false,
                    departures: link.departures(player),
                    is_heard: false,
                }
            });
        }
    }

    fn leave(&mut self, why: Leaving, events: &mut Vec<Event>) {
        self.stage = Stage::Left;
        self.fading = false;
        events.push(Event::Left(why));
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
                info!(
                    "The connection to player {} is closed. Trying again.",
                    short(player)
                );
                link.close(player);
                member.is_heard = false;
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
        // sent in the same moment, so this waits for the host's first word. Steam may need
        // longer to sign them, then they are sent again.
        if self.map.is_some() {
            let outfit = link.own_outfit();
            if self.outfit_told.as_ref() != Some(&outfit) {
                let inventory = Blob(outfit.clone());
                self.outfit_told = Some(outfit);
                self.send(link, &ClientPacket::SerializedInventory { inventory });
            }
        }
        if self.loading_starts.is_some_and(|due| self.now >= due) {
            self.loading_starts = None;
            self.fading = false;
            self.send(link, &ClientPacket::StartedLoading);
        }
        match self.stage {
            Stage::WaitingForMap if self.map_request.is_due(self.now) => {
                let connection = link.connection(self.host);
                info!("The host has not named a map yet. Connection: {connection:?}.");
                if self.unanswered >= MOST_UNANSWERED {
                    self.leave(Leaving::NoAnswer, events);
                } else {
                    self.unanswered += 1;
                    self.send(link, &ClientPacket::RequestLoadMap);
                }
            }
            Stage::WaitingToEnter
                if self.loading_starts.is_none() && self.enter_request.is_due(self.now) =>
            {
                if self.may_enter() {
                    self.stage = Stage::Entering;
                    events.push(Event::EnterMap);
                } else if self.unanswered >= MOST_UNANSWERED {
                    self.leave(Leaving::NoAnswer, events);
                } else if !self.unasked {
                    self.unanswered += 1;
                    self.send(link, &ClientPacket::RequestEnterGame);
                }
            }
            Stage::InRound => {
                if !self.spawned && self.spawn_request.is_due(self.now) {
                    info!("The host has not placed this player in the map yet");
                    self.request_spawn(link);
                }
                // Never after the answer: another one would bring back what has fallen.
                if self.pieces_wanted && self.pieces_request.is_due(self.now) {
                    self.send(link, &ClientPacket::GameModeLoaded);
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
    /// So whoever last heard that the host still loads asks once more. Whoever has never
    /// asked must not begin now, because the host would take that as too late and make them
    /// watch: they wait until it has surely arrived.
    fn may_enter(&self) -> bool {
        let Some(at) = self.admitted_at else {
            return false;
        };
        let waited = self.now - at;
        if self.unasked {
            waited >= HOST_ARRIVAL
        } else {
            !self.host_loads || waited > ENTER_PATIENCE
        }
    }

    fn request_spawn(&self, link: &mut dyn Link) {
        let streamer_mode = self.streamer_mode;
        self.send(link, &ClientPacket::RequestToSpawn { streamer_mode });
        self.send(link, &ClientPacket::RequestAllPlayers);
    }

    fn hear_host(&mut self, packet: HostPacket, events: &mut Vec<Event>) {
        let number = packet.id();
        match packet {
            HostPacket::LoadMap { map, mode } => {
                // For numbers that do not exist the original stops here, too, and plays on.
                if net_map(map).is_none() || net_mode(mode).is_none() {
                    // It is an answer all the same. The next map may be one that exists.
                    self.unanswered = 0;
                    return self.wonder(number, &format!("no map {map} or no mode {mode}"));
                }
                // A host that is asked twice answers twice (`ClientHandle.LoadMap` `0xD3E920`).
                let on_the_way = matches!(self.stage, Stage::Loading | Stage::WaitingToEnter);
                if on_the_way && self.map == Some((map, mode)) {
                    return;
                }
                self.fading = self.stage == Stage::InRound;
                self.stage = Stage::Loading;
                self.map = Some((map, mode));
                self.forget_door();
                self.loading_starts = Some(self.now + FADE);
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
            HostPacket::EnterGame => {
                let loading = matches!(self.stage, Stage::Loading | Stage::WaitingToEnter);
                if !loading || self.loading_starts.is_some() {
                    return;
                }
                if self.admitted_at.is_none() {
                    self.admitted_at = Some(self.now);
                    self.unasked = self.stage == Stage::Loading;
                }
                if self.unanswered > 0 {
                    self.unanswered -= 1;
                    self.host_loads = false;
                }
            }
            HostPacket::LobbyClosed { reason } => {
                self.leave(Leaving::Told(reason.into()), events);
            }
            HostPacket::RequestCosmetics => self.outfit_told = None,
            HostPacket::LobbySettings { .. } | HostPacket::SerializedInventory { .. } => {
                events.push(Event::Host(packet));
            }
            // The win screen can follow on everything, also on the loading screen
            // (`ClientHandle.ShowWinner` `0xD40DD0`), and people talk there.
            HostPacket::ShowWinner { .. } => {
                self.stage = Stage::WinScreen;
                self.fading = false;
                self.loading_starts = None;
                self.forget_door();
                events.push(Event::Host(packet));
            }
            HostPacket::ChatMessage { .. } | HostPacket::SerializedDrop { .. }
                if self.stage == Stage::WinScreen =>
            {
                events.push(Event::Host(packet));
            }
            // The win screen shows it later, so it counts wherever this player is
            // (`WinScreenUiDropAlerts.dropQueue`).
            HostPacket::PlayerReceivedDrop { .. } => events.push(Event::Host(packet)),
            // Everything else needs the round's world, as in the original.
            _ if !self.world_runs() => {}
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
                self.spawned |= player == self.me && !self.fading;
                events.push(Event::Host(packet));
            }
            HostPacket::Pieces { .. } => {
                self.pieces_wanted = false;
                events.push(Event::Host(packet));
            }
            _ => events.push(Event::Host(packet)),
        }
    }

    /// Nobody has been let in yet.
    fn forget_door(&mut self) {
        self.admitted_at = None;
        self.unasked = false;
        self.unanswered = 0;
        self.host_loads = false;
    }

    /// Movement straight from another player. A host that passes movement on does so for the
    /// others; its own still comes straight from it.
    fn hear_player(&mut self, message: &Incoming) -> Option<Event> {
        let player = message.from;
        if (self.relay && player != self.host) || !self.world_runs() || player == self.me {
            return None;
        }
        let member = self.members.get_mut(&player)?;
        let event = match PeerPacket::decode(&message.bytes).ok()? {
            PeerPacket::HandShake => return None,
            PeerPacket::PlayerPosition { position } => Event::Moved { player, position },
            PeerPacket::PlayerRotation { yaw, pitch } => Event::Turned { player, yaw, pitch },
        };
        if !member.is_heard {
            member.is_heard = true;
            let me = short(self.me);
            info!(
                "Movement comes straight from player {} to {me}",
                short(player)
            );
        }
        Some(event)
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
