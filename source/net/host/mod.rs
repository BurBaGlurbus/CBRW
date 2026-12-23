//! The lobby owner's part: lets players in, gives them a place in the world, runs one round
//! after the other and judges them (`LobbyManager`, `GameServer`, `GameLoop`,
//! `ServerHandle`).
//!
//! The owner also plays. That player is an ordinary [`Client`](super::client::Client) on the
//! same [`Link`], and its packets arrive here like everybody else's.
//!
//! The host keeps its own copy of the [`Round`] and applies every packet to it before anybody
//! gets it. The original does the same, because it handles its own packets at once: whatever
//! a packet causes reaches the others before that packet.

mod choice;
mod items;
mod members;
mod modes;
mod rounds;
mod spawns;
mod world;

pub use members::BanList;
pub use world::{MapObject, SpawnArea, World};

use super::clock::Repeat;
use super::lobby::{GAME_VERSION, host_settings, key};
use super::movement::OwnMovement;
use super::packet::{
    CHANNEL_FROM_HOST, CHANNEL_TO_HOST, ClientPacket, Delivery, HostPacket, InboundToHost,
    LeaveReason, ModeState, PeerPacket, PlayerId,
};
use super::round::{LobbyRules, Round};
use super::tables::{DORM, MAPS, MODES, ModeKind, PRACTICE, WAITING_ROOM, net_mode};
use super::transport::{Incoming, Link};
use bevy::math::Vec3;
use choice::Choice;
use fastrand::Rng;
use items::Objects;
use members::Members;
use modes::Rules;
use std::collections::BTreeSet;

/// `LobbyManager.LobbyLoop` `0xD11A90`.
const LOBBY_LOOP: f64 = 7.0;
/// `GameLoop.CheckGameOver` `0xE15680`.
const OVER_CHECK: f64 = 2.0;
/// `GameMode.UpdateTimer` `0x105CF40`, `ServerClock.SyncClock` `0x10308C0` and
/// `NetStatus.SendPings` `0xE10980`.
const RESEND: f64 = 5.0;
/// `KillPlayerOutOfBounds` `0x17FF620`, and every mode with a goal.
const HEIGHT_CHECK: f64 = 0.5;
const GOAL_CHECK: f64 = 0.5;
/// `BoulderController` `0x17382E0`.
const BOULDERS: f64 = 1.0;
/// `Client..ctor` `0xD38580`: the host ignores what comes sooner.
const CHAT_PERIOD: f64 = 0.5;
/// The original takes everything from everybody, and members have used that to stop the
/// host's game. No unmodified game comes near these limits: it sends a few packets in a
/// second, and only its signed cosmetics have more than a hundred bytes.
const LARGEST_MESSAGE: usize = 16 * 1024;
/// Seconds between two answers that tell somebody about a body that is already there, or
/// about everybody's. The original asks every five seconds, until the first answer.
const SHOW_PERIOD: f64 = 1.0;
/// So many complaints are kept until somebody takes them.
const MOST_COMPLAINTS: usize = 100;
/// Physics steps in which the other players' bodies glide, and the most of them in a frame.
const STEP: f32 = 0.02;
const MOST_STEPS: usize = 10;

/// What a player chooses when opening a lobby.
#[derive(Debug, Clone, PartialEq)]
pub struct HostSettings {
    /// Shown in the server browser; an empty one becomes "<player>s Crab Game".
    pub name: String,
    pub proximity_chat: bool,
    pub max_players: u32,
    /// Which maps and modes may be drawn, by their numbers in `net::tables`.
    pub maps: [bool; MAPS.len()],
    pub modes: [bool; MODES.len()],
}

impl Default for HostSettings {
    /// `GameSettings..ctor` `0x1595F60`.
    fn default() -> Self {
        Self {
            name: String::new(),
            proximity_chat: true,
            max_players: 15,
            maps: [true; MAPS.len()],
            modes: [true; MODES.len()],
        }
    }
}

/// A packet that an original host would not simply have accepted: it stops working through
/// its inbox, ignores the packet or bans the player. An unmodified game never causes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Complaint {
    pub from: PlayerId,
    pub packet: &'static str,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// This computer loads the next map.
    Loading,
    InRound,
    /// The winner is shown until this time.
    WinScreen(f64),
}

/// A packet on its way out.
struct Outgoing {
    to: PlayerId,
    delivery: Delivery,
    message: Vec<u8>,
}

