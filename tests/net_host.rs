//! Whole games without Steam: a host and several players in one process, from the lobby to
//! the winner and back. The players' bodies are points on a flat world.

use bevy::math::Vec3;
use fastrand::Rng;
use fps_controller::net::client::{Client, News, OwnBody};
use fps_controller::net::facts::BUTTONS;
use fps_controller::net::host::{BanList, Host, HostSettings, MapObject, SpawnArea, World};
use fps_controller::net::items::{HeldItem, Item, SNOWBALL, Slot};
use fps_controller::net::lobby::key;
use fps_controller::net::loot::Loot;
use fps_controller::net::movement::OwnMovement;
use fps_controller::net::packet::{
    CHANNEL_FROM_HOST, CHANNEL_TO_HOST, ClientPacket, Delivery, HostPacket, LeaveReason, ModeState,
    PeerPacket, PlayerId,
};
use fps_controller::net::round::{Effect, Round};
use fps_controller::net::session::{Leaving, Stage};
use fps_controller::net::tables::{DORM, MODES, ModeKind, PRACTICE, WAITING_ROOM};
use fps_controller::net::transport::{Link, MemoryLink, MemoryLobby, signed};
use fps_controller::net::wire::Blob;

/// Two physics steps in a frame.
const FRAME: f64 = 0.04;
const STEP: f32 = 0.02;
const STANDING: f32 = 1.9;
const READY_BUTTON: i32 = 4;
const SNOW_PILE: i32 = 0;
/// A thing that nobody can carry.
const PIZZA: i32 = 1;
/// Beyond this players are in the safe zone, on the hill or at the finish.
const GOAL: f32 = 30.0;
const ABYSS: Vec3 = Vec3::new(0.0, -50.0, 0.0);

/// The same flat map for every mode.
struct Flat;

impl World for Flat {
    fn ground(&mut self, area: SpawnArea, random: &mut Rng) -> Option<Vec3> {
        let side = match area {
            SpawnArea::Side(0) => -15.0,
            SpawnArea::Side(_) => 15.0,
            _ => 0.0,
        };
        let place = || random.f32() * 20.0 - 10.0;
        let (x, z) = {
            let mut place = place;
            (place(), place())
        };
        Some(Vec3::new(x, 0.0, z + side))
    }

    fn objects(&self) -> Vec<(i32, MapObject)> {
        let mut objects = vec![
            (READY_BUTTON, MapObject::ReadyButton),
            (SNOW_PILE, MapObject::SnowPile(Vec3::ZERO)),
            (PIZZA, MapObject::Other),
        ];
        objects.extend((0..10).map(|place| (100 + place, MapObject::Stone(place))));
        objects
    }

    fn kill_height(&self) -> Option<f32> {
        Some(-10.0)
    }

    fn is_safe(&self, player: Vec3) -> bool {
        player.x > GOAL
    }

    fn tiles(&self, player: Vec3) -> Vec<i32> {
        let place = |at: f32| (at / 5.0).floor() as i32 + 10;
        vec![place(player.x) * 20 + place(player.z)]
    }
}

/// One computer with a player.
struct Seat {
    id: PlayerId,
    link: MemoryLink,
    client: Client,
    /// Seconds that this computer needs to load a map, and then to build its world.
    load_time: f64,
    build_time: f64,
    loaded_at: Option<f64>,
    built_at: Option<f64>,
    body: Option<Vec3>,
    velocity: Vec3,
    /// Degrees to the right and down.
    view: (f32, f32),
    /// Everything that happened since the test last looked.
    news: Vec<News>,
    /// What the host has said about the mode, and when.
    heard: Vec<(f64, HostPacket)>,
}

impl Seat {
    fn new(lobby: &MemoryLobby, id: PlayerId, now: f64) -> Self {
        let link = lobby.join(id, &format!("Player {id}"));
        let client = Client::new(now, &link, false);
        Self {
            id,
            link,
            client,
            load_time: 1.0,
            build_time: 0.5,
            loaded_at: None,
            built_at: None,
            body: None,
            velocity: Vec3::ZERO,
            view: (0.0, 0.0),
            news: Vec::new(),
            heard: Vec::new(),
        }
    }

    fn round(&self) -> &Round {
        self.client.round().expect("the player is in a round")
    }

    fn own(&self) -> Option<OwnBody> {
        let position = self.body?;
        let (yaw, pitch) = self.view;
        let movement = OwnMovement {
            position,
            yaw,
            pitch,
            velocity: self.velocity,
        };
        Some(OwnBody {
            movement,
            crouching: false,
        })
    }

    /// What the game does with the news.
    fn follow(&mut self, news: Vec<News>, now: f64) {
        for event in &news {
            match *event {
                News::LoadMap { .. } => {
                    self.loaded_at = Some(now + self.load_time);
                    self.built_at = None;
                }
                News::EnterMap => self.built_at = Some(now + self.build_time),
                News::Round(Effect::Mode(ref packet)) => self.heard.push((now, packet.clone())),
                News::Round(Effect::Spawned { position }) => {
                    self.body = Some(position);
                    self.velocity = Vec3::ZERO;
                }
                News::Round(Effect::Respawned { player, position }) if player == self.id => {
                    self.body = Some(position);
                    self.velocity = Vec3::ZERO;
                }
                News::Round(Effect::Died { player, .. }) if player == self.id => self.body = None,
                News::Round(Effect::Pushed { velocity }) => self.velocity += velocity,
                News::Left(_) => self.body = None,
                _ => {}
            }
        }
        self.news.extend(news);
        if self.loaded_at.is_some_and(|due| now >= due) {
            self.loaded_at = None;
            self.client.map_loaded();
        }
    }

    /// Lets the body fall to the ground and slide to a halt.
    fn move_body(&mut self) {
        let Some(body) = &mut self.body else {
            return;
        };
        let seconds = FRAME as f32;
        *body += self.velocity * seconds;
        self.velocity *= 0.8;
        let floor = if body.y < 0.0 { f32::MIN } else { STANDING };
        body.y = (body.y - 20.0 * seconds).max(floor);
    }

    fn walk(&mut self, step: Vec3) {
        if self.client.can_act()
            && let Some(body) = &mut self.body
        {
            *body += step;
        }
    }

    /// What only a modified game would send.
    fn force(&mut self, packet: &ClientPacket) {
        let bytes = packet.encode();
        self.link
            .send(1, CHANNEL_TO_HOST, Delivery::Reliable, &bytes);
    }

