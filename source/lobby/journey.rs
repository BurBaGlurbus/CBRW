//! The way from the main menu into a lobby, from map to map, and back again. Windows ask for
//! it with [`Travel`]; the lobby itself says which map comes next.

use super::{
    art::Art,
    hud::roster::Roster,
    notice::{Ask, Notices, Prompt},
    service::{Service, ServiceNews, Shared},
};
use crate::{
    AppMode,
    map::{
        explorer::{ActiveMap, PreparedMap},
        import::ensure_map_imported,
        scene::{self, LoadedMap},
    },
    ui::fade::{FadeState, TransitionTarget},
};
use bevy::prelude::*;
use fps_controller::{
    controller::FpsSettings,
    net::{
        client::News,
        host::{BanList, HostSettings},
        lobby::{GAME_VERSION, LobbyEvent, LobbyInfo, MAX_PLAYERS, Refusal, Visibility},
        packet::{LeaveReason, LoadingState, short},
        round::Effect,
        session::Leaving,
        tables::{DORM, net_map, net_mode},
        transport::MemoryLobby,
    },
    online::{
        Online, OnlineNews,
        level::{BuiltLevel, OfMap},
    },
    settings::GameSettings,
};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::{self, JoinHandle},
};

/// The player's number in a lobby that only exists inside this program.
const ALONE: u64 = 1;

/// Where the player wants to go.
#[derive(Message, Debug, Clone)]
pub enum Travel {
    /// Into somebody's lobby. `agreed` means that the player has been told that the host runs
    /// the unmodified game, and wants to join all the same.
    Join { lobby: u64, agreed: bool },
    Host {
        visibility: Visibility,
        settings: Box<HostSettings>,
    },
    /// Into a lobby of one's own that shows one map, by its network number.
    Practice { map: i32 },
    /// Out of the lobby and back to the main menu.
    Leave,
}

/// What follows once the player is in the lobby.
enum Intent {
    Join { agreed: bool },
    Host(Box<HostSettings>),
    Practice { map: i32 },
}

#[derive(Resource, Default)]
pub struct Journey {
    /// The service has been asked for a lobby and has not answered yet.
    intent: Option<Intent>,
    /// The question is so new that the answers of this frame belong to an older one.
    has_just_asked: bool,
    /// The player waits for a lobby or for the first word of its host.
    is_joining: bool,
    /// The lobby has been left, and one has been entered. See [`change_lobby`].
    is_leaving: bool,
    entered: Option<Online>,
    trip: Option<Trip>,
    /// Still loads a map that nobody waits for any more. It cannot be stopped, so the next
    /// one waits for its end. Otherwise a host that changes its mind all the time would start
    /// a loader each time.
    late: Option<Loader>,
    /// The part of the game that the lobby needs now.
    goal: Option<AppMode>,
    /// Whom this player has banned since the program started.
    banned: BanList,
}

type Loader = JoinHandle<io::Result<Cargo>>;

/// A map on its way into the game.
pub struct Trip {
    pub map: i32,
    pub mode: i32,
    is_started: bool,
    loader: Option<Loader>,
    cargo: Option<Cargo>,
    progress: Arc<Progress>,
    /// What the host says about it.
    waiting: LoadingState,
    /// The host has been asked to let this player in.
    is_told: bool,
}

/// How far the loader is.
#[derive(Default)]
struct Progress {
    /// The map has been read from the original's files before.
    is_imported: AtomicBool,
    percent: AtomicU32,
}

enum Cargo {
    Map(Box<LoadedMap>),
    /// The dorm is built by its own code and only lacks what the rules have to know.
    Dorm(Box<BuiltLevel>),
}

impl Journey {
    pub fn is_joining(&self) -> bool {
        self.is_joining
    }

    pub fn trip(&self) -> Option<&Trip> {
        self.trip.as_ref()
    }

    /// Goes to another map or to none.
    fn turn_to(&mut self, trip: Option<Trip>) {
        let old = std::mem::replace(&mut self.trip, trip);
        if let Some(loader) = old.and_then(|trip| trip.loader) {
            self.late = Some(loader);
        }
    }

    /// Starts to load the next map as soon as nothing else is loaded.
    fn load_next(&mut self) {
        self.late.take_if(|loader| loader.is_finished());
        if let Some(trip) = &mut self.trip
            && !trip.is_started
            && self.late.is_none()
        {
            trip.start();
        }
    }
}

impl Trip {
    fn new(map: i32, mode: i32) -> Self {
        Self {
            map,
            mode,
            is_started: false,
            loader: None,
            cargo: None,
            progress: Arc::default(),
            waiting: LoadingState::Loading,
            is_told: false,
        }
    }

