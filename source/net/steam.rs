//! The real network: a Steam lobby and `SteamNetworkingMessages`, used the way
//! `SteamManager` and `SteamPacketManager` use them.
//!
//! Steam calls back while [`Client::run_callbacks`] holds its locks, so the callbacks here
//! only put a [`Notice`] into a queue and [`Steam::poll`] acts on it afterwards.

mod crates;
mod items;

use super::lobby::{self, Lobbies, LobbyEvent, LobbyInfo, Search, Visibility, key};
use super::loot::Loot;
use super::outfit::{Choice, Worn};
use super::packet::{CHANNEL_FROM_HOST, CHANNEL_TO_HOST, Delivery, PlayerId, short};
use super::transport::{Connection, Incoming, Link};
use crate::voice::wire as voice;
use bevy::log::{info, warn};
use crates::Crates;
use items::Lists;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use steamworks::networking_messages::{NetworkingMessages, SessionRequest};
use steamworks::networking_types::{NetworkingConnectionState, NetworkingIdentity, SendFlags};
use steamworks::{
    Callback, CallbackHandle, ChatRoomEnterResponse, Client, ComparisonFilter, DistanceFilter,
    FriendFlags, GameLobbyJoinRequested, LobbyDataUpdate, LobbyEnter, LobbyId, LobbyKey,
    LobbyListFilter, LobbyType, NumberFilter, SteamAPIInitError, SteamId, StringFilter,
    StringFilterKind, sys,
};

/// `SendRateMin` and `SendRateMax` in bytes per second (`SteamManager.Start` `0x114F5F0`).
const SEND_RATE: i32 = 250_000;

/// Everything that players send to each other: the game's packets and the voice chat.
const CHANNELS: [u32; 4] = [
    CHANNEL_FROM_HOST,
    CHANNEL_TO_HOST,
    voice::TO_SERVER,
    voice::TO_CLIENTS,
];

/// Messages taken from Steam at once, as in `SteamPacketManager.CheckForPackets` `0x9B2FF0`.
const BATCH: usize = 70;
/// Most messages handled in one frame, so that a flood cannot freeze the game.
const MOST_PER_POLL: usize = 4096;

/// How long a stranger's request may wait for Steam to report that they joined the lobby.
const STRANGER_PATIENCE: Duration = Duration::from_secs(10);
/// How long entering a lobby may take before it counts as failed.
const ENTER_PATIENCE: Duration = Duration::from_secs(25);
/// Steam reports every change, so this only repairs a missed report.
const MEMBER_REFRESH: Duration = Duration::from_secs(5);
/// Without its servers Steam knows no members at all. The connections between the players go
/// on, so a short break must not end the game.
const SILENCE_PATIENCE: Duration = Duration::from_secs(30);

/// What Steam has called back with. The number tells which question an answer belongs to,
/// because the player can give up and ask anew before Steam has answered.
enum Notice {
    Found(u32, Option<Vec<LobbyId>>),
    Created(u32, Result<LobbyId, String>),
    JoinFailed(u32),
    Entered(LobbyEnter),
    LobbyChanged(u64),
    MembersChanged(MembersChanged),
    Invited(u64),
    SessionRequest(SessionRequest),
    SessionFailed(SessionFailed),
    /// Nobody has asked Steam yet what belongs to this player.
    NoBelongings,
}

/// `LobbyChatUpdate_t`. The crate's own type panics when Steam sets two reasons at once.
#[derive(Clone, Copy)]
struct MembersChanged {
    lobby: u64,
    player: PlayerId,
    has_left: bool,
}

unsafe impl Callback for MembersChanged {
    const ID: i32 = sys::LobbyChatUpdate_t_k_iCallback as i32;

    unsafe fn from_raw(raw: *mut c_void) -> Self {
        /// Left, disconnected, kicked and banned (`EChatMemberStateChange`).
        const GONE: u32 = 0x2 | 0x4 | 0x8 | 0x10;
        // SAFETY: Steam passes a `LobbyChatUpdate_t` for this callback number.
        let update = unsafe { raw.cast::<sys::LobbyChatUpdate_t>().read_unaligned() };
        Self {
            lobby: update.m_ulSteamIDLobby,
            player: update.m_ulSteamIDUserChanged,
            has_left: update.m_rgfChatMemberStateChange & GONE != 0,
        }
    }
}