/// Loops that begin with every map.
struct RoundLoops {
    timer: Repeat,
    clock: Repeat,
    pings: Repeat,
    heights: Repeat,
    goal: Repeat,
    boulders: Repeat,
}

impl RoundLoops {
    fn new(now: f64) -> Self {
        Self {
            timer: Repeat::after(now, RESEND),
            clock: Repeat::after(now, RESEND),
            pings: Repeat::after(now, RESEND),
            heights: Repeat::after(now, HEIGHT_CHECK),
            goal: Repeat::after(now, GOAL_CHECK),
            boulders: Repeat::after(now, BOULDERS),
        }
    }
}

pub struct Host {
    me: PlayerId,
    lobby_rules: LobbyRules,
    random: Rng,
    now: f64,
    /// Steam's list of the lobby at the last look, and how often each of them had left
    /// before. Whoever leaves and comes back between two looks is somebody new.
    present: Vec<(PlayerId, u32)>,
    members: Members,
    banned: BanList,
    outbox: Vec<Outgoing>,
    /// What players have asked for whose game shows the map before this host's own does.
    early: Vec<(PlayerId, ClientPacket)>,
    /// Whom this host has sent away since somebody last asked.
    dismissed: Vec<PlayerId>,
    /// Lobby settings that have changed.
    changed_data: Vec<(&'static str, String)>,
    complaints: Vec<Complaint>,

    choice: Choice,
    map: i32,
    mode: i32,
    stage: Stage,
    /// When everybody gets in, ready or not.
    load_limit: Option<f64>,
    /// That time has come.
    load_time_over: bool,
    /// The lobby plays one round after the other.
    started: bool,
    /// Players who were alive when the last map ended.
    starters: usize,
    prize: u64,
    winner: PlayerId,

    /// This host's copy of the round, while its own game shows one.
    round: Option<Round>,
    /// Time that the bodies have not glided yet.
    unstepped: f32,
    objects: Objects,
    rules: Rules,
    loops: RoundLoops,
    lobby_loop: Repeat,
    over_check: Repeat,
}

impl Host {
    /// Opens a lobby that this player has just created (`LobbyManager.StartLobby`
    /// `0xD123D0`).
    pub fn new(now: f64, link: &dyn Link, settings: &HostSettings) -> Self {
        let mut host = Self::with_choice(now, link, settings);
        let name = match settings.name.trim() {
            "" => format!("{}s Crab Game", link.name(host.me)),
            name => name.to_owned(),
        };
        host.changed_data = host_settings(
            &name,
            settings.proximity_chat,
            &settings.maps,
            &settings.modes,
        );
        host.register(host.me);
        host
    }

    /// Opens a lobby for practice on one map (`StartPracticeLobby` `0xD125B0`). It has no
    /// rounds, and only friends and people with its number can find it.
    pub fn practice(now: f64, link: &dyn Link, map: i32) -> Self {
        let mut host = Self::with_choice(now, link, &HostSettings::default());
        (host.map, host.mode) = (map, PRACTICE);
        host.changed_data = vec![(key::VERSION, GAME_VERSION.to_owned())];
        host.register(host.me);
        host
    }

    fn with_choice(now: f64, link: &dyn Link, settings: &HostSettings) -> Self {
        Self {
            me: link.me(),
            lobby_rules: LobbyRules {
                proximity_chat: settings.proximity_chat,
                max_players: settings.max_players as usize,
            },
            random: Rng::new(),
            now,
            present: vec![(link.me(), 0)],
            members: Members::default(),
            banned: BanList::default(),
            outbox: Vec::new(),
            early: Vec::new(),
            changed_data: Vec::new(),
            dismissed: Vec::new(),
            complaints: Vec::new(),
            choice: Choice::new(settings.maps, &settings.modes),
            map: DORM,
            mode: WAITING_ROOM,
            stage: Stage::Loading,
            load_limit: None,
            load_time_over: false,
            started: false,
            starters: 0,
            prize: 0,
            winner: 0,
            round: None,
            unstepped: 0.0,
            objects: Objects::default(),
            rules: Rules::default(),
            loops: RoundLoops::new(now),
            lobby_loop: Repeat::after(now, LOBBY_LOOP),
            over_check: Repeat::after(now, OVER_CHECK),
        }
    }