    fn start(&mut self) {
        let (map, report) = (self.map, self.progress.clone());
        self.loader = Some(thread::spawn(move || load(map, &report)));
        self.is_started = true;
    }

    /// How much of the map is loaded.
    pub fn share(&self) -> f32 {
        if self.cargo.is_some() || self.is_told {
            1.0
        } else {
            self.progress.percent.load(Ordering::Relaxed) as f32 / 100.0
        }
    }

    /// `LoadingScreen.UpdateProgressText` `0x12AB830`.
    pub fn text(&self) -> String {
        if !self.is_told {
            return if !self.is_started || self.progress.is_imported.load(Ordering::Relaxed) {
                format!("Loading map ({:.0}%)", 100.0 * self.share())
            } else {
                "Reading map for the first time..".into()
            };
        }
        match self.waiting {
            LoadingState::WaitingForPlayers => "Waiting for players..",
            LoadingState::Joining => "Joining game!",
            _ => "Waiting for host..",
        }
        .into()
    }
}

/// Runs in a thread of its own.
fn load(map: i32, progress: &Progress) -> io::Result<Cargo> {
    let scene = net_map(map)
        .ok_or_else(|| io::Error::other(format!("There is no map {map}")))?
        .scene;
    ensure_map_imported(scene)?;
    progress.is_imported.store(true, Ordering::Relaxed);
    if map == DORM {
        return scene::load_facts(scene).map(|level| Cargo::Dorm(Box::new(level)));
    }
    let report = |share: f32| {
        let percent = (100.0 * share) as u32;
        progress.percent.store(percent, Ordering::Relaxed);
    };
    let map = scene::load(scene, report)?;
    Ok(Cargo::Map(Box::new(map)))
}

/// `+connect_lobby <number>` is how Steam starts a game for somebody who accepts an invitation.
fn read_command_line(mut wishes: MessageWriter<Travel>) {
    let mut args = std::env::args().skip_while(|arg| arg != "+connect_lobby");
    if let Some(lobby) = args.nth(1).and_then(|lobby| lobby.parse().ok()) {
        wishes.write(Travel::Join {
            lobby,
            agreed: false,
        });
    }
}

/// Starts what the windows and Steam's friend list ask for.
fn set_out(
    mut wishes: MessageReader<Travel>,
    (time, settings): (Res<Time<Real>>, Res<GameSettings>),
    mut art: ResMut<Art>,
    mut service: ResMut<Service>,
    mut journey: ResMut<Journey>,
    mut notices: ResMut<Notices>,
) {
    for wish in wishes.read() {
        // Nobody has opened a window yet if an invitation started this.
        art.ask();
        if let Travel::Join { lobby, .. } = wish
            && let Some(service) = service.get()
            && service.lock().lobby_id() == Some(*lobby)
        {
            // The player is there already.
            continue;
        }
        leave(&service, &mut journey);
        if matches!(wish, Travel::Leave) {
            continue;
        }
        let service = match service.connect() {
            Ok(service) => service,
            Err(_) if matches!(wish, Travel::Practice { .. }) => {
                if let Travel::Practice { map } = wish {
                    let link = MemoryLobby::new().join(ALONE, "Player");
                    let now = time.elapsed_secs_f64();
                    let streamer_mode = settings.streamer_mode;
                    let online = Online::practice(now, Box::new(link), *map, streamer_mode);
                    journey.entered = Some(online);
                    journey.is_joining = true;
                }
                continue;
            }
            Err(error) => {
                notices.tell("Steam", error);
                continue;
            }
        };
        journey.is_joining = true;
        journey.has_just_asked = true;
        journey.intent = Some(match wish {
            Travel::Join { lobby, agreed } => {
                info!("Entering lobby {lobby}");
                service.lock().join(*lobby);
                Intent::Join { agreed: *agreed }
            }
            Travel::Host {
                visibility,
                settings,
            } => {
                // `Host` writes the lobby's settings.
                info!("Opening a lobby for {} players", settings.max_players);
                service
                    .lock()
                    .create(*visibility, settings.max_players, Vec::new());
                Intent::Host(settings.clone())
            }
            Travel::Practice { map } => {
                service
                    .lock()
                    .create(Visibility::Friends, MAX_PLAYERS, Vec::new());
                Intent::Practice { map: *map }
            }
            Travel::Leave => continue,
        });
    }
}