    fn took_place(&self, wanted: impl Fn(&News) -> bool) -> bool {
        self.news.iter().any(wanted)
    }

    fn effects(&self) -> impl Iterator<Item = &Effect> {
        self.news.iter().filter_map(|news| match news {
            News::Round(effect) => Some(effect),
            _ => None,
        })
    }
}

/// A lobby whose first seat is the host's.
struct Game {
    lobby: MemoryLobby,
    host: Host,
    seats: Vec<Seat>,
    now: f64,
}

impl Game {
    /// Everybody is there from the start.
    fn new(players: u64, settings: &HostSettings) -> Self {
        let mut game = Self::with_host(|link| Host::new(0.0, link, settings));
        for id in 2..=players {
            game.join(id);
        }
        game
    }

    fn with_host(open: impl FnOnce(&MemoryLink) -> Host) -> Self {
        let lobby = MemoryLobby::recorded();
        let seat = Seat::new(&lobby, 1, 0.0);
        Self {
            host: open(&seat.link).with_seed(5),
            seats: vec![seat],
            lobby,
            now: 0.0,
        }
    }

    /// Only this mode is ever drawn.
    fn with_mode(players: u64, kind: ModeKind) -> Self {
        let modes = MODES.map(|mode| mode.kind == kind);
        Self::new(
            players,
            &HostSettings {
                modes,
                ..HostSettings::default()
            },
        )
    }

    fn join(&mut self, id: PlayerId) -> &mut Seat {
        let seat = Seat::new(&self.lobby, id, self.now);
        self.seats.push(seat);
        self.seats.last_mut().expect("somebody has just sat down")
    }

    fn seat(&mut self, id: PlayerId) -> &mut Seat {
        self.seats
            .iter_mut()
            .find(|seat| seat.id == id)
            .expect("the player has a seat")
    }

    fn frame(&mut self) {
        self.now += FRAME;
        for index in 0..self.seats.len() {
            let seat = &mut self.seats[index];
            seat.move_body();
            let incoming = seat.link.receive();
            let own = seat.own();
            if index == 0 {
                let movement = own.map(|own| own.movement);
                self.host
                    .update(self.now, &mut seat.link, &incoming, movement, &mut Flat);
                for player in self.host.take_dismissed() {
                    seat.client.dismiss(&seat.link, player);
                }
            }
            let news = seat.client.update(self.now, &mut seat.link, &incoming, own);
            seat.client.fixed_step(STEP);
            seat.client.fixed_step(STEP);
            seat.follow(news, self.now);
            if seat.built_at.is_some_and(|due| self.now >= due) {
                seat.built_at = None;
                seat.body = None;
                if index == 0 {
                    self.host.scene_started(&Flat);
                }
                seat.client.scene_started(&mut seat.link);
            }
        }
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as u32 {
            self.frame();
        }
    }

    /// Runs until `done`, at most for this long.
    fn run_until(&mut self, limit: f64, what: &str, done: impl Fn(&Self) -> bool) {
        let end = self.now + limit;
        while !done(self) {
            assert!(self.now < end, "waited {limit} seconds in vain: {what}");
            self.frame();
        }
    }

    /// Every player is in a round of this mode and knows everybody else.
    fn everybody_sees_everybody(&self, mode: i32) -> bool {
        self.seats.iter().all(|seat| {
            seat.client.session().stage() == Stage::InRound
                && seat.client.session().map().map(|(_, mode)| mode) == Some(mode)
                && seat
                    .client
                    .round()
                    .is_some_and(|round| round.players().count() == self.seats.len())
        })
    }

    fn enter_lobby(&mut self) {
        self.run_until(20.0, "everybody is in the lobby", |game| {
            game.everybody_sees_everybody(WAITING_ROOM)
        });
    }

    fn press_ready(&mut self) {
        for seat in &mut self.seats {
            assert!(seat.client.interact(&mut seat.link, READY_BUTTON));
        }
    }

    /// Goes from the lobby into the first round.
    fn start(&mut self) {
        self.enter_lobby();
        self.press_ready();
        self.run_until(20.0, "the first round begins", |game| {
            game.seats.iter().all(|seat| {
                seat.client.round().is_some_and(|round| {
                    round.mode.kind != ModeKind::Waiting && round.players().count() > 0
                })
            })
        });
        for seat in &mut self.seats {
            seat.news.clear();
        }
    }

    fn play(&mut self) {
        self.run_until(20.0, "the freeze ends", |game| {
            game.seats
                .iter()
                .all(|seat| seat.round().phase() == ModeState::Playing)
        });
    }

    /// Nobody has sent anything that an original host could not have handled.
    fn assert_no_complaints(&mut self) {
        assert_eq!(self.host.take_complaints(), []);
    }

    /// Everybody knows the same about the round. The host's own player gets the news one
    /// frame later than the others.
    fn assert_agreement(&self) {
        let known = |seat: &Seat| {
            let round = seat.round();
            let mut living: Vec<PlayerId> = round
                .players()
                .filter(|(_, player)| player.alive)
                .map(|(id, _)| id)
                .collect();
            living.sort_unstable();
            (living, round.phase(), round.facts().clone())
        };
        let expected = known(&self.seats[1]);
        for seat in &self.seats[2..] {
            assert_eq!(known(seat), expected, "player {}", seat.id);
        }
    }
}