    /// Nobody on this list gets in, and whoever is banned joins it.
    pub fn with_bans(mut self, banned: BanList) -> Self {
        self.banned = banned;
        self
    }

    /// Makes every draw repeatable, for tests.
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.random = Rng::with_seed(seed);
        self
    }

    /// Runs once in every frame, before the client of the host's own player, with everything
    /// that `link` has received. `own` is where that player is, while it is in the world.
    pub fn update(
        &mut self,
        now: f64,
        link: &mut dyn Link,
        incoming: &[Incoming],
        own: Option<OwnMovement>,
        world: &mut dyn World,
    ) {
        let seconds = (now - self.now) as f32;
        self.now = now;
        if let (Some(round), Some(own)) = (&mut self.round, own) {
            round.place_own_body(own);
        }
        self.follow_members(link);
        if self.round.is_some() {
            for (from, packet) in std::mem::take(&mut self.early) {
                self.hear(from, packet, world);
            }
        }
        for message in incoming {
            if message.channel != CHANNEL_TO_HOST {
                continue;
            }
            let (from, size) = (message.from, message.bytes.len());
            if size > LARGEST_MESSAGE {
                self.complain(from, "?", "is too large");
                continue;
            }
            match InboundToHost::decode(&message.bytes) {
                Ok(InboundToHost::Peer(packet)) => self.follow_movement(from, packet),
                Ok(InboundToHost::Client(packet)) if self.is_flooded_by(from, size) => {
                    self.complain(from, packet.name(), "comes too often");
                }
                Ok(InboundToHost::Client(ClientPacket::ChatMessage { text })) => {
                    self.pass_on_chat(from, link.name(from), text);
                }
                Ok(InboundToHost::Client(packet)) => self.hear(from, packet, world),
                Err(_) => self.complain(from, "?", "cannot be read"),
            }
        }
        self.run(seconds, link.members().len(), world);
        for (key, value) in self.changed_data.drain(..) {
            link.set_lobby_data(key, &value);
        }
        for packet in self.outbox.drain(..) {
            link.send(
                packet.to,
                CHANNEL_FROM_HOST,
                packet.delivery,
                &packet.message,
            );
        }
    }