/// `SteamNetworkingMessagesSessionFailed_t`: no connection to a player, or no longer. The
/// crate's own type panics at reasons that it does not know.
struct SessionFailed {
    player: PlayerId,
    /// `ESteamNetConnectionEnd`.
    reason: i32,
    explanation: String,
}

unsafe impl Callback for SessionFailed {
    const ID: i32 = sys::SteamNetworkingMessagesSessionFailed_t_k_iCallback as i32;

    unsafe fn from_raw(raw: *mut c_void) -> Self {
        let failed = raw.cast::<sys::SteamNetworkingMessagesSessionFailed_t>();
        // SAFETY: Steam passes this structure for this callback number, and only fields that
        // may hold any value are read here.
        unsafe {
            let explanation = (&raw const (*failed).m_info.m_szEndDebug).read_unaligned();
            let letters = explanation.iter().map(|&letter| letter as u8);
            let letters: Vec<u8> = letters.take_while(|&letter| letter != 0).collect();
            Self {
                player: sys::SteamAPI_SteamNetworkingIdentity_GetSteamID64(
                    &raw mut (*failed).m_info.m_identityRemote,
                ),
                reason: (&raw const (*failed).m_info.m_eEndReason).read_unaligned(),
                explanation: String::from_utf8_lossy(&letters).into_owned(),
            }
        }
    }
}

type Notices = Arc<Mutex<VecDeque<Notice>>>;

fn notify(notices: &Notices, notice: Notice) {
    let mut queue = notices.lock().unwrap_or_else(PoisonError::into_inner);
    queue.push_back(notice);
}

/// The lobby this player is in.
struct Joined {
    id: LobbyId,
    owner: PlayerId,
    members: Vec<PlayerId>,
    departures: HashMap<PlayerId, u32>,
    refresh_at: Instant,
    /// Since when Steam names no members.
    silent_since: Option<Instant>,
}

/// What a new lobby gets once Steam has created it.
struct Opening {
    settings: Vec<(&'static str, String)>,
}

/// The connection to the running Steam client.
pub struct Steam {
    /// These two go before the client, because they give Steam's answers back.
    lists: Lists,
    crates: Crates,
    client: Client,
    messages: NetworkingMessages,
    notices: Notices,
    /// Removes the callbacks when dropped.
    _callbacks: [CallbackHandle; 5],
    me: PlayerId,
    lobby: Option<Joined>,
    /// Counts what this player has tried: joining, creating or leaving a lobby.
    attempt: u32,
    /// Counts the searches.
    question: u32,
    opening: Option<Opening>,
    /// The lobby that is being entered and when to give up. The number of a new lobby comes
    /// with [`Notice::Created`].
    entering: Option<(Option<LobbyId>, Instant)>,
    /// Lobbies that were entered before that number was known.
    early: Vec<LobbyEnter>,
    to_self: VecDeque<Incoming>,
    strangers: Vec<(SessionRequest, Instant)>,
}

/// The crate leaves out what Steam itself says, which is all there is to know when the player
/// does not own the game.
fn reason(error: &SteamAPIInitError) -> String {
    use SteamAPIInitError::{FailedGeneric, NoSteamClient, VersionMismatch};
    let (FailedGeneric(words) | NoSteamClient(words) | VersionMismatch(words)) = error;
    format!("{error}. {words}")
}

impl Steam {
    /// Connects to the running Steam client as Crab Game, which the player must own.
    pub fn start() -> Result<Self, String> {
        if !library_present() {
            return Err("steam_api64.dll is missing next to the game".into());
        }
        let client = Client::init_app(lobby::APP_ID).map_err(|error| reason(&error))?;
        set_send_rate();
        // Steam needs a few seconds to find its relays. The original leaves that to the first
        // message to another player, here it happens while the player still looks for a lobby.
        client.networking_utils().init_relay_network_access();
        let messages = client.networking_messages();
        let notices = Notices::default();

        let queue = notices.clone();
        messages.session_request_callback(move |request| {
            notify(&queue, Notice::SessionRequest(request));
        });
        let queue = notices.clone();
        let entered = client.register_callback(move |entered: LobbyEnter| {
            notify(&queue, Notice::Entered(entered));
        });
        let queue = notices.clone();
        let members = client.register_callback(move |change: MembersChanged| {
            notify(&queue, Notice::MembersChanged(change));
        });
        let queue = notices.clone();
        let data = client.register_callback(move |update: LobbyDataUpdate| {
            notify(&queue, Notice::LobbyChanged(update.lobby.raw()));
        });
        let queue = notices.clone();
        let invited = client.register_callback(move |invite: GameLobbyJoinRequested| {
            notify(&queue, Notice::Invited(invite.lobby_steam_id.raw()));
        });
        let queue = notices.clone();
        let failed = client.register_callback(move |failed: SessionFailed| {
            notify(&queue, Notice::SessionFailed(failed));
        });
        info!("Steam knows this program as Crab Game from now on");

        let me = client.user().steam_id().raw();
        Ok(Self {
            lists: Lists::new(me),
            crates: Crates::default(),
            me,
            client,
            messages,
            notices,
            _callbacks: [entered, members, data, invited, failed],
            lobby: None,
            attempt: 0,
            question: 0,
            opening: None,
            entering: None,
            early: Vec::new(),
            to_self: VecDeque::new(),
            strangers: Vec::new(),
        })
    }