#[test]
fn a_lobby_plays_until_one_player_is_left() {
    let mut game = Game::with_mode(4, ModeKind::Tag);
    game.enter_lobby();
    assert_eq!(
        game.lobby.join(9, "Watcher").lobby_data(key::STATE),
        Some("Lobby".into())
    );
    game.lobby.leave(9);
    for seat in &game.seats {
        let numbers: Vec<i32> = seat.round().players().map(|(_, p)| p.number).collect();
        assert_eq!(numbers.len(), 4);
        assert!((1..=4).all(|number| numbers.contains(&number)));
        assert!(!seat.round().frozen());
        let (map, _) = seat.client.session().map().expect("a map is loaded");
        assert_eq!(map, DORM);
    }

    game.press_ready();
    game.run(1.0);
    for seat in &game.seats {
        assert_eq!(seat.round().ready_count(), (4, 4));
        let left = seat.round().seconds_left().expect("the lobby counts down");
        assert!((1.5..3.0).contains(&left), "{left} seconds left");
    }
    game.run_until(10.0, "the round begins", |game| {
        game.everybody_sees_everybody(4)
    });
    let frozen = game.seats.iter().all(|seat| seat.round().frozen());
    assert!(frozen, "nobody can move yet");
    game.play();
    game.assert_agreement();

    // Three players jump into the abyss, one after the other. Whoever is tagged at the end
    // cannot win, so both of them jump.
    let tagged = game.seat(2).round().facts().marked.clone();
    let (tagged, free): (Vec<PlayerId>, Vec<PlayerId>) =
        (1..=4).partition(|id| tagged.contains(id));
    assert_eq!((tagged.len(), free.len()), (2, 2));
    for id in [tagged[0], free[0], tagged[1]] {
        game.seat(id).body = Some(ABYSS);
        game.run(1.5);
        assert!(!game.seat(id).round().is_alive());
        game.assert_agreement();
    }
    let winner = free[1];
    for seat in &game.seats {
        assert!(seat.took_place(|news| *news == News::Round(Effect::GameOver { winner })));
        assert_eq!(seat.round().phase(), ModeState::GameOver);
    }
    game.run_until(10.0, "the winner is shown", |game| {
        game.seats
            .iter()
            .all(|seat| seat.client.session().stage() == Stage::WinScreen)
    });
    let prize = 4_000_000;
    let shown = News::Round(Effect::Winner { winner, prize });
    assert!(game.seat(3).took_place(|news| *news == shown));
    assert!(game.host.playing());

    game.run_until(20.0, "everybody is back in the lobby", |game| {
        game.everybody_sees_everybody(WAITING_ROOM)
    });
    assert!(!game.host.playing());
    assert!(game.seats.iter().all(|seat| seat.round().is_alive()));
    game.assert_no_complaints();
}

#[test]
fn a_late_player_watches_until_the_lobby_is_back() {
    let mut game = Game::with_mode(3, ModeKind::Tag);
    game.start();
    game.play();
    let late = game.join(9);
    late.load_time = 0.2;
    assert!(!game.host.has_begun_to_load(9), "nobody knows the map yet");
    game.run(5.0);
    assert!(game.host.has_begun_to_load(9));
    let late = game.seat(9);
    assert!(late.took_place(|news| *news == News::Round(Effect::Watching)));
    assert!(!late.round().is_alive());
    assert_eq!(late.round().phase(), ModeState::Playing);
    assert_eq!(late.round().alive(), 3);
    let left = late.round().seconds_left().expect("the round has an end");
    let host_left = game.seat(1).round().seconds_left().expect("so has this");
    assert!((left - host_left).abs() < 0.5, "{left} and {host_left}");
    assert!(!game.seat(9).client.can_act());

    for id in [1, 2] {
        game.seat(id).body = Some(ABYSS);
        game.run(1.0);
    }
    game.run_until(60.0, "the lobby is back", |game| {
        game.everybody_sees_everybody(WAITING_ROOM)
    });
    assert!(game.seat(9).round().is_alive());
    game.assert_no_complaints();
}

/// What each of them believes that a player wears.
fn worn(game: &Game, player: PlayerId) -> Vec<Option<Vec<i32>>> {
    let beliefs = game.seats.iter().map(|seat| {
        let outfit = seat.client.outfit(player)?;
        Some(outfit.iter().map(|worn| worn.item).collect())
    });
    beliefs.collect()
}

#[test]
fn everybody_learns_what_the_others_wear() {
    let mut game = Game::new(3, &HostSettings::default());
    for id in 1..=3 {
        let hat = 200 + id as i32;
        game.lobby
            .dress(id, &[(hat, "color:light blue"), (600, "")]);
    }
    game.enter_lobby();
    for id in 1..=3 {
        let items = vec![200 + id as i32, 600];
        assert_eq!(worn(&game, id), vec![Some(items); 3], "{id}");
    }

    // Somebody changes, and somebody else comes later.
    game.lobby.dress(2, &[(416, "")]);
    game.lobby.dress(4, &[(5, "color:golden")]);
    game.join(4);
    game.run(10.0);
    for (id, items) in [(2, vec![416]), (3, vec![203, 600]), (4, vec![5])] {
        assert_eq!(worn(&game, id), vec![Some(items); 4], "{id}");
    }
}

#[test]
fn nobody_waits_forever_for_a_slow_computer() {
    let mut game = Game::with_mode(4, ModeKind::Tag);
    game.enter_lobby();
    game.seat(3).load_time = 25.0;
    game.press_ready();
    game.run(10.0);
    let waiting = |game: &Game| {
        game.seats
            .iter()
            .all(|seat| seat.client.session().stage() != Stage::InRound)
    };
    assert!(waiting(&game), "one player still loads");
    game.run(10.0);
    let playing: Vec<PlayerId> = game
        .seats
        .iter()
        .filter(|seat| seat.client.session().stage() == Stage::InRound)
        .map(|seat| seat.id)
        .collect();
    assert_eq!(playing, [1, 2, 4]);
    game.run(20.0);
    let slow = game.seat(3);
    assert_eq!(slow.client.session().stage(), Stage::InRound);
    assert!(!slow.round().is_alive(), "too late to take part");
    game.assert_no_complaints();
}

#[test]
fn a_punch_reaches_its_target_through_the_host() {
    let mut game = Game::new(3, &HostSettings::default());
    game.enter_lobby();
    game.seat(2).body = Some(Vec3::new(0.0, STANDING, 0.0));
    game.seat(3).body = Some(Vec3::new(2.0, STANDING, 0.0));
    game.run(1.0);
    for seat in &mut game.seats {
        seat.news.clear();
    }
    let seat = game.seat(2);
    let forward = Vec3::new(1.0, -1.0, 0.0);
    assert!(seat.client.punch(&mut seat.link, Some(3), forward));
    assert!(!seat.client.punch(&mut seat.link, Some(3), forward));
    game.run(0.2);
    let push = Effect::Pushed {
        velocity: Vec3::X * 10.0,
    };
    let swing = |effect: &Effect| matches!(effect, Effect::Swung { player: 2, .. });
    assert!(game.seat(3).effects().any(|effect| *effect == push));
    assert!(game.seat(3).effects().any(swing));
    assert!(game.seat(1).effects().any(swing));
    assert_eq!(game.seat(1).effects().filter(|e| **e == push).count(), 0);
    assert_eq!(game.seat(2).effects().count(), 0);
    game.run(1.0);
    let seen = game.seat(1).round().player(3).expect("player 3 is there");
    assert!(seen.body.position.x > 2.5, "the host sees the push");
    game.assert_no_complaints();
}