    /// Everybody the host knows: number, Steam id and round trip in milliseconds.
    pub fn players(&self) -> impl Iterator<Item = (i32, PlayerId, i32)> + '_ {
        self.members.all().filter_map(|member| {
            let number = self.members.number(member.id)?;
            Some((number, member.id, member.ping))
        })
    }

    /// Takes the packets that an original host would have stumbled over, the last
    /// [`MOST_COMPLAINTS`] of them.
    pub fn take_complaints(&mut self) -> Vec<Complaint> {
        std::mem::take(&mut self.complaints)
    }

    /// Takes the players whom this host has sent away. The client of its own player has to
    /// forget them ([`Client::dismiss`](super::client::Client::dismiss)), because they stay
    /// in Steam's lobby as long as they like.
    pub fn take_dismissed(&mut self) -> Vec<PlayerId> {
        std::mem::take(&mut self.dismissed)
    }

    /// Whether somebody belongs to the lobby and loads or shows the current map.
    pub fn has_begun_to_load(&self, player: PlayerId) -> bool {
        self.members
            .get(player)
            .is_some_and(|member| member.loading)
    }

    /// Whether the lobby plays rounds, so that newcomers can only watch.
    pub fn playing(&self) -> bool {
        self.started
    }

    /// Removes a player. Steam has no way to do that: their game leaves when it is told to,
    /// and until then the host does not listen to it (`LobbyManager.KickPlayer` `0xD11960`).
    pub fn kick(&mut self, player: PlayerId) {
        self.remove(player, LeaveReason::Kicked);
    }

    /// Removes a player who cannot come back into any lobby with the same [`BanList`]
    /// (`BanPlayer` `0xD11320`).
    pub fn ban(&mut self, player: PlayerId) {
        if player != self.me {
            self.banned.add(player);
            self.remove(player, LeaveReason::Banned);
        }
    }

    /// Changes the map of a practice lobby (`GameUiPausePracticeMapSelection.SelectMap`
    /// `0x14C5020`).
    pub fn change_map(&mut self, map: i32) {
        if self.kind() == ModeKind::Practice {
            self.load(map, PRACTICE);
        }
    }

    fn remove(&mut self, player: PlayerId, reason: LeaveReason) {
        if player == self.me || self.members.get(player).is_none() {
            return;
        }
        self.unregister(player);
        self.dismissed.push(player);
        let reason = reason.into();
        self.send(player, &HostPacket::LobbyClosed { reason });
    }

    /// Notices who came and who left (`SteamManager.PlayerJoinOrLeave` `0x1156F20`).
    fn follow_members(&mut self, link: &dyn Link) {
        let departures = |player| match player {
            // This host is here without a break.
            me if me == self.me => 0,
            other => link.departures(other),
        };
        let members = link.members().into_iter();
        let present: Vec<(PlayerId, u32)> =
            members.map(|player| (player, departures(player))).collect();
        let before = std::mem::replace(&mut self.present, present.clone());
        for (player, _) in before.iter().filter(|visit| !present.contains(visit)) {
            self.unregister(*player);
        }
        for &(player, _) in present.iter().filter(|visit| !before.contains(visit)) {
            if self.banned.contains(player) {
                // They could still speak to everybody.
                self.dismissed.push(player);
            } else {
                self.register(player);
            }
        }
    }

    /// `LobbyManager.AddPlayerToLobby` `0xD10C00`.
    fn register(&mut self, player: PlayerId) {
        if self.members.add(player).is_none() {
            let reason = LeaveReason::Kicked.into();
            return self.send(player, &HostPacket::LobbyClosed { reason });
        }
        self.name_map(player);
    }

    /// Also the answer to somebody for whom the first messages got lost. An original host does
    /// not repeat the settings then (`0xBEB1E0`).
    fn name_map(&mut self, player: PlayerId) {
        let (map, mode) = (self.map, self.mode);
        self.send(player, &HostPacket::LoadMap { map, mode });
        self.send(
            player,
            &HostPacket::LobbySettings {
                proximity_chat: self.lobby_rules.proximity_chat.into(),
                max_players: i32::try_from(self.lobby_rules.max_players).unwrap_or(i32::MAX),
            },
        );
    }

    /// `SteamManager.OtherLobbyMemberLeft` `0x114F210`.
    fn unregister(&mut self, player: PlayerId) {
        if !self.members.remove(player) {
            return;
        }
        self.early.retain(|(from, _)| *from != player);
        if let Some(round) = &mut self.round {
            let had_body = round.player(player).is_some();
            round.left(player);
            if had_body {
                self.player_gone();
                self.check_game_over();
            }
        }
    }

    fn follow_movement(&mut self, from: PlayerId, packet: PeerPacket) {
        let Some(round) = &mut self.round else {
            return;
        };
        match packet {
            PeerPacket::HandShake => {}
            PeerPacket::PlayerPosition { position } => round.moved(from, position),
            PeerPacket::PlayerRotation { yaw, pitch } => round.turned(from, yaw, pitch),
        }
    }

    fn is_flooded_by(&mut self, player: PlayerId, message_size: usize) -> bool {
        let now = self.now;
        let member = self.members.get_mut(player);
        member.is_some_and(|member| !member.budget.pay(now, message_size))
    }

    /// `ServerHandle.SendChatMessage` `0xBECDF0`. The sender gets nothing back.
    fn pass_on_chat(&mut self, from: PlayerId, name: String, text: String) {
        let now = self.now;
        let Some(member) = self.members.get_mut(from) else {
            return self.complain(from, "ChatMessage", "is not registered");
        };
        if now < member.may_chat_at {
            return self.complain(from, "ChatMessage", "comes too soon");
        }
        member.may_chat_at = now + CHAT_PERIOD;
        let sender = from;
        self.tell_others(from, &HostPacket::ChatMessage { sender, name, text });
    }

    fn hear(&mut self, from: PlayerId, packet: ClientPacket, world: &mut dyn World) {
        let name = packet.name();
        if self.members.get(from).is_none() {
            return self.complain(from, name, "is not registered");
        }
        // The other packets of a round that ended while they were on their way.
        if self.round.is_none() && needs_round(&packet) {
            match self.stage {
                Stage::InRound => self.complain(from, name, "needs a round"),
                Stage::Loading => self.keep_for_the_round(from, packet),
                Stage::WinScreen(_) => {}
            }
            return;
        }
        match packet {
            // Handled in `update`, which knows the names.
            ClientPacket::ChatMessage { .. } => {}
            ClientPacket::Ping { stamp } => self.send(from, &HostPacket::Ping { stamp }),
            ClientPacket::ClientPing { milliseconds } => {
                if let Some(member) = self.members.get_mut(from) {
                    member.ping = milliseconds;
                }
            }
            ClientPacket::RequestLoadMap => self.name_map(from),
            ClientPacket::StartedLoading => {
                if let Some(member) = self.members.get_mut(from) {
                    member.loading = true;
                }
            }
            ClientPacket::RequestEnterGame => self.asked_to_enter(from),
            ClientPacket::RequestAllPlayers => self.show_all_players(from),
            ClientPacket::RequestToSpawn { streamer_mode } => {
                self.shows_the_map(from);
                self.asked_to_spawn(from, streamer_mode, world);
            }
            ClientPacket::RequestFreezeTime => {
                self.shows_the_map(from);
                let timer = self.timer_packet();
                self.send(from, &timer);
            }
            ClientPacket::GameModeLoaded => {
                self.shows_the_map(from);
                self.mode_loaded_by(from);
            }
            ClientPacket::SpectatingWho { target } => self.pass_on_spectating(from, target),
            ClientPacket::PlayerAnimation { animation, active } => {
                let player = from;
                self.tell_others(
                    from,
                    &HostPacket::PlayerAnimation {
                        player,
                        animation,
                        active,
                    },
                );
            }
            ClientPacket::ActiveItem { item } => {
                let player = from;
                self.tell_others(from, &HostPacket::PlayerActiveItem { player, item });
            }
            ClientPacket::PlayerReload { seconds } => {
                let player = from;
                self.tell_others(from, &HostPacket::PlayerReload { player, seconds });
            }
            // The original notes it, and never looks at it.
            ClientPacket::VoiceEnabled { .. } => {}
            ClientPacket::SerializedInventory { inventory } => {
                if let Some(member) = self.members.get_mut(from) {
                    member.cosmetics = Some(inventory.clone());
                }
                let player = from;
                self.tell_others(from, &HostPacket::SerializedInventory { player, inventory });
            }
            ClientPacket::SerializedDrop { drop } => {
                let player = from;
                self.tell_all(&HostPacket::SerializedDrop { player, drop });
            }
            ClientPacket::ReceivedDrop {
                item_definition,
                attributes,
            } => {
                let names: BTreeSet<&str> = attributes.iter().map(|(key, _)| &**key).collect();
                if names.len() < attributes.len() {
                    return self.complain(from, name, "names something twice");
                }
                self.tell_all(&HostPacket::PlayerReceivedDrop {
                    player: from,
                    item_definition,
                    attributes,
                });
            }
            ClientPacket::PlayerDied { killer, direction } => {
                if self.can_interact(from, name) {
                    self.kill(from, killer, direction);
                }
            }
            ClientPacket::PunchPlayer { target, direction } => self.punch(from, target, direction),
            ClientPacket::TryInteract { object } => self.interact(from, object),
            ClientPacket::TryDropItem { item, object, ammo } => {
                self.asked_to_drop(from, item, object, ammo);
            }
            ClientPacket::UseItem { item, direction } => self.use_item(from, item, direction),
            ClientPacket::DamagePlayer {
                target,
                damage,
                direction,
                item,
                object,
            } => self.damage(from, target, damage, direction, item, object),
            ClientPacket::DamageCrab { item, object } => self.damage_crab(from, item, object),
            ClientPacket::PressButton { button } => self.press_button(from, button),
        }
    }

    /// After the time limit everybody gets in at once, and this host's own game may be the
    /// last. An original player asks for the time and the pieces of a map only once, so
    /// these questions wait until there is an answer.
    fn keep_for_the_round(&mut self, from: PlayerId, packet: ClientPacket) {
        let waits = matches!(
            packet,
            ClientPacket::RequestAllPlayers
                | ClientPacket::RequestToSpawn { .. }
                | ClientPacket::RequestFreezeTime
                | ClientPacket::GameModeLoaded
        );
        // Otherwise it still belongs to the round before.
        let has_this_map = self.has_begun_to_load(from);
        let mut kept = self.early.iter();
        let is_new = !kept.any(|(who, old)| *who == from && old.id() == packet.id());
        if waits && has_this_map && is_new {
            self.early.push((from, packet));
        }
    }

    /// A player's game has built the world of the round. Whoever got in through the time
    /// limit has never said that the map is loaded.
    fn shows_the_map(&mut self, player: PlayerId) {
        if let Some(member) = self.members.get_mut(player) {
            (member.in_scene, member.loaded) = (true, true);
        }
    }

    /// `GameLoop.CanClientInteract` `0xE15610`: the player has a body, dead or alive.
    fn can_interact(&mut self, player: PlayerId, packet: &'static str) -> bool {
        let known = self
            .round
            .as_ref()
            .is_some_and(|round| round.player(player).is_some());
        if !known {
            self.complain(player, packet, "comes from somebody without a body");
        }
        known
    }

    /// `ServerHandle.SpectatingWho` `0xBED050`: the living hear a spectator next to the
    /// player they watch.
    fn pass_on_spectating(&mut self, spectator: PlayerId, target: PlayerId) {
        let packet = HostPacket::SpectatingWho { spectator, target };
        self.follow(&packet);
        for player in self.living() {
            self.send(player, &packet);
        }
    }

    fn run(&mut self, seconds: f32, present: usize, world: &mut dyn World) {
        if self.lobby_loop.is_due(self.now) {
            self.changed_data.push((key::PLAYERS, present.to_string()));
            let bare: Vec<PlayerId> = self
                .members
                .all()
                .filter(|member| member.cosmetics.is_none())
                .map(|member| member.id)
                .collect();
            for player in bare {
                self.send(player, &HostPacket::RequestCosmetics);
            }
        }
        match self.stage {
            Stage::Loading => self.open_after_limit(),
            Stage::WinScreen(until) if self.now >= until => self.back_to_lobby(),
            Stage::WinScreen(_) => {}
            Stage::InRound => self.run_round(seconds, world),
        }
    }

    fn run_round(&mut self, seconds: f32, world: &mut dyn World) {
        self.glide(seconds);
        if let Some(round) = &mut self.round {
            round.update(seconds);
            if round.time_is_up() {
                self.phase_over();
            }
        }
        self.objects.remove_old(self.now);
        if self.over_check.is_due(self.now) {
            self.check_game_over();
        }
        if self.stage != Stage::InRound {
            return;
        }
        self.run_mode(world);
        if self.stage != Stage::InRound {
            return;
        }
        if self.loops.heights.is_due(self.now) {
            self.kill_fallen(world);
        }
        if self.loops.timer.is_due(self.now) && !self.kind().is_free_play() {
            let timer = self.timer_packet();
            self.send_all(&timer);
        }
        if self.loops.clock.is_due(self.now) {
            self.sync_clocks();
        }
        if self.loops.pings.is_due(self.now) {
            self.send_pings();
        }
    }

    /// Lets the others' bodies follow what they have sent, as in every other game.
    fn glide(&mut self, seconds: f32) {
        let Some(round) = &mut self.round else {
            return;
        };
        self.unstepped = (self.unstepped + seconds).min(STEP * MOST_STEPS as f32);
        while self.unstepped >= STEP {
            self.unstepped -= STEP;
            round.fixed_step(STEP);
        }
    }

    fn kill_fallen(&mut self, world: &dyn World) {
        let Some(height) = world.kill_height() else {
            return;
        };
        for player in self.living() {
            if self.position(player).is_some_and(|at| at.y < height) {
                self.eliminate(player, Vec3::NEG_Y);
            }
        }
    }

    /// Everybody's clock should show the same, so the host sends an earlier time to players
    /// whose answers take longer (`ServerClock.SyncClock` `0x10308C0`).
    fn sync_clocks(&mut self) {
        let Some(clock) = self.round.as_ref().map(Round::clock) else {
            return;
        };
        let others: Vec<(PlayerId, i32)> = self
            .members
            .all()
            .filter(|member| member.id != self.me)
            .map(|member| (member.id, member.ping))
            .collect();
        for (player, ping) in others {
            let seconds = clock - 2.0 * ping as f32 / 1000.0;
            self.send(player, &HostPacket::SyncClock { seconds });
        }
    }

    fn send_pings(&mut self) {
        let Some(round) = &self.round else {
            return;
        };
        let living = round.players().filter(|(_, player)| player.alive);
        let pings = living
            .filter_map(|(id, _)| Some((id, self.members.get(id)?.ping)))
            .collect();
        self.tell_all(&HostPacket::PlayerPings { pings });
    }

    fn timer_packet(&self) -> HostPacket {
        let (seconds, state) = self.round.as_ref().map_or((0.0, 0), |round| {
            let left = round.seconds_left().unwrap_or(0.0);
            (left, round.phase().into())
        });
        HostPacket::GameModeTimer { seconds, state }
    }

    fn kind(&self) -> ModeKind {
        net_mode(self.mode).map_or(ModeKind::Waiting, |mode| mode.kind)
    }

    /// The phase of the round. Without a round nothing is played.
    fn phase(&self) -> ModeState {
        self.round.as_ref().map_or(ModeState::Freeze, Round::phase)
    }

    /// Living players in the order in which they appeared.
    fn living(&self) -> Vec<PlayerId> {
        let Some(round) = &self.round else {
            return Vec::new();
        };
        round
            .players()
            .filter(|(_, player)| player.alive)
            .map(|(id, _)| id)
            .collect()
    }

    /// How many players have a body, dead or alive.
    fn bodies(&self) -> usize {
        self.round
            .as_ref()
            .map_or(0, |round| round.players().count())
    }

    fn position(&self, player: PlayerId) -> Option<Vec3> {
        let round = self.round.as_ref()?;
        Some(round.player(player)?.body.position)
    }

    fn complain(&mut self, from: PlayerId, packet: &'static str, reason: &'static str) {
        if self.complaints.len() == MOST_COMPLAINTS {
            self.complaints.remove(0);
        }
        self.complaints.push(Complaint {
            from,
            packet,
            reason,
        });
    }

    /// Applies a packet to this host's copy of the round. What this computer's own player
    /// does about it is up to its client.
    fn follow(&mut self, packet: &HostPacket) {
        if let Some(round) = &mut self.round {
            round.hear(packet.clone());
        }
    }

    /// Whether a player is in the safe zone, on the hill or behind the finish line.
    fn is_safe(&self, player: PlayerId) -> bool {
        let round = self.round.as_ref();
        round.is_some_and(|round| round.safe().contains(&player))
    }

    /// Sends without applying the packet here.
    fn send(&mut self, to: PlayerId, packet: &HostPacket) {
        let ready = self.members.get(to).is_none_or(|member| member.in_scene);
        if !ready && breaks_loading_games(packet) {
            return;
        }
        self.outbox.push(Outgoing {
            to,
            delivery: packet.delivery(),
            message: packet.encode(),
        });
    }

    fn send_all(&mut self, packet: &HostPacket) {
        self.send_others(0, packet);
    }

    fn send_others(&mut self, except: PlayerId, packet: &HostPacket) {
        let message = packet.encode();
        let harmless = !breaks_loading_games(packet);
        let ready = |member: &&members::Member| harmless || member.in_scene;
        for member in self.members.all().filter(ready) {
            if member.id == except {
                continue;
            }
            self.outbox.push(Outgoing {
                to: member.id,
                delivery: packet.delivery(),
                message: message.clone(),
            });
        }
    }

    /// Applies a packet here, then sends it to everybody.
    fn tell_all(&mut self, packet: &HostPacket) {
        self.follow(packet);
        self.send_all(packet);
    }

    /// The same without the player who caused it.
    fn tell_others(&mut self, except: PlayerId, packet: &HostPacket) {
        self.follow(packet);
        self.send_others(except, packet);
    }
}

/// Packets that an original client can only handle in the world of a round. While it loads
/// they stop it from working through its inbox, so whatever arrived together with them is
/// lost. The original host sends them anyway; this one leaves them out.
fn breaks_loading_games(packet: &HostPacket) -> bool {
    matches!(packet.id(), 19 | 20 | 35 | 44 | 47 | 49..=53 | 55 | 58..=72)
}

/// Packets that the original answers with the round's world.
fn needs_round(packet: &ClientPacket) -> bool {
    !matches!(
        packet,
        ClientPacket::ChatMessage { .. }
            | ClientPacket::Ping { .. }
            | ClientPacket::ClientPing { .. }
            | ClientPacket::RequestLoadMap
            | ClientPacket::StartedLoading
            | ClientPacket::RequestEnterGame
            | ClientPacket::VoiceEnabled { .. }
            | ClientPacket::SerializedInventory { .. }
            | ClientPacket::SerializedDrop { .. }
            | ClientPacket::ReceivedDrop { .. }
    )
}
