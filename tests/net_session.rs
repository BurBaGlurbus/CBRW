//! Runs a client session against a scripted host in an in-process lobby: joining, following
//! the host to the next map, and everything that must not work.

use bevy::math::Vec3;
use fps_controller::net::lobby::key;
use fps_controller::net::packet::{
    CHANNEL_FROM_HOST, CHANNEL_TO_HOST, ClientPacket, HostPacket, InboundToHost, LeaveReason,
    LoadingState, PeerPacket, PlayerId,
};
use fps_controller::net::session::{Event, Leaving, Session, Stage};
use fps_controller::net::transport::{Incoming, Link, MemoryLink, MemoryLobby, signed};
use fps_controller::net::wire::Blob;

const HOST: PlayerId = 1;
const ME: PlayerId = 2;
const FRIEND: PlayerId = 3;
const STRANGER: PlayerId = 99;
const FRAME: f64 = 0.05;

/// A lobby with a host who only does what the test says.
struct Scene {
    lobby: MemoryLobby,
    host: MemoryLink,
    friend: MemoryLink,
    link: MemoryLink,
    session: Session,
    now: f64,
}

impl Scene {
    fn new() -> Self {
        Self::with_settings(&[])
    }

    fn with_settings(settings: &[(&str, &str)]) -> Self {
        let lobby = MemoryLobby::recorded();
        for (key, value) in settings {
            lobby.set_data(key, value);
        }
        let host = lobby.join(HOST, "Host");
        let friend = lobby.join(FRIEND, "Friend");
        let link = lobby.join(ME, "Me");
        let session = Session::new(0.0, &link, false);
        Self {
            lobby,
            host,
            friend,
            link,
            session,
            now: 0.0,
        }
    }

    fn step(&mut self) -> Vec<Event> {
        self.now += FRAME;
        let incoming = self.link.receive();
        self.session.update(self.now, &mut self.link, &incoming)
    }

    fn run(&mut self, seconds: f64) -> Vec<Event> {
        let frames = (seconds / FRAME).round() as u32;
        (0..frames).flat_map(|_| self.step()).collect()
    }

    fn host_says(&mut self, packet: &HostPacket) {
        self.host
            .send(ME, CHANNEL_FROM_HOST, packet.delivery(), &packet.encode());
    }

    /// What this player has sent to somebody since the last call.
    fn sent_to(&self, player: PlayerId) -> Vec<InboundToHost> {
        self.lobby
            .take_sent()
            .into_iter()
            .filter(|message| message.from == ME && message.to == player)
            .map(|message| {
                assert_eq!(message.channel, CHANNEL_TO_HOST);
                InboundToHost::decode(&message.bytes).expect("own packets are readable")
            })
            .collect()
    }

    fn requests(&self) -> Vec<ClientPacket> {
        self.sent_to(HOST)
            .into_iter()
            .filter_map(|message| match message {
                InboundToHost::Client(packet) => Some(packet),
                InboundToHost::Peer(_) => None,
            })
            .collect()
    }

    /// The host announces a map and lets this player in as soon as they ask.
    fn load(&mut self, map: i32, mode: i32) {
        self.host_says(&HostPacket::LoadMap { map, mode });
        assert_eq!(self.step(), [Event::LoadMap { map, mode }]);
        self.session.map_loaded();
        self.run(1.0);
        self.host_says(&HostPacket::EnterGame);
        assert_eq!(self.run(1.5), [Event::EnterMap]);
        self.lobby.take_sent();
        self.session.scene_started(&mut self.link);
    }

    /// How often this player has sent a packet to the host since the last call.
    fn count(&self, wanted: &ClientPacket) -> usize {
        let requests = self.requests();
        requests.iter().filter(|packet| *packet == wanted).count()
    }