#[test]
fn snowballs_come_from_piles_and_fly_with_a_number() {
    let mut game = Game::new(3, &HostSettings::default());
    game.enter_lobby();
    game.seat(2).body = Some(Vec3::new(5.0, STANDING, 0.0));
    game.seat(3).body = Some(Vec3::new(40.0, STANDING, 0.0));
    game.run(1.0);
    for id in [2, 2, 3] {
        let seat = game.seat(id);
        assert!(seat.client.interact(&mut seat.link, SNOW_PILE));
        game.run(0.2);
    }
    assert_eq!(game.seat(3).client.hands().held(), None, "too far away");
    let held = game.seat(2).client.hands().held().expect("a snowball");
    assert_eq!((held.item, held.ammo), (SNOWBALL, 1));
    let shown = |game: &mut Game| game.seat(3).round().player(2).and_then(|p| p.item);
    assert_eq!(shown(&mut game), Some(SNOWBALL));

    game.run(0.5);
    let aim = Vec3::new(40.0, STANDING, 0.0);
    let seat = game.seat(2);
    assert_eq!(seat.client.use_item(&mut seat.link, aim), Some(held));
    assert_eq!(seat.client.use_item(&mut seat.link, aim), None);
    assert!(seat.client.hands().held().is_some(), "it has not flown yet");
    game.run(0.2);
    let mut numbers = Vec::new();
    for seat in &game.seats {
        numbers.extend(seat.effects().filter_map(|effect| match effect {
            Effect::ItemUsed { player, object, .. } => Some((*player, *object)),
            _ => None,
        }));
    }
    let (_, object) = numbers[0];
    assert_eq!(numbers, [(2, object); 3]);
    assert_ne!(object, held.object, "a snowball in the air is a new object");
    assert_eq!(game.seat(2).client.hands().held(), None);
    assert_eq!(shown(&mut game), None);

    // It hits, and cannot hit twice.
    let flying = HeldItem { object, ..held };
    for target in [3, 1] {
        let seat = game.seat(2);
        assert!(
            seat.client
                .hit(&mut seat.link, target, flying, Vec3::NEG_X, 0)
        );
    }
    game.run(0.2);
    let push = Effect::Pushed {
        velocity: Vec3::X * 10.0,
    };
    assert!(game.seat(3).effects().any(|effect| *effect == push));
    assert!(!game.seat(1).effects().any(|effect| *effect == push));
    assert_eq!(game.seat(3).round().health(), 100);
    game.assert_no_complaints();
}

#[test]
fn a_kicked_player_can_come_back_but_a_banned_one_cannot() {
    let mut game = Game::new(4, &HostSettings::default());
    game.enter_lobby();
    game.host.kick(3);
    game.host.ban(4);
    game.run(0.2);
    let told = |reason| News::Left(Leaving::Told(reason));
    let kicked = told(LeaveReason::Kicked);
    assert!(game.seat(3).took_place(|news| *news == kicked));
    let banned = told(LeaveReason::Banned);
    assert!(game.seat(4).took_place(|news| *news == banned));
    for id in [3, 4] {
        assert!(!game.host.has_begun_to_load(id), "off the list at once");
        game.seats.retain(|seat| seat.id != id);
        game.lobby.leave(id);
    }
    game.run(0.2);
    assert!(game.everybody_sees_everybody(WAITING_ROOM));

    game.join(3);
    game.enter_lobby();
    game.join(4);
    game.run(15.0);
    assert_eq!(game.seat(4).client.session().stage(), Stage::WaitingForMap);
    assert_eq!(game.seat(1).round().players().count(), 3);
    // They could still talk to the others, so the host's own player ignores them.
    assert!(!game.seat(1).client.session().is_member(4));
    // Nobody tells them why nothing happens.
    game.run(34.0);
    let gives_up = News::Left(Leaving::NoAnswer);
    assert!(game.seat(4).took_place(|news| *news == gives_up));
    assert_eq!(game.seat(1).round().players().count(), 3);
}

/// An original host says it only once, and never again if that gets lost.
#[test]
fn a_lobby_without_voice_chat_says_so_in_its_data_as_well() {
    let settings = HostSettings {
        proximity_chat: false,
        ..HostSettings::default()
    };
    let mut game = Game::new(1, &settings);
    game.join(2);
    let has_voice_chat = |game: &mut Game| {
        let now = game.now;
        let seat = game.seat(2);
        seat.client.update(now, &mut seat.link, &[], None);
        seat.client.rules().proximity_chat
    };
    assert!(!has_voice_chat(&mut game), "nobody has said anything yet");
    // Everything that the host says at first is lost.
    let guest = game.seats.pop().unwrap();
    game.frame();
    game.seats.push(guest);
    assert!(!game.seat(2).link.receive().is_empty());
    assert!(!has_voice_chat(&mut game));
    game.lobby.set_data(key::VOICE_CHAT, "True");
    assert!(has_voice_chat(&mut game));

    // The guest asks again, and the word of the host counts.
    game.run(5.0);
    assert!(!game.seat(2).client.rules().proximity_chat);
}

#[test]
fn a_big_gun_gets_its_user_banned() {
    let mut game = Game::new(3, &HostSettings::default());
    game.enter_lobby();
    let seat = game.seat(3);
    let shot = ClientPacket::UseItem {
        item: 0,
        direction: Vec3::X,
    };
    assert!(!seat.client.session().send(&mut seat.link, &shot));
    game.run(0.2);
    game.assert_no_complaints();
    game.seat(3).force(&shot);
    game.run(0.2);
    let banned = News::Left(Leaving::Told(LeaveReason::Banned));
    assert!(game.seat(3).took_place(|news| *news == banned));
    assert_eq!(game.host.take_complaints().len(), 1);
}

#[test]
fn a_ban_holds_in_the_next_lobby_as_well() {
    let banned = BanList::default();
    for lobby in 1..=2 {
        let settings = HostSettings::default();
        let mut game =
            Game::with_host(|link| Host::new(0.0, link, &settings).with_bans(banned.clone()));
        game.join(2);
        game.join(3);
        if lobby == 1 {
            game.enter_lobby();
            game.host.ban(3);
            game.seats.retain(|seat| seat.id != 3);
            game.lobby.leave(3);
        }
        game.run(15.0);
        assert_eq!(game.seat(1).round().players().count(), 2, "lobby {lobby}");
    }
    assert!(banned.contains(3) && !banned.contains(2));
}