    /// How it stands with the relays that connect players who cannot reach each other.
    fn relays(&self) -> String {
        match self.client.networking_utils().relay_network_status() {
            Ok(status) => format!("{status:?}"),
            Err(error) => format!("{error:?}"),
        }
    }

    fn info(&self, id: LobbyId) -> LobbyInfo {
        let matchmaking = self.client.matchmaking();
        LobbyInfo::read(
            id.raw(),
            matchmaking.lobby_member_count(id) as u32,
            matchmaking.lobby_member_limit(id).unwrap_or(0) as u32,
            |key| matchmaking.lobby_data(id, key),
        )
    }

    /// Writes the settings of a lobby this player has just created.
    fn publish(&mut self, id: LobbyId) {
        let matchmaking = self.client.matchmaking();
        for (key, value) in self.opening.take().into_iter().flat_map(|new| new.settings) {
            matchmaking.set_lobby_data(id, key, &value);
        }
        matchmaking.set_lobby_joinable(id, true);
        if let Some((lobby, _)) = &mut self.entering {
            *lobby = Some(id);
        }
    }

    /// This player is in a lobby, perhaps in one that they no longer want.
    fn entered(&mut self, entered: LobbyEnter) -> Option<LobbyEvent> {
        match self.entering {
            Some((Some(id), _)) if id == entered.lobby => {}
            Some((None, _)) => {
                self.early.push(entered);
                return None;
            }
            _ => {
                if self.lobby_id() != Some(entered.lobby.raw()) {
                    self.client.matchmaking().leave_lobby(entered.lobby);
                }
                return None;
            }
        }
        self.entering = None;
        if entered.chat_room_enter_response != ChatRoomEnterResponse::Success {
            return Some(LobbyEvent::NotEntered(
                refusal_text(entered.chat_room_enter_response).into(),
            ));
        }
        self.lobby = Some(Joined {
            id: entered.lobby,
            owner: 0,
            members: Vec::new(),
            departures: HashMap::new(),
            refresh_at: Instant::now(),
            silent_since: None,
        });
        self.refresh_members();
        self.lists.start_again();
        self.crates = Crates::default();
        Some(LobbyEvent::Entered(self.info(entered.lobby)))
    }

    fn refresh_members(&mut self) {
        let Some(lobby) = &mut self.lobby else { return };
        let matchmaking = self.client.matchmaking();
        let now = Instant::now();
        lobby.refresh_at = now + MEMBER_REFRESH;
        let members = matchmaking.lobby_members(lobby.id);
        if members.is_empty() {
            let since = *lobby.silent_since.get_or_insert(now);
            if now.duration_since(since) < SILENCE_PATIENCE {
                return;
            }
        } else {
            lobby.silent_since = None;
        }
        lobby.members = members.into_iter().map(|member| member.raw()).collect();
        lobby.owner = matchmaking.lobby_owner(lobby.id).raw();
    }