    /// Goes through the whole join sequence.
    fn join(&mut self) {
        self.step();
        self.load(6, 0);
        let spawn = spawn(ME);
        self.host_says(&spawn);
        assert_eq!(self.step(), [Event::Host(spawn)]);
        assert_eq!(self.session.stage(), Stage::InRound);
        self.lobby.take_sent();
    }
}

fn spawn(player: PlayerId) -> HostPacket {
    HostPacket::SpawnPlayer {
        player,
        position: Vec3::new(1.0, 2.0, 3.0),
        number: 1,
        streamer_mode: false,
        inventory: Blob(Vec::new()),
    }
}

#[test]
fn joining_follows_the_original_order() {
    let mut scene = Scene::new();
    assert_eq!(
        scene.step(),
        [
            Event::MemberJoined(HOST),
            Event::MemberJoined(FRIEND),
            Event::MemberJoined(ME),
        ]
    );
    assert_eq!(
        scene.sent_to(HOST),
        [InboundToHost::Peer(PeerPacket::HandShake)]
    );

    let dorm = HostPacket::LoadMap { map: 6, mode: 0 };
    scene.host_says(&dorm);
    assert_eq!(scene.step(), [Event::LoadMap { map: 6, mode: 0 }]);
    // The host repeats itself while the map loads.
    scene.host_says(&dorm);
    assert_eq!(scene.run(0.4), []);
    let cosmetics = ClientPacket::SerializedInventory {
        inventory: Blob(Vec::new()),
    };
    assert_eq!(
        scene.requests(),
        [cosmetics],
        "the menu is still fading out"
    );
    assert_eq!(scene.run(5.0), []);
    assert_eq!(scene.requests(), [ClientPacket::StartedLoading]);

    scene.session.map_loaded();
    scene.host_says(&HostPacket::LoadingState { state: 2 });
    assert_eq!(
        scene.step(),
        [Event::Waiting(LoadingState::WaitingForPlayers)]
    );
    scene.run(3.0);
    let requests = scene.requests();
    assert!((3..=4).contains(&requests.len()), "{requests:?}");
    assert!(
        requests
            .iter()
            .all(|packet| *packet == ClientPacket::RequestEnterGame)
    );

    scene.host_says(&HostPacket::EnterGame);
    assert_eq!(scene.run(1.0), [Event::EnterMap]);
    scene.lobby.take_sent();
    scene.session.scene_started(&mut scene.link);
    // The lobby has no freeze time to ask for.
    assert_eq!(
        scene.requests(),
        [
            ClientPacket::RequestToSpawn {
                streamer_mode: false
            },
            ClientPacket::RequestAllPlayers,
            ClientPacket::VoiceEnabled { enabled: true },
        ]
    );
}

#[test]
fn a_round_starts_with_a_question_for_the_time() {
    let mut scene = Scene::new();
    scene.join();
    scene.load(14, 4);
    assert_eq!(
        scene.requests()[..3],
        [
            ClientPacket::RequestFreezeTime,
            ClientPacket::GameModeLoaded,
            ClientPacket::RequestToSpawn {
                streamer_mode: false
            },
        ]
    );
}

#[test]
fn a_host_gets_the_cosmetics_whenever_it_asks() {
    let mut scene = Scene::new();
    scene.join();
    for _ in 0..2 {
        scene.host_says(&HostPacket::RequestCosmetics);
        assert_eq!(scene.step(), []);
        assert!(matches!(
            scene.requests()[..],
            [ClientPacket::SerializedInventory { .. }]
        ));
    }
}

#[test]
fn the_host_hears_when_the_clothes_have_changed() {
    let mut scene = Scene::new();
    scene.join();
    scene.run(3.0);
    let told = |scene: &Scene| {
        let requests = scene.requests().into_iter();
        let lists = requests.filter_map(|packet| match packet {
            ClientPacket::SerializedInventory { inventory } => Some(inventory.0),
            _ => None,
        });
        lists.collect::<Vec<_>>()
    };
    assert_eq!(told(&scene), [] as [Vec<u8>; 0]);
    // Steam needs a moment to sign a list.
    let clothes = [(200, "color:red"), (600, "")];
    scene.lobby.dress(ME, &clothes);
    scene.run(3.0);
    assert_eq!(told(&scene), [signed(ME, &clothes)]);
    scene.host_says(&HostPacket::RequestCosmetics);
    scene.run(3.0);
    assert_eq!(told(&scene), [signed(ME, &clothes)]);
}