/// Leaves the lobby, if there is one, and goes back to the main menu.
fn leave(service: &Service, journey: &mut Journey) {
    if let Some(service) = service.get() {
        let mut service = service.lock();
        if service.lobby_id().is_some() {
            info!("Leaving the lobby");
        }
        service.leave();
    }
    journey.turn_to(None);
    *journey = Journey {
        late: journey.late.take(),
        is_leaving: true,
        goal: Some(AppMode::Menu),
        banned: journey.banned.clone(),
        ..default()
    };
}

/// Lobbies only change between two frames. Otherwise a system would find itself without the
/// lobby that its neighbours have just used. A new one comes a frame after the end of the old
/// one, so that everybody notices that end.
fn change_lobby(mut commands: Commands, mut journey: ResMut<Journey>) {
    if journey.is_leaving {
        journey.is_leaving = false;
        commands.remove_resource::<Online>();
    } else if journey.entered.is_some()
        && let Some(online) = journey.entered.take()
    {
        commands.insert_resource(online);
    }
}

/// The service has found a lobby, or it has not.
fn arrive(
    mut news: MessageReader<ServiceNews>,
    mut wishes: MessageWriter<Travel>,
    (time, settings): (Res<Time<Real>>, Res<GameSettings>),
    service: Res<Service>,
    mut journey: ResMut<Journey>,
    mut notices: ResMut<Notices>,
) {
    let has_just_asked = std::mem::take(&mut journey.has_just_asked);
    for ServiceNews(event) in news.read() {
        match event {
            LobbyEvent::Found(_) | LobbyEvent::Belongings(_) => {}
            LobbyEvent::Entered(_) | LobbyEvent::NotEntered(_) if has_just_asked => {}
            LobbyEvent::Invited { lobby } => {
                wishes.write(Travel::Join {
                    lobby: *lobby,
                    agreed: false,
                });
            }
            LobbyEvent::NotEntered(reason) => {
                let text = match journey.intent.take() {
                    Some(Intent::Join { .. }) => "Error when entering lobby.",
                    Some(_) => "Failed to create lobby!",
                    None => continue,
                };
                warn!("{text} {reason}");
                notices.tell("Error", format!("{text}\n{reason}"));
                leave(&service, &mut journey);
            }
            LobbyEvent::Entered(info) => {
                let Some(service) = service.get() else {
                    continue;
                };
                let its_settings = match journey.intent {
                    Some(Intent::Join { .. }) => format!(
                        ", version \"{}\", host {:?}, {:?}",
                        info.shown_version(),
                        info.host,
                        info.state
                    ),
                    // `Host` has not written them yet.
                    _ => String::new(),
                };
                info!(
                    "In lobby {}: {} of {} players{its_settings}",
                    info.id, info.players, info.max_players
                );
                let now = time.elapsed_secs_f64();
                let link: Box<Shared> = Box::new(service.clone());
                let streamer_mode = settings.streamer_mode;
                let online = match journey.intent.take() {
                    Some(Intent::Join { agreed }) => {
                        if let Some(prompt) = objection(info, agreed) {
                            info!("Not staying there: {}", prompt.title);
                            notices.show(prompt);
                            service.lock().leave();
                            journey.is_joining = false;
                            continue;
                        }
                        Online::join(now, link, streamer_mode)
                    }
                    Some(Intent::Host(settings)) => {
                        Online::open(now, link, &settings, streamer_mode)
                            .with_bans(journey.banned.clone())
                    }
                    Some(Intent::Practice { map }) => {
                        Online::practice(now, link, map, streamer_mode)
                            .with_bans(journey.banned.clone())
                    }
                    None => {
                        service.lock().leave();
                        continue;
                    }
                };
                journey.entered = Some(online);
            }
        }
    }
}

/// Why the player should not stay in a lobby (`SteamManager.LobbyEnter` `0x1154970`).
fn objection(lobby: &LobbyInfo, agreed: bool) -> Option<Prompt> {
    match lobby.refusal()? {
        Refusal::WrongVersion { host } => Some(Prompt::new(
            "Wrong version",
            format!(
                "This game speaks the language of version {GAME_VERSION}, but server is on \
                 {host}. Players on different versions cannot play together."
            ),
        )),
        Refusal::UnmodifiedHost if agreed => None,
        Refusal::UnmodifiedHost => Some(ask_about_host(lobby.id)),
    }
}

/// The original keeps modified and unmodified games apart, and this one is not the original.
pub fn ask_about_host(lobby: u64) -> Prompt {
    Prompt {
        ask: Some(Ask::JoinAnyway { lobby }),
        ..Prompt::new(
            "Unmodified host",
            "The host of this lobby runs the original game and does not expect other programs. \
             Join only if the host knows about this one and agrees. Otherwise pick a lobby \
             of a modified host.",
        )
    }
}