    fn is_current(&self, lobby: u64) -> bool {
        self.lobby_id() == Some(lobby)
    }

    /// Accepts connections from lobby members. Anybody else is refused, but only after a
    /// while, because a request can arrive before the news that its sender has joined.
    fn answer_requests(&mut self) {
        for (request, since) in std::mem::take(&mut self.strangers) {
            let from = request.remote().steam_id().map(|id| id.raw());
            if let Some(member) = from.filter(|id| self.is_member(*id)) {
                info!("Player {} opens a connection", short(member));
                request.accept();
            } else if since.elapsed() < STRANGER_PATIENCE {
                self.strangers.push((request, since));
            } else {
                info!("Refused a connection from outside of the lobby");
            }
            // Dropping a request closes it.
        }
    }

    fn is_member(&self, player: PlayerId) -> bool {
        matches!(&self.lobby, Some(lobby) if lobby.members.contains(&player))
    }
}

impl Lobbies for Steam {
    fn poll(&mut self) -> Vec<LobbyEvent> {
        self.client.run_callbacks();
        let notices: Vec<Notice> = {
            let mut queue = self.notices.lock().unwrap_or_else(PoisonError::into_inner);
            queue.drain(..).collect()
        };
        let mut events = Vec::new();
        let mut join_failed = false;
        for notice in notices {
            match notice {
                Notice::Found(question, lobbies) if question == self.question => {
                    events.push(LobbyEvent::Found(
                        lobbies.map(|found| found.into_iter().map(|id| self.info(id)).collect()),
                    ));
                }
                Notice::Found(..) => {}
                Notice::Created(attempt, Ok(id)) if attempt == self.attempt => {
                    self.publish(id);
                    for entered in std::mem::take(&mut self.early) {
                        events.extend(self.entered(entered));
                    }
                }
                // The player gave up while Steam was creating it.
                Notice::Created(_, Ok(id)) => self.client.matchmaking().leave_lobby(id),
                Notice::Created(attempt, Err(reason)) => {
                    if attempt == self.attempt {
                        self.opening = None;
                        self.entering = None;
                        events.push(LobbyEvent::NotEntered(reason));
                    }
                }
                Notice::Entered(entered) => events.extend(self.entered(entered)),
                Notice::JoinFailed(attempt) => join_failed |= attempt == self.attempt,
                Notice::LobbyChanged(id) => {
                    if self.is_current(id) {
                        self.refresh_members();
                    }
                }
                Notice::MembersChanged(change) => {
                    if let Some(lobby) = &mut self.lobby
                        && lobby.id.raw() == change.lobby
                    {
                        if change.has_left {
                            *lobby.departures.entry(change.player).or_default() += 1;
                            // Whoever comes back needs a new connection. It must not be this
                            // one that is closed later, together with the first messages.
                            close_session(change.player);
                        }
                        self.refresh_members();
                    }
                }
                Notice::Invited(lobby) => events.push(LobbyEvent::Invited { lobby }),
                Notice::NoBelongings => events.push(LobbyEvent::Belongings(None)),
                Notice::SessionRequest(request) => {
                    self.strangers.push((request, Instant::now()));
                }
                // The session notices it by itself and tries again.
                Notice::SessionFailed(failed) => warn!(
                    "No connection to player {}: {} (reason {}). Steam's relays: {}",
                    short(failed.player),
                    failed.explanation,
                    failed.reason,
                    self.relays(),
                ),
            }
        }
        // `Entered` carries the reason, so the bare failure counts only without it.
        let timed_out = matches!(self.entering, Some((_, until)) if Instant::now() > until);
        if self.entering.is_some() && (join_failed || timed_out) {
            self.entering = None;
            events.push(LobbyEvent::NotEntered("Steam did not answer".into()));
        }
        if matches!(&self.lobby, Some(l) if Instant::now() > l.refresh_at) {
            self.refresh_members();
        }
        self.answer_requests();
        self.lists.update();
        self.crates.update();
        events
    }