#[test]
fn a_silent_host_is_asked_for_the_map_again() {
    let mut scene = Scene::new();
    scene.run(9.5);
    assert_eq!(scene.count(&ClientPacket::RequestLoadMap), 3);
    // One that names a map of its own has heard the question.
    scene.host_says(&HostPacket::LoadMap { map: 62, mode: 4 });
    assert_eq!(scene.run(44.0), []);
    assert_eq!(scene.session.stage(), Stage::WaitingForMap);
    // Each of the fifteen can be late by a frame.
    assert_eq!(scene.run(5.0), [Event::Left(Leaving::NoAnswer)]);
    assert_eq!(scene.count(&ClientPacket::RequestLoadMap), 15);
    assert_eq!(scene.run(20.0), []);
}

#[test]
fn spawning_is_requested_until_it_happens() {
    let mut scene = Scene::new();
    scene.join();
    scene.load(1, 4);
    let spawn_requests = |scene: &Scene| {
        let requests = scene.requests();
        let wanted = |p: &&ClientPacket| matches!(p, ClientPacket::RequestToSpawn { .. });
        requests.iter().filter(wanted).count()
    };
    assert_eq!(spawn_requests(&scene), 1);
    scene.run(10.5);
    assert_eq!(spawn_requests(&scene), 2, "every five seconds");
    let watch = HostPacket::SpawnSpectator { player: ME };
    scene.host_says(&watch);
    assert_eq!(scene.step(), [Event::Host(watch)]);
    scene.run(20.0);
    assert_eq!(spawn_requests(&scene), 0, "watching is enough");
}

#[test]
fn the_next_map_can_start_at_any_time() {
    let mut scene = Scene::new();
    scene.join();
    let next = HostPacket::LoadMap { map: 14, mode: 2 };
    scene.host_says(&next);
    assert_eq!(scene.step(), [Event::LoadMap { map: 14, mode: 2 }]);
    // The host changes its mind while the first map loads.
    scene.host_says(&HostPacket::LoadMap { map: 3, mode: 2 });
    assert_eq!(scene.step(), [Event::LoadMap { map: 3, mode: 2 }]);
    scene.session.map_loaded();
    // It repeats itself while this player waits, which the original ignores as well.
    scene.host_says(&HostPacket::LoadMap { map: 3, mode: 2 });
    assert_eq!(scene.step(), []);
    assert_eq!(scene.session.stage(), Stage::WaitingToEnter);
    // The same map with another mode is another round.
    scene.host_says(&HostPacket::LoadMap { map: 3, mode: 4 });
    assert_eq!(scene.step(), [Event::LoadMap { map: 3, mode: 4 }]);
    assert_eq!(scene.session.stage(), Stage::Loading);
}

#[test]
fn a_map_that_does_not_exist_changes_nothing() {
    let mut scene = Scene::new();
    scene.join();
    for (map, mode) in [(62, 4), (-1, 4), (14, 19), (14, -1), (i32::MAX, i32::MIN)] {
        scene.host_says(&HostPacket::LoadMap { map, mode });
        assert_eq!(scene.step(), []);
        assert_eq!(scene.session.stage(), Stage::InRound);
        assert_eq!(scene.session.map(), Some((6, 0)));
    }
}