/// The lobby says what comes next.
fn follow(
    mode: Res<State<AppMode>>,
    mut news: MessageReader<OnlineNews>,
    service: Res<Service>,
    mut journey: ResMut<Journey>,
    mut notices: ResMut<Notices>,
    (mut active, mut prepared): (ResMut<ActiveMap>, ResMut<PreparedMap>),
) {
    for OnlineNews(item) in news.read() {
        report(item, journey.trip.as_ref());
        match item {
            News::LoadMap { map, mode } => {
                journey.is_joining = false;
                journey.turn_to(Some(Trip::new(*map, *mode)));
                journey.goal = Some(AppMode::Loading);
            }
            News::Waiting(state) => {
                if let Some(trip) = &mut journey.trip {
                    trip.waiting = *state;
                }
            }
            News::EnterMap => {
                let Some(trip) = &mut journey.trip else {
                    continue;
                };
                trip.waiting = LoadingState::Joining;
                journey.goal = Some(if trip.map == DORM {
                    AppMode::Dorm
                } else {
                    if let Some(Cargo::Map(map)) = trip.cargo.take() {
                        active.id = map.id;
                        prepared.0 = Some(*map);
                    }
                    AppMode::Map
                });
            }
            // Every win screen has one winner.
            News::Round(Effect::Winner { .. }) if *mode.get() == AppMode::WinScreen => {}
            News::Round(Effect::Winner { .. }) => {
                // It can also come while a map is loaded, or before the host has named one.
                journey.turn_to(None);
                journey.is_joining = false;
                journey.goal = Some(AppMode::WinScreen);
            }
            News::Left(why) => {
                notices.show(farewell(*why));
                leave(&service, &mut journey);
            }
            News::MemberJoined(_) | News::MemberLeft(_) | News::Round(_) => {}
        }
    }
}

/// Tells the log about the way through the lobby.
fn report(news: &News, trip: Option<&Trip>) {
    match news {
        News::LoadMap { map, mode } => {
            let map_name = net_map(*map).map_or("?", |map| map.name);
            let mode_name = net_mode(*mode).map_or("?", |mode| mode.name);
            info!("The host goes to map {map} ({map_name}) with mode {mode} ({mode_name})");
        }
        News::Waiting(state) if trip.is_some_and(|trip| trip.waiting != *state) => {
            info!("The host lets this player wait: {state:?}");
        }
        News::EnterMap => info!("The host lets this player in"),
        News::Left(why) => info!("The lobby is over: {why:?}"),
        News::MemberJoined(player) => info!("Player {} is in the lobby", short(*player)),
        News::MemberLeft(player) => info!("Player {} has left the lobby", short(*player)),
        News::Round(Effect::Spawned { .. }) => info!("This player stands in the map"),
        News::Round(Effect::Watching) => info!("This player watches the round"),
        News::Round(Effect::Winner { .. }) => info!("The game is over"),
        News::Waiting(_) | News::Round(_) => {}
    }
}

/// What the original writes when somebody leaves a lobby against their will.
fn farewell(why: Leaving) -> Prompt {
    let reason = match why {
        Leaving::HostLeft => {
            return Prompt::new("Rip", "Server owner left the game and closed the server");
        }
        Leaving::Told(LeaveReason::Other(number)) => number.to_string(),
        Leaving::Told(reason) => format!("{reason:?}"),
        // The original asks for ever. A host that has banned somebody does not answer.
        Leaving::NoAnswer => "The host does not answer".into(),
        Leaving::LostLobby => format!("{:?}", LeaveReason::LostConnection),
    };
    Prompt::new("Game Left", format!("You left server. Reason: ({reason})"))
}

/// Tells the network when the map is there. The old scene has to be gone by then, because
/// the host may let this player in at once.
fn unload(
    mode: Res<State<AppMode>>,
    service: Res<Service>,
    online: Option<ResMut<Online>>,
    mut journey: ResMut<Journey>,
    mut notices: ResMut<Notices>,
) {
    journey.load_next();
    let Some(trip) = &mut journey.trip else {
        return;
    };
    if let Some(loader) = trip.loader.take_if(|loader| loader.is_finished()) {
        match loader.join() {
            Ok(Ok(cargo)) => {
                info!("Map {} is loaded", trip.map);
                trip.cargo = Some(cargo);
            }
            failure => {
                let reason = match failure {
                    Ok(Err(error)) => error.to_string(),
                    _ => "The loader has stopped".into(),
                };
                error!("Map {} cannot be loaded: {reason}", trip.map);
                notices.tell("Error", format!("This map cannot be loaded.\n{reason}"));
                return leave(&service, &mut journey);
            }
        }
    }
    if let Some(mut online) = online
        && trip.cargo.is_some()
        && !trip.is_told
        && *mode.get() == AppMode::Loading
    {
        trip.is_told = true;
        online.map_loaded();
    }
}