    fn search(&mut self, search: &Search) {
        let matchmaking = self.client.matchmaking();
        let strings = search
            .required_settings()
            .into_iter()
            .map(|(key, value)| StringFilter(LobbyKey::new(key), value, StringFilterKind::Equal))
            .collect();
        let numbers = search.busy.then(|| {
            vec![NumberFilter(
                LobbyKey::new(key::PLAYERS),
                lobby::BUSY_PLAYERS as i32 - 1,
                ComparisonFilter::GreaterThan,
            )]
        });
        matchmaking.set_lobby_list_filter(LobbyListFilter {
            string: Some(strings),
            number: numbers,
            open_slots: Some(lobby::FREE_PLACES),
            distance: (!search.nearby).then_some(DistanceFilter::Worldwide),
            ..Default::default()
        });
        self.question = self.question.wrapping_add(1);
        let question = self.question;
        let queue = self.notices.clone();
        matchmaking.request_lobby_list(move |found| {
            notify(&queue, Notice::Found(question, found.ok()));
        });
    }

    fn join(&mut self, lobby: u64) {
        self.leave();
        let id = LobbyId::from_raw(lobby);
        self.entering = Some((Some(id), Instant::now() + ENTER_PATIENCE));
        let attempt = self.attempt;
        let queue = self.notices.clone();
        self.client.matchmaking().join_lobby(id, move |result| {
            if result.is_err() {
                notify(&queue, Notice::JoinFailed(attempt));
            }
        });
    }

    fn create(
        &mut self,
        visibility: Visibility,
        max_players: u32,
        settings: Vec<(&'static str, String)>,
    ) {
        self.leave();
        self.opening = Some(Opening { settings });
        self.entering = Some((None, Instant::now() + ENTER_PATIENCE));
        let attempt = self.attempt;
        let queue = self.notices.clone();
        let kind = match visibility {
            Visibility::Public => LobbyType::Public,
            Visibility::Friends => LobbyType::FriendsOnly,
            Visibility::Private => LobbyType::Private,
        };
        let places = max_players.clamp(2, lobby::MAX_PLAYERS);
        self.client
            .matchmaking()
            .create_lobby(kind, places, move |result| {
                let result = result.map_err(|error| error.to_string());
                notify(&queue, Notice::Created(attempt, result));
            });
    }

    /// `SteamManager.LeaveLobby` `0x114E900`.
    fn leave(&mut self) {
        let left = self.lobby.take();
        self.attempt = self.attempt.wrapping_add(1);
        self.entering = None;
        self.opening = None;
        for entered in std::mem::take(&mut self.early) {
            self.client.matchmaking().leave_lobby(entered.lobby);
        }
        self.strangers.clear();
        self.to_self.clear();
        let Some(left) = left else { return };
        for player in left.members {
            if player != self.me {
                close_session(player);
            }
        }
        self.client.matchmaking().leave_lobby(left.id);
        // Late messages of the old lobby must not reach the next one.
        for channel in CHANNELS {
            while !self
                .messages
                .receive_messages_on_channel(channel, BATCH)
                .is_empty()
            {}
        }
    }

    fn lobby_id(&self) -> Option<u64> {
        self.lobby.as_ref().map(|lobby| lobby.id.raw())
    }

    fn friends(&self) -> Vec<(PlayerId, String)> {
        let mut friends: Vec<(PlayerId, String)> = self
            .client
            .friends()
            .get_friends(FriendFlags::IMMEDIATE)
            .into_iter()
            .filter(|friend| friend.state() != steamworks::FriendState::Offline)
            .map(|friend| (friend.id().raw(), friend.name()))
            .collect();
        friends.sort_by_key(|(_, name)| name.to_lowercase());
        friends
    }

    fn knows(&self, player: PlayerId) -> bool {
        let friends = self.client.friends();
        let player = friends.get_friend(SteamId::from_raw(player));
        player.has_friend(FriendFlags::ALL)
    }

    /// Sends Steam's invite.
    fn invite(&mut self, friend: PlayerId) -> bool {
        let Some(lobby) = &self.lobby else {
            return false;
        };
        // SAFETY: Steam is initialised as long as `self.client` exists.
        unsafe {
            sys::SteamAPI_ISteamMatchmaking_InviteUserToLobby(
                sys::SteamAPI_SteamMatchmaking_v009(),
                lobby.id.raw(),
                friend,
            )
        }
    }

    fn ask_belongings(&mut self) {
        notify(&self.notices, Notice::NoBelongings);
    }

    fn wear(&mut self, choice: Choice) {
        self.lists.wear(choice);
    }
}

impl Link for Steam {
    fn me(&self) -> PlayerId {
        self.me
    }