#[test]
fn a_map_that_loads_at_once_still_waits_for_the_fade() {
    let mut scene = Scene::new();
    scene.join();
    scene.host_says(&HostPacket::LoadMap { map: 14, mode: 2 });
    scene.step();
    scene.session.map_loaded();
    // Meant for the map before.
    scene.host_says(&HostPacket::EnterGame);
    assert_eq!(scene.run(0.4), []);
    assert_eq!(scene.requests(), []);
    assert_eq!(scene.run(0.2), []);
    assert_eq!(
        scene.requests(),
        [ClientPacket::StartedLoading, ClientPacket::RequestEnterGame]
    );
}

#[test]
fn a_slow_computer_enters_without_asking_once_the_door_is_open() {
    let mut scene = Scene::new();
    scene.join();
    scene.host_says(&HostPacket::LoadMap { map: 14, mode: 2 });
    scene.run(10.0);
    scene.host_says(&HostPacket::EnterGame);
    assert_eq!(scene.run(5.0), []);
    scene.session.map_loaded();
    assert_eq!(scene.step(), [Event::EnterMap]);
    assert_eq!(scene.requests(), [ClientPacket::StartedLoading]);
}

/// The host answers every question from now on as if the player had come too late, but it
/// needs a moment itself until its own map stands.
#[test]
fn whoever_is_ready_just_after_the_door_opened_waits_for_the_host() {
    let mut scene = Scene::new();
    scene.join();
    scene.host_says(&HostPacket::LoadMap { map: 14, mode: 2 });
    scene.run(10.0);
    scene.host_says(&HostPacket::EnterGame);
    scene.run(0.5);
    scene.session.map_loaded();
    assert_eq!(scene.run(1.0), []);
    assert_eq!(scene.run(1.5), [Event::EnterMap]);
    assert_eq!(scene.requests(), [ClientPacket::StartedLoading]);
}

/// A host that has banned somebody does not say so, but never answers.
#[test]
fn a_host_that_never_answers_is_given_up() {
    let mut scene = Scene::new();
    scene.step();
    scene.host_says(&HostPacket::LoadMap { map: 14, mode: 2 });
    scene.step();
    scene.session.map_loaded();
    // One that says that it loads itself can take as long as it wants.
    for _ in 0..40 {
        scene.host_says(&HostPacket::LoadingState { state: 1 });
        scene.run(1.0);
    }
    assert_eq!(scene.session.stage(), Stage::WaitingToEnter);
    scene.lobby.take_sent();
    assert_eq!(scene.run(20.0), [Event::Left(Leaving::NoAnswer)]);
    let asked = scene.count(&ClientPacket::RequestEnterGame);
    assert!((14..=15).contains(&asked), "{asked}");
    assert_eq!(scene.run(20.0), []);
}

#[test]
fn the_win_screen_lasts_until_the_host_goes_on() {
    let mut scene = Scene::new();
    scene.join();
    let winner = HostPacket::ShowWinner {
        winner: FRIEND,
        prize: 2_000_000,
    };
    scene.host_says(&winner);
    scene.host_says(&spawn(FRIEND));
    assert_eq!(scene.step(), [Event::Host(winner)]);
    assert_eq!(scene.session.stage(), Stage::WinScreen);
    scene.lobby.take_sent();
    assert_eq!(scene.run(20.0), []);
    assert_eq!(scene.requests(), [], "no ping without a round");
    // The chat is there, too.
    let line = HostPacket::ChatMessage {
        sender: FRIEND,
        name: "Friend".into(),
        text: "gg".into(),
    };
    scene.host_says(&line);
    assert_eq!(scene.step(), [Event::Host(line)]);
    let answer = ClientPacket::ChatMessage { text: "gg".into() };
    assert!(scene.session.send(&mut scene.link, &answer));
    assert_eq!(scene.requests(), [answer]);
    scene.load(6, 0);
    assert_eq!(scene.session.stage(), Stage::InRound);
}