#[test]
fn whoever_returns_at_once_is_let_in_again() {
    let mut game = Game::new(3, &HostSettings::default());
    game.enter_lobby();
    // Both happens between two frames of the host.
    game.seats.retain(|seat| seat.id != 3);
    game.lobby.leave(3);
    game.join(3);
    // The first thing that the host says must not get lost with the old connection.
    game.frame();
    let asked_to_load = |news: &News| matches!(news, News::LoadMap { .. });
    assert!(game.seat(3).took_place(asked_to_load));
    game.run(4.0);
    assert!(game.everybody_sees_everybody(WAITING_ROOM));
    game.assert_no_complaints();
}

/// Steam cannot remove anybody, and a changed game does not go when it is told to.
#[test]
fn whoever_is_sent_away_is_gone_even_if_they_stay() {
    let mut game = Game::new(3, &HostSettings::default());
    game.enter_lobby();
    game.host.kick(3);
    game.frame();
    assert!(game.seat(1).took_place(|news| *news == News::MemberLeft(3)));
    let told = News::Left(Leaving::Told(LeaveReason::Kicked));
    assert!(game.seat(3).took_place(|news| *news == told));

    let step = PeerPacket::PlayerPosition { position: Vec3::X };
    for _ in 0..50 {
        let link = &mut game.seat(3).link;
        link.send(1, CHANNEL_TO_HOST, Delivery::Unreliable, &step.encode());
        game.frame();
        assert!(game.seat(1).round().player(3).is_none());
    }
    // A kick is no ban.
    game.seats.retain(|seat| seat.id != 3);
    game.lobby.leave(3);
    game.join(3);
    game.enter_lobby();
}

/// What a member asks for costs the host far more than the question costs them.
#[test]
fn nobody_can_flood_the_host() {
    let mut game = Game::new(3, &HostSettings::default());
    game.enter_lobby();
    game.run(2.0);
    game.assert_no_complaints();
    game.lobby.take_sent();
    let inventory = |size| ClientPacket::SerializedInventory {
        inventory: Blob(vec![7; size]),
    };
    let shown = |game: &Game| {
        let sent = game.lobby.take_sent().into_iter();
        let sent = sent.filter(|sent| sent.from == 1 && sent.channel == CHANNEL_FROM_HOST);
        sent.filter(|sent| sent.bytes.len() > 4000).count()
    };
    game.seat(3).force(&inventory(100_000));
    game.run(0.2);
    assert_eq!(shown(&game), 0, "it is too large");
    assert_eq!(game.host.take_complaints().len(), 1);

    game.seat(3).force(&inventory(4000));
    game.run(0.2);
    assert_eq!(shown(&game), 2, "the others hear of it once");

    let streamer_mode = false;
    for _ in 0..100 {
        game.seat(3)
            .force(&ClientPacket::RequestToSpawn { streamer_mode });
        game.seat(2).force(&ClientPacket::RequestAllPlayers);
    }
    game.run(0.2);
    assert_eq!(shown(&game), 2, "one answer for each of them");
    game.assert_no_complaints();
    game.run(1.0);
    game.seat(2).force(&ClientPacket::RequestAllPlayers);
    game.run(0.2);
    assert_eq!(shown(&game), 1, "a second later there is another answer");

    for _ in 0..1000 {
        game.seat(3).force(&inventory(4000));
    }
    game.run(0.2);
    let passed_on = shown(&game);
    assert!((20..200).contains(&passed_on), "{passed_on}");
    assert!(!game.host.take_complaints().is_empty());
    // The others play on.
    assert!(game.seat(2).client.can_act());
}

#[test]
fn requests_that_no_game_can_handle_are_not_passed_on() {
    let mut game = Game::with_mode(3, ModeKind::KingOfTheHill);
    game.start();
    game.play();
    game.run(0.5);
    for seat in &mut game.seats {
        seat.news.clear();
    }
    let hit = |item: i32| ClientPacket::DamagePlayer {
        target: 3,
        damage: 1,
        direction: Vec3::X,
        item,
        object: 0,
    };
    let twice = vec![("dye".to_owned(), "1".to_owned()); 2];
    let nonsense = [
        ClientPacket::TryInteract { object: PIZZA },
        // The button of the waiting room, which Lights Out has as well.
        ClientPacket::TryInteract {
            object: READY_BUTTON,
        },
        // Milk, pizza and the grenade are no weapons.
        hit(11),
        hit(12),
        hit(13),
        ClientPacket::ReceivedDrop {
            item_definition: 1,
            attributes: twice,
        },
    ];
    game.lobby.take_sent();
    for packet in &nonsense {
        game.seat(3).force(packet);
    }
    game.run(0.2);
    assert_eq!(game.host.take_complaints().len(), nonsense.len());
    let said = |seat: &Seat| {
        seat.effects().any(|effect| {
            matches!(
                effect,
                Effect::Interacted { .. } | Effect::Ready(_) | Effect::Hurt { .. }
            )
        })
    };
    assert!(!game.seats.iter().any(said));
}

/// The original's host sends them back to whoever has sent them, too, and does not look at what
/// they say.
#[test]
fn everybody_hears_about_new_items() {
    let mut game = Game::with_mode(3, ModeKind::KingOfTheHill);
    game.start();
    game.play();
    let list = signed(3, &[(1000, ""), (200, "color:red")]);
    let drop = Blob(list);
    game.seat(3).force(&ClientPacket::SerializedDrop { drop });
    game.seat(2).force(&ClientPacket::ReceivedDrop {
        item_definition: 123_456,
        attributes: vec![("brand".to_owned(), "yike".to_owned())],
    });
    game.run(0.2);
    let unboxed = Effect::Unboxed {
        player: 3,
        loot: Loot::read(200, "color:red"),
    };
    let received = Effect::GotDrop {
        player: 2,
        loot: Loot::read(123_456, "brand:yike"),
    };
    for seat in &game.seats {
        for news in [&unboxed, &received] {
            assert_eq!(seat.effects().filter(|effect| *effect == news).count(), 1);
        }
    }
    game.assert_no_complaints();
}