    fn members(&self) -> Vec<PlayerId> {
        self.lobby
            .as_ref()
            .map(|lobby| lobby.members.clone())
            .unwrap_or_default()
    }

    fn departures(&self, player: PlayerId) -> u32 {
        let lobby = self.lobby.as_ref();
        let departures = lobby.and_then(|lobby| lobby.departures.get(&player));
        departures.copied().unwrap_or(0)
    }

    fn owner(&self) -> PlayerId {
        self.lobby.as_ref().map_or(0, |lobby| lobby.owner)
    }

    fn name(&self, player: PlayerId) -> String {
        let friends = self.client.friends();
        if player == self.me {
            return friends.name();
        }
        let name = friends.get_friend(SteamId::from_raw(player)).name();
        if name == "[unknown]" {
            String::new()
        } else {
            name
        }
    }

    /// Like the original this asks for the smallest of the three pictures that Steam has
    /// (`PlayerManager` `0xEE22C0`), which is shown even smaller. Steam gets it by itself for
    /// everybody in a lobby, together with the name.
    fn portrait(&self, player: PlayerId) -> Option<Vec<u8>> {
        let friends = self.client.friends();
        friends.get_friend(SteamId::from_raw(player)).small_avatar()
    }

    fn lobby_data(&self, key: &str) -> Option<String> {
        let lobby = self.lobby.as_ref()?;
        let value = self.client.matchmaking().lobby_data(lobby.id, key)?;
        (!value.is_empty()).then_some(value)
    }

    fn set_lobby_data(&mut self, key: &str, value: &str) {
        if let Some(lobby) = &self.lobby {
            self.client
                .matchmaking()
                .set_lobby_data(lobby.id, key, value);
        }
    }

    fn member_limit(&self) -> Option<usize> {
        let lobby = self.lobby.as_ref()?;
        self.client.matchmaking().lobby_member_limit(lobby.id)
    }

    fn send(&mut self, to: PlayerId, channel: u32, delivery: Delivery, message: &[u8]) {
        if to == self.me {
            self.to_self.push_back(Incoming {
                from: self.me,
                channel,
                bytes: message.to_vec(),
            });
            return;
        }
        if !self.is_member(to) {
            return;
        }
        let flags = match delivery {
            Delivery::Reliable => SendFlags::RELIABLE,
            Delivery::Unreliable => SendFlags::UNRELIABLE,
        };
        let identity = NetworkingIdentity::new_steam_id(SteamId::from_raw(to));
        // A broken connection shows up in `connection`, which the session checks.
        let _ = self
            .messages
            .send_message_to_user(identity, flags, message, channel);
    }

    fn receive(&mut self) -> Vec<Incoming> {
        let mut received: Vec<Incoming> = self.to_self.drain(..).collect();
        for channel in CHANNELS {
            let limit = received.len() + MOST_PER_POLL / 2;
            while received.len() < limit {
                let batch = self.messages.receive_messages_on_channel(channel, BATCH);
                let count = batch.len();
                received.extend(batch.iter().filter_map(|message| {
                    Some(Incoming {
                        from: message.identity_peer().steam_id()?.raw(),
                        channel,
                        bytes: message.data().to_vec(),
                    })
                }));
                if count < BATCH {
                    break;
                }
            }
        }
        received
    }

    fn connection(&self, player: PlayerId) -> Connection {
        let identity = NetworkingIdentity::new_steam_id(SteamId::from_raw(player));
        match self.messages.get_session_connection_info(&identity).0 {
            NetworkingConnectionState::Connected => Connection::Open,
            NetworkingConnectionState::Connecting | NetworkingConnectionState::FindingRoute => {
                Connection::Opening
            }
            _ => Connection::Closed,
        }
    }