/// Everybody else can be in the map already when somebody wins, also a player whose
/// computer still loads it.
#[test]
fn the_win_screen_replaces_the_loading_screen() {
    let mut scene = Scene::new();
    scene.join();
    scene.host_says(&HostPacket::LoadMap { map: 14, mode: 2 });
    scene.step();
    let winner = HostPacket::ShowWinner {
        winner: FRIEND,
        prize: 1_000_000,
    };
    scene.host_says(&winner);
    assert_eq!(scene.step(), [Event::Host(winner)]);
    assert_eq!(scene.session.stage(), Stage::WinScreen);
    scene.session.map_loaded();
    assert_eq!(scene.run(3.0), []);
    assert_eq!(scene.requests(), [], "nobody waits for that map any more");
}

#[test]
fn the_old_round_goes_on_until_the_screen_is_dark() {
    let mut scene = Scene::new();
    scene.join();
    scene.host_says(&HostPacket::LoadMap { map: 14, mode: 2 });
    scene.step();
    scene.host_says(&spawn(FRIEND));
    scene.host_says(&HostPacket::EnterGame);
    assert_eq!(scene.step(), [Event::Host(spawn(FRIEND))]);
    assert_eq!(scene.session.stage(), Stage::Loading);
    assert!(scene.session.world_runs());
    // But a death there would count for the round that begins.
    let died = ClientPacket::PlayerDied {
        killer: 1,
        direction: Vec3::Y,
    };
    assert!(!scene.session.send(&mut scene.link, &died));
    scene.run(0.5);
    assert!(!scene.session.world_runs());
    scene.host_says(&spawn(FRIEND));
    assert_eq!(scene.step(), []);
}

#[test]
fn movement_comes_from_the_players_themselves() {
    let mut scene = Scene::new();
    scene.join();
    let position = Vec3::new(4.0, 5.0, 6.0);
    let packet = PeerPacket::PlayerPosition { position };
    scene
        .friend
        .send(ME, CHANNEL_TO_HOST, packet.delivery(), &packet.encode());
    assert_eq!(
        scene.step(),
        [Event::Moved {
            player: FRIEND,
            position
        }]
    );
    // Only the host may speak for others.
    let forged = HostPacket::PlayerPosition {
        player: HOST,
        position,
    };
    scene
        .friend
        .send(ME, CHANNEL_FROM_HOST, forged.delivery(), &forged.encode());
    assert_eq!(scene.step(), []);
}

#[test]
fn a_host_that_passes_movement_on_is_the_only_contact() {
    let mut scene = Scene::with_settings(&[(key::MOVEMENT_RELAY, "1.0.0")]);
    scene.join();
    scene.run(30.0);
    assert!(scene.session.relayed());
    let sent = scene.lobby.take_sent();
    assert!(sent.iter().all(|message| message.to == HOST));
    let position = Vec3::new(4.0, 5.0, 6.0);
    let direct = PeerPacket::PlayerPosition { position };
    let message = direct.encode();
    scene
        .friend
        .send(ME, CHANNEL_TO_HOST, direct.delivery(), &message);
    assert_eq!(scene.step(), []);
    scene.host_says(&HostPacket::PlayerPosition {
        player: FRIEND,
        position,
    });
    let moved = |player| [Event::Moved { player, position }];
    assert_eq!(scene.step(), moved(FRIEND));
    // The host only passes on what others send. Its own movement comes as in any lobby.
    scene
        .host
        .send(ME, CHANNEL_TO_HOST, direct.delivery(), &message);
    assert_eq!(scene.step(), moved(HOST));
}

#[test]
fn other_players_are_contacted_after_the_host() {
    let mut scene = Scene::new();
    scene.step();
    assert_eq!(scene.sent_to(FRIEND), []);
    scene.host_says(&HostPacket::LoadMap { map: 6, mode: 0 });
    scene.step();
    assert_eq!(
        scene.sent_to(FRIEND),
        [InboundToHost::Peer(PeerPacket::HandShake)]
    );
}