/// Original games enter the round as soon as the host's time limit lets them in. Then they
/// ask for the time and the pieces of the map, and never again.
#[test]
fn questions_from_a_round_that_the_host_does_not_see_yet_are_answered_later() {
    let mut game = Game::with_mode(4, ModeKind::FallingPlatforms);
    game.enter_lobby();
    game.seat(4).load_time = 60.0;
    game.seat(1).build_time = 3.0;
    game.press_ready();
    game.run_until(30.0, "the time limit is over", |game| {
        game.seats[0].built_at.is_some()
    });
    for question in [
        ClientPacket::RequestFreezeTime,
        ClientPacket::GameModeLoaded,
        ClientPacket::RequestToSpawn {
            streamer_mode: false,
        },
        ClientPacket::RequestAllPlayers,
    ] {
        game.seat(2).force(&question);
    }
    let answers = |game: &Game| -> Vec<HostPacket> {
        let sent = game.lobby.take_sent().into_iter();
        let told = sent.filter(|message| (message.from, message.to) == (1, 2));
        let packets = told.map(|message| HostPacket::decode(&message.bytes));
        packets.filter_map(Result::ok).collect()
    };
    game.lobby.take_sent();
    game.run(2.0);
    let is_answer = |packet: &HostPacket| {
        matches!(
            packet,
            HostPacket::GameModeTimer { .. }
                | HostPacket::Pieces { .. }
                | HostPacket::SpawnPlayer { player: 2, .. }
        )
    };
    assert!(!answers(&game).iter().any(is_answer));
    game.run_until(5.0, "the host sees the map", |game| {
        game.seats[0].built_at.is_none()
    });
    game.run(0.1);
    let answers: Vec<HostPacket> = answers(&game).into_iter().filter(is_answer).collect();
    assert_eq!(answers.len(), 3, "{answers:?}");
    game.assert_no_complaints();
}

/// Red Light Green Light at the moment when the light has turned red.
fn red_light(players: u64) -> Game {
    let mut game = Game::with_mode(players, ModeKind::RedLightGreenLight);
    game.start();
    game.play();
    game.run_until(10.0, "the light turns red", |game| {
        game.seats[0].round().facts().red_light
    });
    game
}

#[test]
fn the_statue_remembers_everybody_as_soon_as_it_has_turned() {
    let mut game = red_light(6);
    // The first turn takes a second. Then all of them move in the same moment.
    game.run(1.1);
    for id in 2..=5 {
        game.seat(id).walk(Vec3::X * 2.0);
    }
    // Looking up as steeply as possible, a turn moves the view only a little.
    let dizzy = game.seat(6);
    dizzy.view = (0.0, -85.0);
    game.run(2.0);
    let living = |game: &Game| game.seats[0].round().alive();
    assert_eq!(living(&game), 1, "only the host has stood still");
    game.assert_agreement();
}

#[test]
fn turning_while_looking_up_does_not_deceive_the_statue() {
    let mut game = Game::with_mode(3, ModeKind::RedLightGreenLight);
    game.start();
    game.play();
    for id in 2..=3 {
        game.seat(id).view = (0.0, -85.0);
    }
    game.run_until(10.0, "the light turns red", |game| {
        game.seats[0].round().facts().red_light
    });
    game.run(1.1);
    game.seat(3).view = (60.0, -85.0);
    game.run(1.0);
    assert!(game.seat(2).round().is_alive());
    assert!(!game.seat(3).round().is_alive());
}

#[test]
fn a_red_light_lasts_from_four_to_six_seconds() {
    let mut game = red_light(2);
    for _ in 0..5 {
        let begin = game.now;
        game.run_until(10.0, "the light turns green", |game| {
            !game.seats[0].round().facts().red_light
        });
        let seconds = game.now - begin;
        assert!((3.9..6.1).contains(&seconds), "{seconds} seconds");
        game.run_until(10.0, "the light turns red", |game| {
            game.seats[0].round().facts().red_light
        });
    }
}

#[test]
fn two_players_who_hit_each_other_are_both_out() {
    let mut game = Game::with_mode(4, ModeKind::DodgeBall);
    game.start();
    game.play();
    let side = |seat: &Seat| seat.body.expect("everybody is there").z > 0.0;
    let first = game.seats[1].id;
    let own_side = side(&game.seats[1]);
    let other = game.seats[2..].iter().find(|seat| side(seat) != own_side);
    let other = other.expect("two of four are on the other side").id;
    let pair = [(first, other), (other, first)];
    for (id, _) in pair {
        game.seat(id).body = Some(Vec3::new(id as f32, STANDING, 0.0));
    }
    game.run(1.0);
    for (id, _) in pair {
        let seat = game.seat(id);
        seat.client.interact(&mut seat.link, SNOW_PILE);
    }
    game.run(0.8);
    for (id, _) in pair {
        let seat = game.seat(id);
        let thrown = seat.client.use_item(&mut seat.link, Vec3::X);
        assert!(thrown.is_some(), "player {id} has a snowball");
    }
    game.run(0.2);
    for (id, target) in pair {
        let seat = game.seat(id);
        let object = seat.effects().find_map(|effect| match effect {
            Effect::ItemUsed { player, object, .. } if *player == id => Some(*object),
            _ => None,
        });
        let ball = HeldItem {
            item: SNOWBALL,
            object: object.expect("the snowball flies"),
            ammo: 1,
        };
        assert!(
            seat.client
                .hit(&mut seat.link, target, ball, Vec3::NEG_X, 0)
        );
    }
    game.run(0.2);
    for (id, _) in pair {
        assert!(!game.seat(id).round().is_alive(), "player {id}");
    }
    assert_eq!(game.seat(1).round().phase(), ModeState::Playing);
    game.assert_no_complaints();
}

#[test]
fn a_death_shortens_the_round_while_the_last_bomb_burns() {
    let mut game = Game::with_mode(5, ModeKind::BombTag);
    game.start();
    game.play();
    // Two bombs of 35 seconds with 3 seconds between them.
    game.run(40.0);
    let round = game.seats[0].round();
    assert_eq!(round.alive(), 4);
    let bomber = round.facts().marked.clone();
    assert_eq!(bomber.len(), 1);
    let left = round.seconds_left().expect("the round has an end");
    assert!((30.0..40.0).contains(&left), "{left} seconds left");
    let bystander = (2..=5).find(|id| {
        let is_alive = round.player(*id).is_some_and(|player| player.alive);
        is_alive && !bomber.contains(id)
    });
    let bystander = bystander.expect("two others are left");
    game.seat(bystander).body = Some(ABYSS);
    game.run(1.0);
    for seat in &game.seats {
        assert_eq!(seat.round().alive(), 3);
        let left = seat.round().seconds_left().expect("so it still has");
        assert!((3.5..5.0).contains(&left), "{left} seconds left");
    }
}