    fn accept(&mut self, player: PlayerId) {
        // Requests of members are accepted when they arrive; this covers one that Steam
        // still holds. Sending a message accepts as well.
        let identity = raw_identity(player);
        // SAFETY: Steam is initialised and the identity lives through the call.
        unsafe {
            sys::SteamAPI_ISteamNetworkingMessages_AcceptSessionWithUser(
                sys::SteamAPI_SteamNetworkingMessages_SteamAPI_v002(),
                &identity,
            );
        }
    }

    fn close(&mut self, player: PlayerId) {
        close_session(player);
    }

    fn own_outfit(&self) -> Vec<u8> {
        self.lists.own.clone()
    }

    fn read_outfit(&mut self, owner: PlayerId, list: Vec<u8>) {
        self.lists.ask(owner, list);
    }

    fn outfits(&mut self) -> Vec<(PlayerId, Option<Vec<Worn>>)> {
        std::mem::take(&mut self.lists.read)
    }

    fn read_crate(&mut self, owner: PlayerId, list: Vec<u8>) {
        self.crates.ask(owner, list);
    }

    fn crates(&mut self) -> Vec<(PlayerId, Vec<Loot>)> {
        std::mem::take(&mut self.crates.read)
    }
}

impl Drop for Steam {
    fn drop(&mut self) {
        self.leave();
    }
}

/// The game starts without Steam's library (see `build.rs`), so it must be looked for before
/// the first call into it: a missing library would end the program.
fn library_present() -> bool {
    if cfg!(not(windows)) {
        return true;
    }
    let beside_program = std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.join("steam_api64.dll")));
    beside_program.is_some_and(|library| library.exists())
}

fn set_send_rate() {
    // SAFETY: called right after Steam was initialised.
    unsafe {
        let utils = sys::SteamAPI_SteamNetworkingUtils_SteamAPI_v004();
        for setting in [
            sys::ESteamNetworkingConfigValue::k_ESteamNetworkingConfig_SendRateMin,
            sys::ESteamNetworkingConfigValue::k_ESteamNetworkingConfig_SendRateMax,
        ] {
            sys::SteamAPI_ISteamNetworkingUtils_SetGlobalConfigValueInt32(
                utils, setting, SEND_RATE,
            );
        }
    }
}

fn raw_identity(player: PlayerId) -> sys::SteamNetworkingIdentity {
    // SAFETY: the structure is plain data and `Clear` gives it a valid empty value.
    unsafe {
        let mut identity: sys::SteamNetworkingIdentity = std::mem::zeroed();
        sys::SteamAPI_SteamNetworkingIdentity_Clear(&mut identity);
        sys::SteamAPI_SteamNetworkingIdentity_SetSteamID64(&mut identity, player);
        identity
    }
}

fn close_session(player: PlayerId) {
    let identity = raw_identity(player);
    // SAFETY: Steam is initialised and the identity lives through the call.
    unsafe {
        sys::SteamAPI_ISteamNetworkingMessages_CloseSessionWithUser(
            sys::SteamAPI_SteamNetworkingMessages_SteamAPI_v002(),
            &identity,
        );
    }
}

fn refusal_text(response: ChatRoomEnterResponse) -> &'static str {
    match response {
        ChatRoomEnterResponse::Success => "",
        ChatRoomEnterResponse::DoesntExist => "This lobby no longer exists",
        ChatRoomEnterResponse::NotAllowed => "This lobby is private",
        ChatRoomEnterResponse::Full => "This lobby is full",
        ChatRoomEnterResponse::Banned => "You are banned from this lobby",
        ChatRoomEnterResponse::Limited => "Limited Steam accounts cannot join",
        ChatRoomEnterResponse::ClanDisabled => "This Steam group is locked",
        ChatRoomEnterResponse::CommunityBan => "Your Steam account has a community ban",
        ChatRoomEnterResponse::MemberBlockedYou => "A player in this lobby has blocked you",
        ChatRoomEnterResponse::YouBlockedMember => "You have blocked a player in this lobby",
        ChatRoomEnterResponse::RatelimitExceeded => "Too many attempts, wait a moment",
        ChatRoomEnterResponse::Error => "Steam could not enter the lobby",
    }
}