#[test]
fn a_broken_connection_is_opened_again() {
    let mut scene = Scene::new();
    scene.join();
    scene.lobby.block(ME, FRIEND, true);
    scene.run(21.0);
    let hello = InboundToHost::Peer(PeerPacket::HandShake);
    assert_eq!(scene.sent_to(FRIEND), [hello.clone(), hello]);
    scene.lobby.block(ME, FRIEND, false);
    scene.run(21.0);
    assert_eq!(scene.sent_to(FRIEND), []);
}

#[test]
fn messages_from_outside_and_damaged_ones_change_nothing() {
    let mut scene = Scene::new();
    scene.join();
    let closed = HostPacket::LobbyClosed { reason: 2 }.encode();
    let forged = [
        (STRANGER, CHANNEL_FROM_HOST, closed.clone()),
        (FRIEND, CHANNEL_FROM_HOST, closed.clone()),
        (HOST, CHANNEL_TO_HOST, closed.clone()),
        (HOST, 7, closed.clone()),
        (HOST, CHANNEL_FROM_HOST, closed[..9].to_vec()),
        (HOST, CHANNEL_FROM_HOST, Vec::new()),
        (
            STRANGER,
            CHANNEL_TO_HOST,
            PeerPacket::PlayerPosition {
                position: Vec3::ONE,
            }
            .encode(),
        ),
    ];
    for (from, channel, bytes) in forged {
        scene.lobby.inject(
            ME,
            Incoming {
                from,
                channel,
                bytes,
            },
        );
    }
    assert_eq!(scene.step(), []);
    assert_eq!(scene.session.stage(), Stage::InRound);
}

#[test]
fn being_kicked_ends_the_session() {
    let mut scene = Scene::new();
    scene.join();
    scene.host_says(&HostPacket::LobbyClosed { reason: 1 });
    scene.host_says(&spawn(FRIEND));
    assert_eq!(
        scene.step(),
        [Event::Left(Leaving::Told(LeaveReason::Kicked))]
    );
    assert_eq!(scene.run(30.0), []);
    assert!(scene.lobby.take_sent().iter().all(|m| m.from != ME));
}

#[test]
fn the_lobby_ends_with_its_host() {
    let mut scene = Scene::new();
    scene.join();
    scene.lobby.leave(FRIEND);
    assert_eq!(scene.step(), [Event::MemberLeft(FRIEND)]);
    // Steam makes somebody else the owner, but that player hosts no game.
    scene.lobby.leave(HOST);
    assert_eq!(
        scene.step(),
        [Event::MemberLeft(HOST), Event::Left(Leaving::HostLeft)]
    );
}

#[test]
fn a_lobby_without_its_host_is_over_from_the_start() {
    let mut scene = Scene::new();
    // Between entering the lobby and the first look at its members.
    scene.lobby.leave(HOST);
    assert_eq!(scene.step(), [Event::Left(Leaving::HostLeft)]);
}

#[test]
fn whoever_goes_and_returns_at_once_is_somebody_new() {
    let mut scene = Scene::new();
    scene.join();
    scene.lobby.leave(FRIEND);
    scene.friend = scene.lobby.join(FRIEND, "Friend");
    assert_eq!(
        scene.step(),
        [Event::MemberLeft(FRIEND), Event::MemberJoined(FRIEND)]
    );
    let hello = InboundToHost::Peer(PeerPacket::HandShake);
    assert_eq!(scene.sent_to(FRIEND), [hello]);
    assert_eq!(scene.step(), []);
    // A host who does that has lost its game.
    scene.lobby.leave(HOST);
    scene.host = scene.lobby.join(HOST, "Host");
    let left = Event::Left(Leaving::HostLeft);
    assert_eq!(scene.step(), [Event::MemberLeft(HOST), left]);
}