#[test]
fn only_players_who_take_part_count_for_the_places_of_a_race() {
    let mut game = Game::with_mode(5, ModeKind::Race);
    game.start();
    // Three of five would have to arrive, but two of four.
    game.seats.retain(|seat| seat.id != 5);
    game.lobby.leave(5);
    game.play();
    for id in 2..=3 {
        assert_eq!(game.seat(1).round().phase(), ModeState::Playing);
        game.seat(id).body = Some(Vec3::new(GOAL + 5.0, STANDING, 0.0));
        game.run(1.5);
    }
    assert_eq!(game.seat(1).round().phase(), ModeState::Ended);
    assert!(!game.seat(4).round().is_alive());
}

#[test]
fn a_tile_belongs_to_whoever_entered_it_last() {
    let mut game = Game::with_mode(3, ModeKind::TileDrive);
    game.start();
    // One tile for everybody.
    let place = |id: PlayerId| Vec3::new(5.0 * id as f32 + 1.0, STANDING, 1.0);
    for id in 1..=3 {
        game.seat(id).body = Some(place(id));
    }
    game.play();
    game.run(3.5);
    let tiles = |game: &Game| game.seats[1].round().facts().tiles.clone();
    assert!(tiles(&game).is_empty(), "nobody has entered anything yet");
    for (id, goal) in [(2, 1), (1, 2), (3, 1)] {
        game.seat(id).body = Some(place(goal));
        game.run(3.5);
        let team = game.seat(1).round().facts().teams[&id];
        let owners: Vec<i32> = tiles(&game).into_values().collect();
        assert!(owners.contains(&team), "{owners:?} without {team}");
    }
    let owned = tiles(&game);
    assert_eq!(owned.len(), 2);
    game.run(3.5);
    assert_eq!(tiles(&game), owned, "standing there changes nothing");
}

#[test]
fn the_lights_flash_once_between_twenty_and_forty_seconds() {
    let mut game = Game::with_mode(3, ModeKind::LightsOut);
    game.start();
    game.play();
    let begin = game.now;
    game.run(45.0);
    let when = |game: &mut Game, wanted: HostPacket| -> Vec<f64> {
        let heard = &game.seat(2).heard;
        let times = heard.iter().filter(|(_, packet)| *packet == wanted);
        times.map(|(time, _)| time - begin).collect()
    };
    let dark = when(&mut game, HostPacket::ToggleLights { on: false });
    assert_eq!(dark.len(), 1);
    assert!((9.8..10.2).contains(&dark[0]), "dark after {dark:?}");
    let flash = when(&mut game, HostPacket::StrobeLights);
    assert_eq!(flash.len(), 1);
    assert!((19.8..40.2).contains(&flash[0]), "flash after {flash:?}");
}

#[test]
fn damaged_and_misplaced_packets_change_nothing() {
    let mut game = Game::new(3, &HostSettings::default());
    game.enter_lobby();
    let mut random = Rng::with_seed(3);
    for _ in 0..3000 {
        let length = random.usize(0..40);
        let mut bytes: Vec<u8> = (0..length).map(|_| random.u8(..)).collect();
        // Half of them at least name a packet and their own length.
        if random.bool() && length >= 8 {
            bytes[..4].copy_from_slice(&(length as u32 - 4).to_le_bytes());
            let id = random.i32(0..40);
            // Those that ban are tested elsewhere.
            if [22, 24, 36].contains(&id) {
                continue;
            }
            bytes[4..8].copy_from_slice(&id.to_le_bytes());
        }
        let channel = random.u32(0..2);
        let seat = game.seat(3);
        for to in [1, 2] {
            seat.link.send(to, channel, Delivery::Unreliable, &bytes);
        }
        if random.u32(0..20) == 0 {
            game.frame();
        }
    }
    game.run(1.0);
    assert_eq!(game.seat(1).round().players().count(), 3);
    assert_eq!(game.seat(2).round().players().count(), 3);
}

/// It goes on until the next map, and players can still hurt it.
#[test]
fn the_crab_does_not_stop_with_the_round() {
    let mut game = Game::with_mode(3, ModeKind::CrabFight);
    game.start();
    game.play();
    game.run_until(300.0, "the time is over", |game| {
        let mut seats = game.seats.iter();
        seats.all(|seat| seat.round().phase() == ModeState::Ended)
    });
    let health = |game: &mut Game| -> Vec<f32> {
        let heard = game.seat(2).heard.drain(..);
        heard
            .filter_map(|(_, packet)| match packet {
                HostPacket::CrabHealth { health } => Some(health),
                _ => None,
            })
            .collect()
    };
    health(&mut game);
    game.run(3.0);
    assert_eq!(health(&mut game), [100.0; 3]);
    // Without a weapon there is nothing to check for the host.
    let hit = ClientPacket::DamageCrab {
        item: -1,
        object: -1,
    };
    game.seat(3).force(&hit);
    game.run(2.0);
    assert_eq!(health(&mut game), [98.0; 2]);
}

#[test]
fn practice_lets_the_dead_play_on() {
    let mut game = Game::with_host(|link| Host::practice(0.0, link, 17));
    game.join(2);
    game.run_until(20.0, "both are there", |game| {
        game.everybody_sees_everybody(PRACTICE)
    });
    let map = game.seat(2).client.session().map();
    assert_eq!(map, Some((17, PRACTICE)));
    game.seat(2).body = Some(ABYSS);
    let alive = |game: &Game| game.seats[1].round().is_alive();
    game.run_until(3.0, "the player dies", |game| !alive(game));
    let died = game.now;
    game.run_until(3.0, "the player comes back", alive);
    let away = game.now - died;
    assert!((1.9..2.2).contains(&away), "{away} seconds");
    game.host.change_map(5);
    game.run_until(20.0, "both have followed", |game| {
        game.everybody_sees_everybody(PRACTICE)
            && game
                .seats
                .iter()
                .all(|seat| seat.client.session().map() == Some((5, PRACTICE)))
    });
    game.assert_no_complaints();
}

