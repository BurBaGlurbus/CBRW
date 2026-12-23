//! Online play without Steam and without other people (`--demo-lobby`). The server list has
//! a lobby whose host and guests are part of this program, and the same guests come into
//! every lobby that the player opens. Everything above the lobby service is the real thing:
//! the host is a second game without a window, and all of them only exchange packets. With
//! `--demo-outfits` everybody has clothes of their own, and with `--demo-voices` the guests
//! talk and the player has a microphone that speaks by itself. The guests open crates now and
//! then, and some get something at the end of a game. For the [`monkey`](super::monkey) everybody
//! comes and goes as they like. The player owns what [`samples`] makes up.

use super::{inventory::samples, monkey};
use crate::map::scene::load_ground;
use avian3d::prelude::Gravity;
use bevy::{input::mouse::AccumulatedMouseMotion, prelude::*};
use fps_controller::{
    controller::{
        FpsCamera, FpsController, FpsControllerPlugin, FpsLook, FpsTuning, physics_plugins,
        player_bundle,
    },
    net::{
        client::{Client, News, OwnBody},
        convert::vector,
        host::HostSettings,
        lobby::{
            GAME_VERSION, HostKind, Lobbies, LobbyEvent, LobbyInfo, LobbyState, Search, Visibility,
            key,
        },
        loot::Loot,
        movement::OwnMovement,
        outfit::{Choice, Worn},
        packet::{
            CHANNEL_FROM_HOST, CHANNEL_TO_HOST, ClientPacket, Delivery, HostPacket, PlayerId,
        },
        round::{Effect, Round},
        tables::{MAPS, MODES, ModeKind, net_map},
        transport::{Connection, Incoming, Link, MemoryLink, MemoryLobby, PORTRAIT, signed},
        wire::Blob,
    },
    online::{
        Online, OnlineNews, OnlinePlugin,
        level::{BuiltLevel, OfMap},
        map::BODY_HALF_HEIGHT,
    },
    voice::{
        babble::babble,
        session::Talk,
        speech::{FRAME, Packer},
    },
};
use std::{
    array,
    f32::consts::TAU,
    sync::{
        Arc, LazyLock, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub const ME: PlayerId = 1;
const HOST: (PlayerId, &str) = (2, "Ferris");
/// One of the names has a letter that the original's fonts lack.
const GUESTS: [(PlayerId, &str); 4] = [(3, "Corro"), (4, "Jörg"), (5, "Pinchy"), (6, "Bubbles")];
/// Friends who could be invited. They never come.
const FRIENDS: [(PlayerId, &str); 3] = [
    (11, "Clawdia (example, not real)"),
    (12, "Sandy (example, not real)"),
    (13, "Shelly (example, not real)"),
];
/// The guest whom the player knows from Steam.
const ACQUAINTANCE: PlayerId = GUESTS[0].0;
/// Seconds between the arrivals of two guests.
const ARRIVALS: f64 = 1.5;
/// How restless players are, in seconds on average: until one of the guests leaves, until
/// somebody is ready, until the line between two players breaks and until it is mended, and
/// until the host does something else than to play.
const DEPARTURES: f64 = 40.0;
const DELIBERATION: f64 = 12.0;
const BREAKS: f64 = 60.0;
const REPAIR: f64 = 8.0;
const HOSTS_PATIENCE: f64 = 400.0;
/// Seconds until somebody puts on other clothes.
const VANITY: f64 = 20.0;
/// Seconds until the picture of a new guest is there, at most.
const PORTRAITS: f64 = 6.0;
/// One of so many unreliable messages gets lost on a slow line.
const LOSS: u32 = 20;
/// Seconds that a guest talks, and is silent at most.
const TALK: f64 = 2.5;
const SILENCE: f64 = 6.0;
/// Seconds between two pieces of speech.
const PIECE: f64 = 0.04;

/// The only lobby in the list that exists.
pub const LOBBY: u64 = 109_775_240_000_000_001;
/// A lobby of the player's own.
const OWN_LOBBY: u64 = 109_775_240_000_000_002;
const LOBBY_SIZE: usize = 15;
/// The largest lobby of the original has room for so many guests, besides player and host.
const LARGEST_CROWD: usize = 38;
/// The button in the dorm (`level2`).
pub const READY_BUTTON: i32 = 4;
/// Steps per second of the players without a window.
const RATE: f64 = 100.0;
/// The middle of a crouching body is so high above the ground.
const CROUCHING: f32 = 0.55 * BODY_HALF_HEIGHT;
/// The way of a guest has so many places.
const PLACES: usize = 40;

/// Hair, hats, faces, shoes, tops and backpacks: the first number that Steam knows them by, and
/// how many there are.
const WARDROBE: [(i32, i32); 6] = [(1, 12), (200, 25), (400, 21), (600, 13), (800, 2), (900, 4)];
/// The colours of Steam's items.
pub const COLORS: [&str; 12] = [
    "brown",
    "blond",
    "gray",
    "light blue",
    "creme",
    "blue",
    "green",
    "red",
    "orange",
    "pink",
    "black",
    "golden",
];

/// A crate, and what comes out of one instead of every so many remarks.
const CRATE: i32 = 1000;
const CRATES: u32 = 4;
/// Seconds after the end of a game in which Steam gives somebody something.
const GIFTS: f64 = 8.0;

const REMARKS: [&str; 6] = [
    "hello",
    "who has the snowballs",
    "nice hair",
    "press the button when you are ready",
    "gg",
    "one more round",
];

/// What the host of the demo says instead of its own words, once somebody has put something
/// in here.
static ORDERS: Mutex<Option<Vec<HostPacket>>> = Mutex::new(None);

/// Lets the host say this, and nothing of its own any more.
pub fn order(packets: impl IntoIterator<Item = HostPacket>) {
    let mut orders = ORDERS.lock().unwrap_or_else(PoisonError::into_inner);
    orders.get_or_insert_default().extend(packets);
}

fn take_orders() -> Option<Vec<HostPacket>> {
    let mut orders = ORDERS.lock().unwrap_or_else(PoisonError::into_inner);
    orders.as_mut().map(std::mem::take)
}

/// Steam is never asked for anything in these runs.
const OPTIONS: [&str; 4] = [
    "--demo-lobby",
    "--lobby-preview",
    "--menu-preview",
    samples::OPTION,
];

pub fn is_wanted() -> bool {
    let is_one = |arg| OPTIONS.iter().any(|option| arg == *option);
    monkey::is_wanted() || std::env::args_os().any(is_one)
}

/// Whether the guests talk.
pub fn has_voices() -> bool {
    monkey::is_wanted() || std::env::args_os().any(|arg| arg == "--demo-voices")
}

/// The number behind an option of the command line.
pub fn option(name: &str) -> Option<usize> {
    let mut args = std::env::args().skip_while(|arg| arg != name);
    args.nth(1)?.parse().ok()
}

/// How many guests there are.
fn crowd() -> usize {
    option("--demo-crowd").map_or(GUESTS.len(), |crowd| crowd.min(LARGEST_CROWD))
}

fn lobby_size() -> usize {
    LOBBY_SIZE.max(crowd() + 2)
}

/// Those who have no name have a number.
fn guest(number: usize) -> (PlayerId, String) {
    match GUESTS.get(number) {
        Some(&(id, name)) => (id, name.into()),
        None => (100 + number as PlayerId, format!("Guest {number}")),
    }
}

/// Seconds until something happens that can happen at any time.
pub fn some_time(average: f64) -> f64 {
    -average * (1.0 - fastrand::f64()).ln()
}

/// The same, but only among restless players.
fn rarely(average: f64) -> f64 {
    if monkey::is_wanted() {
        some_time(average)
    } else {
        f64::INFINITY
    }
}

/// Something out of a drawer of the [`WARDROBE`], and what makes this copy of it special.
fn draw(dice: &mut fastrand::Rng, (first, count): (i32, i32)) -> (i32, String) {
    let mut tags = format!("color:{}", COLORS[dice.usize(..COLORS.len())]);
    if dice.u32(..4) == 0 {
        tags += &format!(";shiny:{:.2}", dice.f32());
    }
    if dice.u32(..4) == 0 {
        tags += ";brand:crab";
    }
    (first + dice.i32(0..count), tags)
}

/// Something that nobody expects.
fn surprise() -> (i32, String) {
    let mut dice = fastrand::Rng::new();
    let drawer = dice.usize(..WARDROBE.len());
    draw(&mut dice, WARDROBE[drawer])
}

/// Gives somebody other clothes. Without the monkey they are the same in every run.
fn dress(lobby: &MemoryLobby, player: PlayerId) {
    let mut dice = if monkey::is_wanted() {
        fastrand::Rng::new()
    } else if std::env::args_os().any(|arg| arg == "--demo-outfits") {
        fastrand::Rng::with_seed(player)
    } else {
        return;
    };
    let mut items = Vec::new();
    for drawer in WARDROBE {
        // Nobody has something at every place.
        if dice.u32(..3) > 0 {
            items.push(draw(&mut dice, drawer));
        }
    }
    let items: Vec<_> = items.iter().map(|(item, tags)| (*item, &**tags)).collect();
    lobby.dress(player, &items);
}

/// When the picture of a guest is there. Some have none.
fn portrait_time(player: PlayerId, now: f64) -> f64 {
    if player % 5 == 4 {
        f64::INFINITY
    } else {
        now + PORTRAITS * fastrand::f64()
    }
}

/// A made-up picture: a face in front of a colour that nobody else has. One can see which way up
/// it is.
fn portrait_of(player: PlayerId) -> Vec<u8> {
    /// In shares of half its width, from the middle.
    const EYES: Vec2 = Vec2::new(0.32, -0.3);
    const EYE: f32 = 0.13;
    const HEAD: f32 = 0.8;
    const MOUTH: [f32; 2] = [0.42, 0.58];
    let hue = 360.0 * fastrand::Rng::with_seed(player).f32();
    let half = PORTRAIT as f32 / 2.0;
    let points = (0..PORTRAIT * PORTRAIT).flat_map(|point| {
        let place = [point % PORTRAIT, point / PORTRAIT];
        let place = Vec2::from(place.map(|at| (at as f32 + 0.5) / half - 1.0));
        let from_middle = place.length();
        let is_eye = Vec2::new(place.x.abs(), place.y).distance(EYES) < EYE;
        let is_mouth = (MOUTH[0]..MOUTH[1]).contains(&from_middle) && place.y > 0.2;
        let color = if is_eye || is_mouth {
            Color::hsv(hue, 0.6, 0.15)
        } else if from_middle < HEAD {
            Color::hsv(hue, 0.35, 1.0)
        } else {
            Color::hsv(hue, 0.8, 0.6)
        };
        color.to_srgba().to_u8_array()
    });
    points.collect()
}

/// The way to the others is as long as `--demo-ping` says, in milliseconds there and back.
fn open_lobby(places: usize) -> MemoryLobby {
    let lobby = MemoryLobby::new();
    lobby.limit_members(places);
    let ping = if monkey::is_wanted() {
        Some(fastrand::usize(10..250))
    } else {
        option("--demo-ping")
    };
    if let Some(ping) = ping {
        let way = ping as f64 / 2000.0;
        lobby.keep_apart(Some([0.8 * way, 1.2 * way]));
        lobby.drop_every(Some(LOSS));
    }
    for player in [ME, HOST.0] {
        dress(&lobby, player);
        lobby.paint(player, portrait_of(player));
    }
    lobby
}

/// Stops the thread of the other players when the lobby is left.
struct Crowd(Arc<AtomicBool>);

impl Crowd {
    fn start(run: impl FnOnce(&AtomicBool) + Send + 'static) -> Self {
        let is_over = Arc::<AtomicBool>::default();
        let end = is_over.clone();
        thread::spawn(move || run(&end));
        Self(is_over)
    }
}

impl Drop for Crowd {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The player is in one of the lobbies.
struct Visit {
    number: u64,
    link: MemoryLink,
    lobby: MemoryLobby,
    has_entered: bool,
    _crowd: Crowd,
}

impl Visit {
    /// What the list says about this lobby.
    fn info(&self) -> LobbyInfo {
        let players = self.link.members().len() as u32;
        let places = self.link.member_limit().unwrap_or_default() as u32;
        let setting = |key: &str| self.link.lobby_data(key);
        LobbyInfo::read(self.number, players, places, setting)
    }
}

/// The lobby service.
#[derive(Default)]
pub struct Demo {
    visit: Option<Visit>,
    /// Goes on without this player, who can come back in the middle of a round.
    left: Option<Visit>,
    events: Vec<LobbyEvent>,
    /// What this player has chosen to wear, if that has ever been anything.
    choice: Option<Choice>,
}

impl Demo {
    pub fn start() -> Self {
        Self::default()
    }

    /// Everybody in the lobby gets to know what this player has on.
    fn dress(&self) {
        if let (Some(visit), Some(Choice(ids))) = (&self.visit, self.choice) {
            let stacks = ids.into_iter().filter_map(samples::find);
            let worn: Vec<_> = stacks.map(|stack| (stack.item, stack.tags)).collect();
            let worn: Vec<_> = worn.iter().map(|(item, tags)| (*item, &**tags)).collect();
            info!("The others see {worn:?} on this player");
            visit.lobby.dress(ME, &worn);
        }
    }
}

/// What the server list shows. Only the first one can be joined.
fn listed_lobbies() -> Vec<LobbyInfo> {
    let lobby = |id: u64, name: &str, players: u32| LobbyInfo {
        id,
        name: name.into(),
        version: GAME_VERSION.into(),
        players,
        max_players: 40,
        state: LobbyState::Waiting,
        voice_chat: true,
        host: HostKind::Modified,
        reduced: false,
        maps: vec![true; MAPS.len()],
        modes: vec![true; MODES.len()],
    };
    let few_maps = (0..MAPS.len()).map(|map| map % 3 == 0).collect();
    let few_modes = MODES.iter().map(|mode| {
        mode.kind.is_free_play() || matches!(mode.kind, ModeKind::Tag | ModeKind::BombTag)
    });
    vec![
        LobbyInfo {
            max_players: lobby_size() as u32,
            ..lobby(LOBBY, "Demo lobby inside this program", 5)
        },
        LobbyInfo {
            state: LobbyState::Playing,
            reduced: true,
            maps: few_maps,
            modes: few_modes.collect(),
            ..lobby(2, "Tag only, round 7 (example, not real)", 31)
        },
        LobbyInfo {
            version: "1.361".into(),
            voice_chat: false,
            ..lobby(3, "Old version (example, not real)", 2)
        },
        LobbyInfo {
            host: HostKind::Unmodified,
            ..lobby(4, "Unmodified host (example, not real)", 12)
        },
    ]
}

impl Lobbies for Demo {
    fn poll(&mut self) -> Vec<LobbyEvent> {
        if let Some(visit) = &mut self.visit
            && !visit.has_entered
            // A host writes the settings of its lobby after it has entered.
            && (visit.number == OWN_LOBBY || visit.link.lobby_data(key::STATE).is_some())
        {
            visit.has_entered = true;
            self.events.push(LobbyEvent::Entered(visit.info()));
        }
        std::mem::take(&mut self.events)
    }

    fn search(&mut self, search: &Search) {
        let mut found = listed_lobbies();
        found.retain(|lobby| !search.not_started || lobby.state == LobbyState::Waiting);
        self.events.push(LobbyEvent::Found(Some(found)));
    }

    fn join(&mut self, lobby: u64) {
        self.leave();
        if lobby != LOBBY {
            let reason = "k_EChatRoomEnterResponseDoesntExist".into();
            return self.events.push(LobbyEvent::NotEntered(reason));
        }
        let has_host = |visit: &Visit| visit.link.owner() == HOST.0;
        if let Some(mut visit) = self.left.take().filter(has_host) {
            visit.link = visit.lobby.join(ME, "You");
            visit.has_entered = false;
            self.visit = Some(visit);
            return self.dress();
        }
        let lobby = open_lobby(lobby_size());
        let host = lobby.join(HOST.0, HOST.1);
        let link = lobby.join(ME, "You");
        let place = lobby.clone();
        self.visit = Some(Visit {
            number: LOBBY,
            link,
            lobby,
            has_entered: false,
            _crowd: Crowd::start(move |end| run_host(&place, host, end)),
        });
        self.dress();
    }

    fn create(&mut self, _: Visibility, max_players: u32, settings: Vec<(&'static str, String)>) {
        self.leave();
        let lobby = open_lobby(max_players as usize);
        let link = lobby.join(ME, "You");
        for (key, value) in settings {
            lobby.set_data(key, &value);
        }
        let place = lobby.clone();
        self.visit = Some(Visit {
            number: OWN_LOBBY,
            link,
            lobby,
            has_entered: false,
            _crowd: Crowd::start(move |end| {
                let mut guests = Guests::new(max_players as usize - 1);
                while !end.load(Ordering::Relaxed) {
                    guests.update(&place);
                    thread::sleep(Duration::from_secs_f64(1.0 / RATE));
                }
            }),
        });
        self.dress();
    }

    fn leave(&mut self) {
        if let Some(visit) = self.visit.take() {
            visit.lobby.leave(ME);
            if visit.number == LOBBY {
                self.left = Some(visit);
            }
        }
        self.events.clear();
    }

    fn lobby_id(&self) -> Option<u64> {
        self.visit.as_ref().map(|visit| visit.number)
    }

    fn friends(&self) -> Vec<(PlayerId, String)> {
        FRIENDS.map(|(id, name)| (id, name.into())).into()
    }

    fn knows(&self, player: PlayerId) -> bool {
        player == ACQUAINTANCE
    }

    fn invite(&mut self, _: PlayerId) -> bool {
        self.visit.is_some()
    }

    fn ask_belongings(&mut self) {
        self.events.push(LobbyEvent::Belongings(samples::answer()));
    }

    /// The clothes of `--demo-outfits` stay until this player has chosen some.
    fn wear(&mut self, choice: Choice) {
        let is_new = self.choice != Some(choice);
        if is_new && (self.choice.is_some() || !choice.is_empty()) {
            self.choice = Some(choice);
            self.dress();
        }
    }
}

impl Link for Demo {
    fn me(&self) -> PlayerId {
        ME
    }

    fn members(&self) -> Vec<PlayerId> {
        let visit = self.visit.as_ref();
        visit.map_or_else(|| vec![ME], |visit| visit.link.members())
    }

    fn departures(&self, player: PlayerId) -> u32 {
        let visit = self.visit.as_ref();
        visit.map_or(0, |visit| visit.link.departures(player))
    }

    fn owner(&self) -> PlayerId {
        self.visit.as_ref().map_or(ME, |visit| visit.link.owner())
    }

    fn name(&self, player: PlayerId) -> String {
        let visit = self.visit.as_ref();
        visit.map_or_else(|| "You".into(), |visit| visit.link.name(player))
    }

    fn portrait(&self, player: PlayerId) -> Option<Vec<u8>> {
        self.visit.as_ref()?.link.portrait(player)
    }

    fn lobby_data(&self, key: &str) -> Option<String> {
        self.visit.as_ref()?.link.lobby_data(key)
    }

    fn set_lobby_data(&mut self, key: &str, value: &str) {
        if let Some(visit) = &mut self.visit {
            visit.link.set_lobby_data(key, value);
        }
    }

    fn member_limit(&self) -> Option<usize> {
        self.visit.as_ref()?.link.member_limit()
    }

    fn send(&mut self, to: PlayerId, channel: u32, delivery: Delivery, message: &[u8]) {
        if let Some(visit) = &mut self.visit {
            visit.link.send(to, channel, delivery, message);
        }
    }

    fn receive(&mut self) -> Vec<Incoming> {
        let visit = self.visit.as_mut();
        visit.map(|visit| visit.link.receive()).unwrap_or_default()
    }

    fn connection(&self, player: PlayerId) -> Connection {
        let visit = self.visit.as_ref();
        visit.map_or(Connection::Closed, |visit| visit.link.connection(player))
    }

    fn accept(&mut self, _: PlayerId) {}

    fn close(&mut self, _: PlayerId) {}

    fn own_outfit(&self) -> Vec<u8> {
        let visit = self.visit.as_ref();
        visit
            .map(|visit| visit.link.own_outfit())
            .unwrap_or_default()
    }

    fn read_outfit(&mut self, owner: PlayerId, list: Vec<u8>) {
        if let Some(visit) = &mut self.visit {
            visit.link.read_outfit(owner, list);
        }
    }

    fn outfits(&mut self) -> Vec<(PlayerId, Option<Vec<Worn>>)> {
        let visit = self.visit.as_mut();
        visit.map(|visit| visit.link.outfits()).unwrap_or_default()
    }

    fn read_crate(&mut self, owner: PlayerId, list: Vec<u8>) {
        if let Some(visit) = &mut self.visit {
            visit.link.read_crate(owner, list);
        }
    }

    fn crates(&mut self) -> Vec<(PlayerId, Vec<Loot>)> {
        let visit = self.visit.as_mut();
        visit.map(|visit| visit.link.crates()).unwrap_or_default()
    }
}

/// Which maps and modes the demo's host draws from: all, or those of the command line.
fn host_settings() -> HostSettings {
    let mut settings = HostSettings {
        name: "Demo lobby inside this program".into(),
        ..default()
    };
    if let Some(only) = option("--demo-mode") {
        for (mode, on) in settings.modes.iter_mut().enumerate() {
            *on = mode == only || MODES[mode].kind.is_free_play();
        }
    }
    if let Some(only) = option("--demo-map") {
        for (map, on) in settings.maps.iter_mut().enumerate() {
            *on = map == only;
        }
    }
    settings
}

/// The other computer: a whole game without a window, whose player walks about by itself.
fn run_host(lobby: &MemoryLobby, link: MemoryLink, end: &AtomicBool) {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        AssetPlugin::default(),
        bevy::mesh::MeshPlugin,
        physics_plugins(),
        FpsControllerPlugin,
        OnlinePlugin,
    ))
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<ButtonInput<MouseButton>>()
    .init_resource::<AccumulatedMouseMotion>()
    .insert_resource(Gravity(Vec3::NEG_Y * 9.81))
    .insert_resource(Online::open(0.0, Box::new(link), &host_settings(), false))
    .add_systems(Update, (build_map, wander, get_ready))
    .add_systems(Last, |mut keys: ResMut<ButtonInput<KeyCode>>| keys.clear());
    app.finish();
    app.cleanup();
    let mut guests = Guests::new(lobby_size() - 2);
    let start = Instant::now();
    let mut patience = rarely(HOSTS_PATIENCE);
    while !end.load(Ordering::Relaxed) {
        if start.elapsed().as_secs_f64() > patience {
            patience = f64::INFINITY;
            match app.world_mut().resource_mut::<Online>().host() {
                Some(host) if fastrand::bool() => host.kick(ME),
                _ => lobby.leave(HOST.0),
            }
        }
        match take_orders() {
            None => app.update(),
            Some(orders) => app.world_mut().resource_mut::<Online>().act(|_, link| {
                for packet in orders {
                    let message = packet.encode();
                    link.send(ME, CHANNEL_FROM_HOST, Delivery::Reliable, &message);
                }
            }),
        }
        guests.update(lobby);
        thread::sleep(Duration::from_secs_f64(1.0 / RATE));
    }
}

/// Everything that belongs to one map.
type OfScene = Or<(With<FpsController>, With<FpsCamera>, With<OfMap>)>;

/// The ground of a map. The host and the guests come there together, so they share it.
fn level(map: i32) -> Option<Arc<BuiltLevel>> {
    static LATEST: Mutex<Option<(i32, Arc<BuiltLevel>)>> = Mutex::new(None);
    let mut latest = LATEST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((number, level)) = &*latest
        && *number == map
    {
        return Some(level.clone());
    }
    let level = Arc::new(load_ground(net_map(map)?.scene).ok()?);
    *latest = Some((map, level.clone()));
    Some(level)
}

/// Puts the ground of the map into the world of the host without a window.
fn build_map(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    mut online: ResMut<Online>,
    mut next: Local<Option<Arc<BuiltLevel>>>,
    old: Query<Entity, OfScene>,
) {
    for OnlineNews(item) in news.read() {
        match item {
            News::LoadMap { map, .. } => {
                *next = level(*map);
                online.map_loaded();
            }
            News::EnterMap => {
                for entity in &old {
                    commands.entity(entity).try_despawn();
                }
                online.scene_ended();
                if let Some(level) = next.take() {
                    Arc::unwrap_or_clone(level).spawn(&mut commands);
                }
                let player = player_bundle(FpsTuning::default(), Vec3::Y * 200.0);
                let player = commands.spawn(player).id();
                commands.spawn((Transform::default(), FpsCamera::new(player)));
                online.scene_built();
            }
            _ => {}
        }
    }
}

/// Holds other keys every few seconds.
fn wander(
    time: Res<Time>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut looks: Query<&mut FpsLook, With<FpsController>>,
    (mut until, mut turn): (Local<f32>, Local<f32>),
) {
    if time.elapsed_secs() >= *until {
        *until = time.elapsed_secs() + 0.8 + 2.0 * fastrand::f32();
        *turn = 160.0 * (fastrand::f32() - 0.5);
        keys.release_all();
        for (key, share) in [
            (KeyCode::KeyW, 0.7),
            (KeyCode::KeyA, 0.15),
            (KeyCode::ShiftLeft, 0.4),
            (KeyCode::Space, 0.2),
        ] {
            if fastrand::f32() < share {
                keys.press(key);
            }
        }
    }
    for mut look in &mut looks {
        look.yaw += *turn * time.delta_secs();
    }
}

/// The others wait until the player has pressed the button.
fn is_time_to_be_ready(client: &Client, me: PlayerId) -> bool {
    client.round().is_some_and(|round| {
        let is_ready = |id| round.player(id).is_some_and(|player| player.ready);
        let is_asked = is_ready(ME) || monkey::is_wanted();
        round.mode.kind == ModeKind::Waiting && is_asked && !is_ready(me)
    })
}

/// Seconds until the next look at the button.
fn deliberation(calm: f64) -> f64 {
    if monkey::is_wanted() {
        some_time(DELIBERATION)
    } else {
        calm
    }
}

fn get_ready(time: Res<Time>, mut online: ResMut<Online>, mut next: Local<f32>) {
    if time.elapsed_secs() >= *next && is_time_to_be_ready(online.client(), HOST.0) {
        *next = time.elapsed_secs() + deliberation(2.0) as f32;
        online.act(|client, link| client.interact(link, READY_BUTTON));
    }
}

/// Players without a world of their own. They look for the ground around the place where the
/// host puts them, and walk in a small circle there.
struct Guests {
    start: Instant,
    last: f64,
    room: usize,
    guests: Vec<Guest>,
    next_arrival: f64,
    next_departure: f64,
    next_break: f64,
    next_change: f64,
    /// Two players who cannot reach each other, and until when.
    broken: Option<([PlayerId; 2], f64)>,
}

/// The voice of a guest, who talks about the same things again and again.
struct Mouth {
    talk: Talk,
    /// Since when, or from when on.
    begins: f64,
    /// The next piece of the speech, and when it is due.
    piece: usize,
    next_piece: f64,
}

/// What guests say, in three voices.
static WORDS: LazyLock<[Vec<Vec<u8>>; 3]> = LazyLock::new(|| {
    [110.0, 150.0, 210.0].map(|pitch| {
        let mut packer = Packer::default();
        let speech = babble(TALK as f32 + 1.0, pitch);
        let (pieces, _) = speech.as_chunks::<FRAME>();
        let packed = pieces.iter().filter_map(|piece| packer.pack(piece));
        packed.collect()
    })
});

impl Mouth {
    fn new(link: &MemoryLink, now: f64) -> Self {
        Self {
            talk: Talk::new(link),
            begins: now + SILENCE * fastrand::f64(),
            piece: 0,
            next_piece: now,
        }
    }

    /// Speaks to everybody who is near `eyes`.
    fn update(
        &mut self,
        now: f64,
        link: &mut MemoryLink,
        incoming: &[Incoming],
        near: Option<(&Round, Vec3)>,
    ) {
        self.talk.update(now, link, incoming);
        if now > self.begins + TALK + 1.0 {
            self.begins = now + SILENCE * fastrand::f64();
        }
        let talks = (self.begins..self.begins + TALK).contains(&now);
        let near = near.filter(|_| talks);
        let listeners = near.map(|(round, eyes)| round.listeners(eyes));
        self.talk.address(now, &listeners.unwrap_or_default());
        if !self.talk.is_speaking() {
            (self.piece, self.next_piece) = (0, now + PIECE);
        } else if now >= self.next_piece {
            let words = &WORDS[link.me() as usize % WORDS.len()];
            self.talk.speak(link, &words[self.piece % words.len()]);
            self.piece += 1;
            self.next_piece += PIECE;
        }
    }
}

struct Guest {
    link: MemoryLink,
    client: Client,
    mouth: Option<Mouth>,
    body: Option<OwnMovement>,
    level: Option<Arc<BuiltLevel>>,
    /// The ground below the place where the host has put this player, in packet axes.
    middle: Vec3,
    /// The ground on the way around it, and how far this player has turned.
    path: [Vec3; PLACES],
    way: f32,
    crouching: bool,
    next_remark: f64,
    next_press: f64,
    next_swing: f64,
    portrait_at: f64,
    gift_at: f64,
    has_left: bool,
}

impl Guests {
    fn new(room: usize) -> Self {
        Self {
            start: Instant::now(),
            last: 0.0,
            room,
            guests: Vec::new(),
            next_arrival: ARRIVALS,
            next_departure: rarely(DEPARTURES),
            next_break: rarely(BREAKS),
            next_change: rarely(VANITY),
            broken: None,
        }
    }

    fn update(&mut self, lobby: &MemoryLobby) {
        let now = self.start.elapsed().as_secs_f64();
        let step = (now - self.last) as f32;
        self.last = now;
        let is_here = |id| self.guests.iter().any(|guest| guest.link.me() == id);
        let next = (0..crowd()).map(guest).find(|(id, _)| !is_here(*id));
        if let Some((id, name)) = next
            && self.guests.len() < self.room
            && now > self.next_arrival
        {
            dress(lobby, id);
            self.guests.push(Guest::new(lobby.join(id, &name), now));
            // The first ones of a crowd come as fast as all of the others.
            self.next_arrival = now + ARRIVALS * GUESTS.len() as f64 / crowd() as f64;
        }
        for guest in &mut self.guests {
            guest.update(now, step);
            if now >= guest.portrait_at {
                guest.portrait_at = f64::INFINITY;
                let player = guest.link.me();
                lobby.paint(player, portrait_of(player));
            }
        }
        if now > self.next_departure {
            self.next_departure = now + some_time(DEPARTURES);
            self.next_arrival = now + some_time(0.2 * DEPARTURES);
            if let Some(guest) = fastrand::choice(&mut self.guests) {
                guest.has_left = true;
            }
        }
        for guest in self.guests.extract_if(.., |guest| guest.has_left) {
            lobby.leave(guest.link.me());
            if !monkey::is_wanted() {
                // Somebody whom the player has thrown out does not come back.
                self.room = 0;
            }
        }
        self.break_lines(lobby, now);
        if now > self.next_change {
            self.next_change = now + some_time(VANITY);
            let guests = self.guests.iter().map(|guest| guest.link.me());
            let players: Vec<_> = [ME, HOST.0].into_iter().chain(guests).collect();
            dress(lobby, players[fastrand::usize(..players.len())]);
        }
    }

    fn break_lines(&mut self, lobby: &MemoryLobby, now: f64) {
        if let Some(([a, b], _)) = self.broken.take_if(|(_, until)| now > *until) {
            lobby.block(a, b, false);
        }
        if now > self.next_break && self.broken.is_none() {
            self.next_break = now + some_time(BREAKS);
            let guests = self.guests.iter().map(|guest| guest.link.me());
            let players = fastrand::choose_multiple([ME, HOST.0].into_iter().chain(guests), 2);
            if let [a, b] = players[..] {
                lobby.block(a, b, true);
                self.broken = Some(([a, b], now + some_time(REPAIR)));
            }
        }
    }
}

impl Guest {
    fn new(link: MemoryLink, now: f64) -> Self {
        Self {
            client: Client::new(now, &link, false),
            mouth: has_voices().then(|| Mouth::new(&link, now)),
            portrait_at: portrait_time(link.me(), now),
            link,
            body: None,
            level: None,
            middle: Vec3::ZERO,
            path: [Vec3::ZERO; PLACES],
            way: TAU * fastrand::f32(),
            crouching: false,
            next_remark: now + 6.0 + 20.0 * fastrand::f64(),
            next_press: now,
            next_swing: now + 3.0,
            gift_at: f64::INFINITY,
            has_left: false,
        }
    }

    fn update(&mut self, now: f64, step: f32) {
        // Whoever talks stands still, so that one can look at their mouth.
        let mouth = self.mouth.as_ref();
        let talks = mouth.is_some_and(|mouth| mouth.talk.is_speaking());
        if !self.client.round().is_some_and(Round::frozen) {
            // Down for two seconds out of ten, everybody at another time.
            self.crouching = !talks && (now + 2.0 * self.link.me() as f64) % 10.0 < 2.0;
            self.walk(if talks { 0.0 } else { step });
        }
        let incoming = self.link.receive();
        let own = self.body.map(|movement| OwnBody {
            movement,
            crouching: self.crouching,
        });
        let news = self.client.update(now, &mut self.link, &incoming, own);
        self.client.fixed_step(step);
        for item in news {
            self.follow(now, item);
        }
        if let Some(mouth) = &mut self.mouth {
            let eyes = self.body.map(|body| body.position);
            let near = self.client.round().zip(eyes);
            mouth.update(now, &mut self.link, &incoming, near);
        }
        self.think(now);
    }

    fn follow(&mut self, now: f64, news: News) {
        let me = self.link.me();
        match news {
            News::LoadMap { map, .. } => {
                self.body = None;
                self.level = level(map);
                self.client.scene_ended();
                self.client.map_loaded();
            }
            News::EnterMap => {
                self.client.scene_started(&mut self.link);
            }
            News::Round(Effect::Spawned { position }) => self.stand(position),
            News::Round(Effect::Respawned { player, position }) if player == me => {
                self.stand(position);
            }
            News::Round(Effect::Died { player, .. }) if player == me => self.body = None,
            News::Round(Effect::Winner { .. }) if fastrand::bool() => {
                self.gift_at = now + GIFTS * fastrand::f64();
            }
            News::Left(_) => self.has_left = true,
            _ => {}
        }
    }

    fn ground_below(&self, from: Vec3) -> Option<Vec3> {
        let level = self.level.as_ref()?;
        level.ground_below(vector(from)).map(vector)
    }

    /// The host has put this player somewhere above the ground.
    fn stand(&mut self, position: Vec3) {
        // The platforms of The Floor Is Lava are not part of the map. Hosts put players so
        // high above them (`LOW_HEIGHT` in `net::host::spawns`).
        const ABOVE_PLATFORM: f32 = 1.5;
        const HIGHEST: f32 = 4.0;
        const RADIUS: f32 = 1.6;
        /// They walk through anything higher and over anything deeper as if it were not there.
        const STEP: f32 = 1.2;
        let is_near = |ground: &Vec3| position.y - ground.y < HIGHEST;
        let ground = self.ground_below(position).filter(is_near);
        self.middle = ground.unwrap_or(position - ABOVE_PLATFORM * Vec3::Y);
        self.path = array::from_fn(|place| {
            let way = TAU * place as f32 / PLACES as f32;
            let place = self.middle + RADIUS * Vec3::new(way.cos(), 0.0, -way.sin());
            let ground = self.ground_below(place + 2.0 * STEP * Vec3::Y);
            let is_near = |ground: &Vec3| (ground.y - place.y).abs() < STEP;
            ground.filter(is_near).unwrap_or(place)
        });
        self.crouching = false;
        self.body = Some(OwnMovement {
            position: self.middle + BODY_HALF_HEIGHT * Vec3::Y,
            yaw: 0.0,
            pitch: 0.0,
            velocity: Vec3::ZERO,
        });
    }

    fn walk(&mut self, step: f32) {
        /// Turns per second, in radians.
        const SPEED: f32 = 1.9;
        if let Some(body) = &mut self.body {
            self.way = (self.way + SPEED * step) % TAU;
            let place = self.way / TAU * PLACES as f32;
            let [last, next] = [0, 1].map(|more| self.path[(place as usize + more) % PLACES]);
            let height = if self.crouching {
                CROUCHING
            } else {
                BODY_HALF_HEIGHT
            };
            body.position = last.lerp(next, place.fract()) + height * Vec3::Y;
            // Unity's yaw is zero towards +z and grows towards +x.
            body.yaw = (self.way.to_degrees() + 180.0).rem_euclid(360.0);
        }
    }

    fn think(&mut self, now: f64) {
        if now >= self.next_press && is_time_to_be_ready(&self.client, self.link.me()) {
            self.next_press = now + deliberation(1.5 + fastrand::f64());
            self.client.interact(&mut self.link, READY_BUTTON);
        }
        if now >= self.next_swing {
            self.next_swing = now + 1.0 + 3.0 * fastrand::f64();
            if self.client.ready_item().is_some() {
                let aim = self.middle + BODY_HALF_HEIGHT * Vec3::Y;
                self.client.use_item(&mut self.link, aim);
            } else {
                self.client.punch(&mut self.link, None, Vec3::Z);
            }
        }
        if now >= self.next_remark {
            self.next_remark = now + 15.0 + 40.0 * fastrand::f64();
            if fastrand::u32(..CRATES) == 0 {
                self.open_crate();
            } else {
                let remark = REMARKS[fastrand::usize(..REMARKS.len())];
                self.client.say(&mut self.link, remark);
            }
        }
        if now >= self.gift_at {
            self.gift_at = f64::INFINITY;
            self.get_gift();
        }
    }

    /// What the original tells the others after its player has opened a crate
    /// (`ClientSend.SendReceivedDrop` `0x1263B00`).
    fn open_crate(&mut self) {
        let (item, tags) = surprise();
        let list = signed(self.link.me(), &[(CRATE, ""), (item, &tags)]);
        self.tell(&ClientPacket::SerializedDrop { drop: Blob(list) });
    }

    /// What it tells them about everything else that Steam gives (`ClientSend.ReceivedDrop`
    /// `0x1262F90`).
    fn get_gift(&mut self) {
        let (item_definition, tags) = surprise();
        let pairs = tags.split(';').filter_map(|tag| tag.split_once(':'));
        let pairs = pairs.map(|(name, value)| (name.to_owned(), value.to_owned()));
        self.tell(&ClientPacket::ReceivedDrop {
            item_definition,
            attributes: pairs.collect(),
        });
    }

    /// This program itself never sends such packets, so its [`Client`] has no way to do so.
    fn tell(&mut self, packet: &ClientPacket) {
        let host = self.link.owner();
        let message = packet.encode();
        let delivery = packet.delivery();
        self.link.send(host, CHANNEL_TO_HOST, delivery, &message);
    }
}