/// Steam forgets somebody whose connection was away for too long.
#[test]
fn a_player_whom_steam_no_longer_counts_has_left() {
    let mut scene = Scene::new();
    scene.join();
    scene.lobby.leave(ME);
    assert_eq!(scene.step(), [Event::Left(Leaving::LostLobby)]);
    assert_eq!(scene.run(5.0), []);
}

#[test]
fn the_platforms_are_asked_for_until_the_host_tells_them() {
    let mut scene = Scene::new();
    scene.join();
    scene.load(14, 8);
    let question = ClientPacket::GameModeLoaded;
    assert_eq!(scene.count(&question), 1);
    scene.run(10.5);
    assert_eq!(scene.count(&question), 2, "every five seconds");
    let platforms = HostPacket::Pieces { count: 12 };
    scene.host_says(&platforms);
    assert_eq!(scene.step(), [Event::Host(platforms)]);
    scene.run(20.0);
    assert_eq!(scene.count(&question), 0, "another answer would undo falls");
    // No other mode has an answer to wait for.
    scene.load(14, 4);
    assert_eq!(scene.count(&question), 1);
    scene.run(20.0);
    assert_eq!(scene.count(&question), 0);
}

#[test]
fn nobody_hears_of_things_that_steam_has_not_given() {
    let mut scene = Scene::new();
    scene.join();
    let gift = ClientPacket::ReceivedDrop {
        item_definition: 100,
        attributes: Vec::new(),
    };
    let crate_ = ClientPacket::SerializedDrop {
        drop: Blob(vec![1, 2, 3]),
    };
    for packet in [gift, crate_] {
        assert!(!scene.session.send(&mut scene.link, &packet), "{packet:?}");
    }
    assert_eq!(scene.requests(), []);
}

#[test]
fn packets_that_get_a_player_banned_are_never_sent() {
    let mut scene = Scene::new();
    scene.join();
    let direction = Vec3::X;
    let damage = |target, item| ClientPacket::DamagePlayer {
        target,
        damage: 10,
        direction,
        item,
        object: -1,
    };
    let refused = [
        ClientPacket::UseItem { item: 0, direction },
        ClientPacket::UseItem { item: 3, direction },
        ClientPacket::UseItem {
            item: -1,
            direction,
        },
        damage(FRIEND, 0),
        damage(FRIEND, 3),
        damage(FRIEND, -1),
        damage(ME, -3),
    ];
    for packet in refused {
        assert!(!scene.session.send(&mut scene.link, &packet), "{packet:?}");
    }
    assert_eq!(scene.requests(), []);
    for packet in [
        ClientPacket::UseItem { item: 4, direction },
        damage(FRIEND, 4),
        damage(ME, -2),
        damage(ME, -1),
    ] {
        assert!(scene.session.send(&mut scene.link, &packet), "{packet:?}");
        assert_eq!(scene.requests(), [packet]);
    }
}

#[test]
fn the_ping_is_measured_and_reported() {
    let mut scene = Scene::new();
    scene.join();
    // A ping from the last frame of joining would be answered a frame late.
    scene.host.receive();
    for _ in 0..200 {
        scene.step();
        for message in scene.host.receive() {
            if let Ok(InboundToHost::Client(ClientPacket::Ping { stamp })) =
                InboundToHost::decode(&message.bytes)
            {
                // Two frames pass before the answer is read.
                scene.step();
                scene.host_says(&HostPacket::Ping { stamp });
            }
        }
    }
    let ping = scene.session.ping();
    assert!((95..=105).contains(&ping), "{ping}");
    // Garbage from the host does not count.
    for stamp in ["", "tomorrow", "-1e300", "1e300", "NaN"] {
        scene.host_says(&HostPacket::Ping {
            stamp: stamp.into(),
        });
    }
    scene.step();
    assert_eq!(scene.session.ping(), ping);
    scene.lobby.take_sent();
    scene.run(2.5);
    let requests = scene.requests();
    assert!(
        requests.contains(&ClientPacket::ClientPing { milliseconds: ping }),
        "{requests:?}"
    );
}