/// Lets every player do something that fits the mode.
fn act(game: &mut Game, random: &mut Rng) {
    let seconds = FRAME as f32;
    for index in 0..game.seats.len() {
        let targets: Vec<(PlayerId, Vec3)> = game
            .seats
            .iter()
            .filter_map(|seat| Some((seat.id, seat.body?)))
            .collect();
        let seat = &mut game.seats[index];
        let (Some(round), Some(at)) = (seat.client.round(), seat.body) else {
            continue;
        };
        if !seat.client.can_act() {
            continue;
        }
        let kind = round.mode.kind;
        let facts = round.facts();
        let marked = |id: &PlayerId| facts.marked.contains(id);
        let nearest = targets
            .iter()
            .filter(|(id, _)| *id != seat.id && !(marked(id) && kind != ModeKind::HatKing))
            .min_by(|(_, a), (_, b)| a.distance(at).total_cmp(&b.distance(at)))
            .copied();
        let hunts = marked(&seat.id);
        let middle = match kind {
            ModeKind::KingOfTheHill => Vec3::X * GOAL,
            _ => Vec3::ZERO,
        };
        let turn = facts.turn.is_some_and(|(player, _)| player == seat.id);
        let red = facts.red_light;
        // Some reach the goal and some never move.
        let lazy = seat.id.is_multiple_of(3);
        let step = match (kind, nearest) {
            (ModeKind::RedLightGreenLight, _) if red || at.x > GOAL + 2.0 => Vec3::ZERO,
            (ModeKind::RedLightGreenLight | ModeKind::SteppingStones | ModeKind::Race, _) => {
                Vec3::X * if lazy || at.x > GOAL + 2.0 { 0.0 } else { 6.0 }
            }
            (_, Some((_, target))) if hunts => (target - at).clamp_length_max(8.0),
            _ => {
                let angle = random.f32() * std::f32::consts::TAU;
                let away = Vec3::new(angle.cos(), 0.0, angle.sin()) * 20.0;
                (away - (at - middle) * 0.5).with_y(0.0)
            }
        };
        seat.walk(step.with_y(0.0) * seconds);
        // Everybody has bad luck now and then.
        if random.u32(0..6000) == 0 {
            seat.body = Some(ABYSS);
            continue;
        }
        if turn && random.u32(0..50) == 0 {
            let button = random.i32(0..BUTTONS);
            seat.client.press_button(&mut seat.link, button);
        }
        attack(seat, nearest, at, random);
        if random.u32(0..100) == 0 {
            seat.client.interact(&mut seat.link, SNOW_PILE);
        }
        if random.u32(0..2000) == 0 {
            seat.client.hurt_by_world(&mut seat.link, 30);
        }
    }
}

fn attack(seat: &mut Seat, target: Option<(PlayerId, Vec3)>, at: Vec3, random: &mut Rng) {
    let Some((target, place)) = target else {
        return;
    };
    let near = place.distance(at) < 3.0;
    let to_target = (place - at).normalize_or_zero();
    let Some((held, kind)) = seat.client.ready_item() else {
        if near && seat.client.hands().held().is_none() && random.u32(0..25) == 0 {
            seat.client.punch(&mut seat.link, Some(target), to_target);
        }
        return;
    };
    match kind.slot {
        Slot::Melee if near => {
            seat.client.use_item(&mut seat.link, to_target);
            strike(seat, target, held, &kind, to_target);
        }
        Slot::Secondary if random.u32(0..25) == 0 => {
            strike(seat, target, held, &kind, to_target);
            seat.client.use_item(&mut seat.link, place);
        }
        Slot::Throwable if random.u32(0..25) == 0 => {
            seat.client.use_item(&mut seat.link, place);
        }
        _ => {}
    }
}

fn strike(seat: &mut Seat, target: PlayerId, held: HeldItem, kind: &Item, forward: Vec3) {
    let damage = seat.round().hit_damage(target, kind, 1.0, 1.0);
    if let Some(damage) = damage {
        seat.client
            .hit(&mut seat.link, target, held, -forward, damage);
    }
}

/// Every snowball of a player hits somebody.
fn land_snowballs(game: &mut Game, random: &mut Rng) {
    let players = game.seats.len() as u64;
    for seat in &mut game.seats {
        let thrown: Vec<i32> = seat
            .effects()
            .filter_map(|effect| match *effect {
                Effect::ItemUsed {
                    player,
                    item: SNOWBALL,
                    object,
                    ..
                } if player == seat.id => Some(object),
                _ => None,
            })
            .collect();
        for object in thrown {
            let target = random.u64(1..=players);
            if target != seat.id {
                let ball = HeldItem {
                    item: SNOWBALL,
                    object,
                    ammo: 1,
                };
                seat.client
                    .hit(&mut seat.link, target, ball, Vec3::NEG_X, 13);
            } else {
                seat.client.hit_crab(&mut seat.link, object);
            }
        }
    }
}

#[test]
fn every_mode_can_be_played_to_the_end() {
    for (number, mode) in MODES.iter().enumerate() {
        if mode.kind.is_free_play() {
            continue;
        }
        let mut random = Rng::with_seed(number as u64);
        let mut game = Game::with_mode(7, mode.kind);
        game.start();
        // Rounds follow each other until somebody wins or nobody is left.
        let end = game.now + 2000.0;
        let mut rounds = 1;
        let mut together = 0;
        while game.host.playing() {
            assert!(game.now < end, "{} goes on forever", mode.name);
            for seat in &mut game.seats {
                rounds += seat
                    .news
                    .iter()
                    .filter(|news| seat.id == 1 && matches!(news, News::LoadMap { .. }))
                    .count();
            }
            land_snowballs(&mut game, &mut random);
            for seat in &mut game.seats {
                seat.news.clear();
            }
            act(&mut game, &mut random);
            game.frame();
            let everywhere = game
                .seats
                .iter()
                .all(|seat| seat.client.session().stage() == Stage::InRound);
            together = if everywhere { together + 1 } else { 0 };
            if together > 50 {
                game.assert_agreement();
            }
        }
        println!("{}: {rounds} rounds, {:.0} seconds", mode.name, game.now);
        assert_eq!(game.host.take_complaints(), [], "{}", mode.name);
        game.run_until(20.0, "everybody is back in the lobby", |game| {
            game.everybody_sees_everybody(WAITING_ROOM)
        });
    }
}