/// Switches to the part of the game that the lobby needs, behind a black screen.
fn change_scene(
    mode: Res<State<AppMode>>,
    mut journey: ResMut<Journey>,
    mut fade: ResMut<FadeState>,
) {
    let Some(goal) = journey.goal else { return };
    if fade.is_fading_out() {
        return;
    }
    if *mode.get() == goal {
        journey.goal = None;
    } else {
        fade.start_transition(TransitionTarget::Mode(goal));
    }
}

/// The dorm stands. It gets what the rules have to know about it.
fn furnish_dorm(mut commands: Commands, mut journey: ResMut<Journey>) {
    let trip = journey.trip.as_mut();
    if let Some(Cargo::Dorm(level)) = trip.and_then(|trip| trip.cargo.take()) {
        level.spawn(&mut commands);
    }
}

fn enter_scene(mut online: ResMut<Online>) {
    online.scene_built();
}

fn leave_scene(mut online: ResMut<Online>) {
    online.scene_ended();
}

fn clear_dorm(mut commands: Commands, of_map: Query<Entity, With<OfMap>>) {
    scene::clear(&mut commands, &of_map);
}

/// Nobody flies through walls in a lobby, and a window does not stop a running player,
/// except for the list of players.
fn follow_the_rules(
    online: Option<Res<Online>>,
    rosters: Query<(), With<Roster>>,
    mut settings: ResMut<FpsSettings>,
) {
    let allow_noclip = online.is_none();
    let keep_moving = online.is_some() && rosters.is_empty();
    if (settings.allow_noclip, settings.keep_moving) != (allow_noclip, keep_moving) {
        (settings.allow_noclip, settings.keep_moving) = (allow_noclip, keep_moving);
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<Journey>()
        .add_message::<Travel>()
        .add_systems(Startup, read_command_line)
        .add_systems(
            Update,
            (
                // What the player wants counts more than what the lobby has said before.
                follow,
                set_out,
                arrive,
                unload,
                change_scene.run_if(resource_exists::<FadeState>),
                follow_the_rules,
            )
                .chain(),
        )
        .add_systems(Last, change_lobby)
        .add_systems(OnEnter(AppMode::Dorm), furnish_dorm)
        .add_systems(OnExit(AppMode::Dorm), clear_dorm);
    for scene in [AppMode::Dorm, AppMode::Map] {
        let online = resource_exists::<Online>;
        app.add_systems(OnEnter(scene), enter_scene.run_if(online))
            .add_systems(OnExit(scene), leave_scene.run_if(online));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn only_one_map_is_loaded_at_a_time() {
        let mut journey = Journey::default();
        let (finish, wait) = mpsc::channel::<()>();
        let slow = thread::spawn(move || {
            let _ = wait.recv();
            Err(io::Error::other("nobody wants this map any more"))
        });
        journey.turn_to(Some(Trip {
            is_started: true,
            loader: Some(slow),
            ..Trip::new(3, 0)
        }));
        // There is no map with this number, so the loader ends at once.
        for _ in 0..100 {
            journey.turn_to(Some(Trip::new(-1, 0)));
            journey.load_next();
            assert!(!journey.trip.as_ref().unwrap().is_started);
        }
        journey.turn_to(None);
        journey.turn_to(Some(Trip::new(-1, 0)));
        assert!(journey.late.is_some());

        finish.send(()).unwrap();
        while !journey.trip.as_ref().unwrap().is_started {
            journey.load_next();
        }
        assert!(journey.late.is_none());
    }

    #[test]
    fn a_frame_without_a_lobby_lies_between_two_lobbies() {
        let lobby = || {
            let link = MemoryLobby::new().join(ALONE, "Player");
            Online::practice(0.0, Box::new(link), 3, false)
        };
        let mut app = App::new();
        app.add_systems(Last, change_lobby)
            .insert_resource(lobby())
            .insert_resource(Journey {
                is_leaving: true,
                entered: Some(lobby()),
                ..default()
            });
        for is_there in [false, true, true] {
            app.update();
            assert_eq!(app.world().contains_resource::<Online>(), is_there);
        }
    }
}
