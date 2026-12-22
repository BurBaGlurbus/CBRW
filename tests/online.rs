//! The network layer connected to the real controller and physics, without a window: one
//! player in a Bevy world, the others as plain clients in the same process.

use avian3d::prelude::*;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use fps_controller::controller::*;
use fps_controller::net::client::{Client, News, OwnBody};
use fps_controller::net::convert::vector;
use fps_controller::net::host::HostSettings;
use fps_controller::net::items::{BAT, SNOWBALL};
use fps_controller::net::movement::OwnMovement;
use fps_controller::net::packet::{ModeState, PlayerId};
use fps_controller::net::round::{Effect, FULL_HEALTH, Round};
use fps_controller::net::tables::{MODES, ModeKind};
use fps_controller::net::transport::{Link, MemoryLink, MemoryLobby};
use fps_controller::online::combat::{CombatCue, Snowball};
use fps_controller::online::map::{MapFacts, SpawnZone, Thing, ThingKind, Viewpoint};
use fps_controller::online::others::OtherPlayer;
use fps_controller::online::own::Absent;
use fps_controller::online::things::DroppedItem;
use fps_controller::online::view::View;
use fps_controller::online::{Online, OnlineNews, OnlinePlugin};
use std::time::Duration;

const FRAME: f64 = 0.01;
const ME: PlayerId = 1000;
const FRIEND: PlayerId = 2000;
const STRANGER: PlayerId = 3000;
/// Distance from the ground to a standing player's position.
const STANDING: f32 = 1.9;
const READY_BUTTON: i32 = 4;
const PILE: i32 = 0;
const PLAIN_MAP: i32 = 0;

/// A player without a world, on another computer.
struct Bot {
    id: PlayerId,
    link: MemoryLink,
    client: Client,
    body: Option<OwnMovement>,
    news: Vec<News>,
}

impl Bot {
    fn new(lobby: &MemoryLobby, id: PlayerId, now: f64) -> Self {
        let link = lobby.join(id, &format!("Player {id}"));
        let client = Client::new(now, &link, false);
        Self {
            id,
            link,
            client,
            body: None,
            news: Vec::new(),
        }
    }

    fn round(&self) -> &Round {
        self.client.round().expect("the bot is in a round")
    }

    fn update(&mut self, now: f64) {
        let incoming = self.link.receive();
        let own = self.body.map(|movement| OwnBody {
            movement,
            crouching: false,
        });
        let news = self.client.update(now, &mut self.link, &incoming, own);
        self.client.fixed_step(FRAME as f32);
        for item in news {
            match item {
                News::LoadMap { .. } => {
                    self.body = None;
                    self.client.scene_ended();
                    self.client.map_loaded();
                }
                News::EnterMap => {
                    self.client.scene_started(&mut self.link);
                }
                News::Round(Effect::Spawned { position }) => self.stand(position),
                News::Round(Effect::Respawned { player, position }) if player == self.id => {
                    self.stand(position);
                }
                News::Round(Effect::Died { player, .. }) if player == self.id => self.body = None,
                _ => {}
            }
            self.news.push(item);
        }
    }

    /// How this player was pushed until now, in Bevy's axes.
    fn pushes(&self) -> Vec<Vec3> {
        self.news
            .iter()
            .filter_map(|news| match news {
                News::Round(Effect::Pushed { velocity }) => Some(vector(*velocity)),
                _ => None,
            })
            .collect()
    }

    /// Falls to the flat ground at once.
    fn stand(&mut self, position: Vec3) {
        self.body = Some(OwnMovement {
            position: position.with_y(STANDING),
            yaw: 0.0,
            pitch: 0.0,
        });
    }

    fn go_to(&mut self, position: Vec3) {
        if let Some(body) = &mut self.body {
            body.position = position;
        }
    }

    fn act<T>(&mut self, action: impl FnOnce(&mut Client, &mut dyn Link) -> T) -> T {
        action(&mut self.client, &mut self.link)
    }
}

struct Game {
    app: App,
    lobby: MemoryLobby,
    bots: Vec<Bot>,
    now: f64,
}

/// Everything that this player's attacks have shown.
#[derive(Resource, Default)]
struct Cues(Vec<CombatCue>);

fn collect_cues(mut cues: MessageReader<CombatCue>, mut all: ResMut<Cues>) {
    all.0.extend(cues.read().copied());
}

/// Builds the same flat map whenever the lobby asks for one.
fn build_map(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    mut online: ResMut<Online>,
    old: Query<Entity, Or<(With<FpsController>, With<FpsCamera>)>>,
) {
    for OnlineNews(item) in news.read() {
        match item {
            News::LoadMap { .. } => online.map_loaded(),
            News::EnterMap => {
                for entity in &old {
                    commands.entity(entity).despawn();
                }
                online.scene_ended();
                let player = commands
                    .spawn(player_bundle(
                        FpsTuning::default(),
                        Vec3::new(0.0, 30.0, 0.0),
                    ))
                    .id();
                commands.spawn((Transform::default(), FpsCamera::new(player)));
                online.scene_built();
            }
            _ => {}
        }
    }
}

fn facts() -> MapFacts {
    MapFacts {
        spawn_zones: vec![SpawnZone {
            center: Vec3::new(0.0, 20.0, 0.0),
            size: Vec2::splat(30.0),
        }],
        kill_height: Some(-20.0),
        objects: vec![
            Thing {
                id: READY_BUTTON,
                kind: ThingKind::ReadyButton,
                position: Vec3::new(5.0, 1.0, 5.0),
            },
            Thing {
                id: PILE,
                kind: ThingKind::SnowPile,
                position: Vec3::new(0.0, 0.0, -30.0),
            },
        ],
        overview: Some(Viewpoint {
            position: Vec3::new(0.0, 90.0, 0.0),
            rotation: Quat::IDENTITY,
        }),
        ..default()
    }
}

impl Game {
    /// The player opens a lobby that only plays one mode, and the bots join it.
    fn new(mode: ModeKind, bots: &[PlayerId]) -> Self {
        let mut settings = HostSettings::default();
        for (allowed, table) in settings.modes.iter_mut().zip(MODES) {
            *allowed = table.kind == mode;
        }
        Self::start(bots, |link| Online::open(0.0, link, &settings, false))
    }

    fn practice(bots: &[PlayerId]) -> Self {
        Self::start(bots, |link| Online::practice(0.0, link, PLAIN_MAP, false))
    }

    fn start(bots: &[PlayerId], open: impl FnOnce(Box<dyn Link>) -> Online) -> Self {
        let lobby = MemoryLobby::new();
        let online = open(Box::new(lobby.join(ME, "Me")));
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
        .init_resource::<bevy::input::mouse::AccumulatedMouseMotion>()
        .insert_resource(Gravity(Vec3::NEG_Y * 9.81))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            FRAME,
        )))
        .insert_resource(facts())
        .insert_resource(online)
        .init_resource::<Cues>()
        .add_systems(Update, build_map.run_if(resource_exists::<Online>))
        .add_systems(Last, collect_cues);
        app.world_mut().spawn((
            Transform::from_xyz(0.0, -0.5, 0.0),
            RigidBody::Static,
            Collider::cuboid(400.0, 1.0, 400.0),
        ));
        app.finish();
        app.cleanup();
        let mut game = Self {
            app,
            lobby,
            bots: Vec::new(),
            now: 0.0,
        };
        game.run(0.1);
        for &bot in bots {
            let bot = Bot::new(&game.lobby, bot, game.now);
            game.bots.push(bot);
        }
        game
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as usize {
            self.frame();
        }
    }

    fn frame(&mut self) {
        self.app.update();
        self.now += FRAME;
        for bot in &mut self.bots {
            bot.update(self.now);
        }
        self.lobby.take_sent();
        let world = self.app.world_mut();
        world.resource_mut::<ButtonInput<KeyCode>>().clear();
        world.resource_mut::<ButtonInput<MouseButton>>().clear();
    }

    fn run_until(&mut self, what: &str, limit: f64, done: impl Fn(&mut Self) -> bool) {
        for _ in 0..(limit / FRAME) as usize {
            if done(self) {
                return;
            }
            self.frame();
        }
        panic!("{what} did not happen within {limit} s");
    }

    fn online(&self) -> &Online {
        self.app.world().resource::<Online>()
    }

    fn round(&self) -> &Round {
        self.online().round().expect("this player is in a round")
    }

    fn view(&self) -> &View {
        self.app.world().resource::<View>()
    }

    /// This player's body.
    fn own(&mut self) -> Entity {
        let world = self.app.world_mut();
        world
            .query_filtered::<Entity, With<FpsController>>()
            .single(world)
            .expect("one player")
    }

    fn get<C: Component + Clone>(&mut self) -> C {
        let own = self.own();
        self.app.world().get::<C>(own).expect("a component").clone()
    }

    fn set<C: Component<Mutability = bevy::ecs::component::Mutable>>(&mut self, value: C) {
        let own = self.own();
        *self.app.world_mut().get_mut::<C>(own).expect("a component") = value;
    }

    fn position(&mut self) -> Vec3 {
        self.get::<Position>().0
    }

    /// Whether this player has a body in the world.
    fn present(&mut self) -> bool {
        let world = self.app.world_mut();
        !world
            .query_filtered::<(), (With<FpsController>, Without<Absent>)>()
            .query(world)
            .is_empty()
    }

    fn camera(&mut self) -> Transform {
        let world = self.app.world_mut();
        *world
            .query_filtered::<&Transform, With<FpsCamera>>()
            .single(world)
            .expect("one camera")
    }

    fn other(&mut self, id: PlayerId) -> Option<Entity> {
        let world = self.app.world_mut();
        world
            .query::<(Entity, &OtherPlayer)>()
            .iter(world)
            .find(|(_, other)| other.0 == id)
            .map(|(entity, _)| entity)
    }

    fn press(&mut self, key: KeyCode) {
        let world = self.app.world_mut();
        world.resource_mut::<ButtonInput<KeyCode>>().press(key);
    }

    fn release(&mut self, key: KeyCode) {
        let world = self.app.world_mut();
        world.resource_mut::<ButtonInput<KeyCode>>().release(key);
    }

    /// Presses something for one frame.
    fn click(&mut self, button: MouseButton) {
        let world = self.app.world_mut();
        world
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(button);
        self.frame();
        let world = self.app.world_mut();
        world
            .resource_mut::<ButtonInput<MouseButton>>()
            .release(button);
    }

    fn tap(&mut self, key: KeyCode) {
        self.press(key);
        self.frame();
        self.release(key);
    }

    /// Stands on the ground and looks along Bevy's -z.
    fn stand_at(&mut self, x: f32, z: f32) {
        self.set(Position(Vec3::new(x, STANDING, z)));
        self.set(LinearVelocity::ZERO);
        self.set(FpsLook::default());
        self.run(0.3);
    }

    fn cues(&self) -> &[CombatCue] {
        &self.app.world().resource::<Cues>().0
    }

    fn count<C: Component>(&mut self) -> usize {
        let world = self.app.world_mut();
        world.query::<&C>().iter(world).count()
    }

    /// The first round of a mode has begun.
    fn play(mode: ModeKind, bots: &[PlayerId]) -> Self {
        let mut game = Self::new(mode, bots);
        game.start_round();
        game.run_until("the round", 15.0, |game| {
            game.round().phase() == ModeState::Playing
        });
        game
    }

    fn wait_for_everybody(&mut self) {
        self.run_until("everybody's arrival", 20.0, |game| {
            game.online().round().is_some()
                && game.present()
                && game.bots.iter().all(|bot| {
                    bot.client.round().is_some_and(Round::is_alive)
                        && bot.round().player(ME).is_some()
                })
        });
    }

    /// Everybody presses the button in the lobby and gets into the first round.
    fn start_round(&mut self) {
        self.wait_for_everybody();
        self.run(1.5);
        self.app
            .world_mut()
            .resource_mut::<Online>()
            .act(|client, link| client.interact(link, READY_BUTTON));
        for bot in &mut self.bots {
            bot.act(|client, link| client.interact(link, READY_BUTTON));
        }
        self.run_until("the first round", 20.0, |game| {
            game.online()
                .round()
                .is_some_and(|round| round.mode.kind != ModeKind::Waiting)
        });
        self.wait_for_everybody();
    }
}

#[test]
fn a_player_falls_into_the_lobby_and_everybody_sees_the_walk() {
    let mut game = Game::practice(&[FRIEND]);
    assert!(!game.present(), "nobody has a body before the host says so");
    game.run_until("this player's arrival", 5.0, Game::present);
    // The host's first own body appears 1.5 m above the ground, a little in the floor.
    let start = game.position();
    assert!((1.4..=2.0).contains(&start.y), "{start}");
    game.wait_for_everybody();
    game.run(1.5);
    let landed = game.position();
    assert!((landed.y - STANDING).abs() < 0.05, "{landed}");
    assert!(game.get::<Transform>().translation.distance(landed) < 0.05);

    // The view starts along the packets' +z, which is Bevy's -z.
    game.press(KeyCode::KeyW);
    game.run(2.0);
    game.release(KeyCode::KeyW);
    game.run(1.0);
    let walked = game.position();
    assert!(walked.z < landed.z - 8.0, "{landed} -> {walked}");
    let seen = game.bots[0]
        .round()
        .player(ME)
        .expect("a body")
        .body
        .clone();
    assert!(vector(seen.position).distance(walked) < 0.05);
}

#[test]
fn other_players_have_solid_bodies() {
    let mut game = Game::practice(&[FRIEND, STRANGER]);
    game.wait_for_everybody();
    game.run(2.0);
    let friend = game.other(FRIEND).expect("a body for the friend");
    assert!(game.other(ME).is_none(), "the own body is the controller's");

    // The friend stands still, then walks through the place where this player stands.
    let own = game.position();
    let start = vector(own) + Vec3::X * 4.0;
    game.bots[0].go_to(start);
    game.run(1.0);
    let body = game.app.world().get::<Transform>(friend).expect("a place");
    assert!(body.translation.distance(vector(start)) < 0.05);
    for step in 0..100 {
        game.bots[0].go_to(start - Vec3::X * 0.06 * step as f32);
        game.frame();
    }
    game.run(0.5);
    let pushed = game.position();
    assert!(
        pushed.x < own.x - 2.0,
        "the friend walked through: {own} -> {pushed}"
    );
    let friend_place = game.app.world().get::<Transform>(friend).unwrap();
    let gap = friend_place.translation.xz().distance(pushed.xz());
    assert!(gap > 1.1, "two bodies of 0.6 m do not overlap: {gap}");

    // Whoever leaves takes the body along.
    game.lobby.leave(STRANGER);
    game.bots.pop();
    game.run(0.1);
    assert!(game.other(STRANGER).is_none());
    assert!(game.other(FRIEND).is_some());
}

#[test]
fn a_punch_throws_this_player_away() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.run(1.5);
    let own = vector(game.position());
    game.bots[0].go_to(own + Vec3::X * 2.0);
    game.run(0.5);
    let before = game.position();
    let punched = game.bots[0].act(|client, link| client.punch(link, Some(ME), Vec3::NEG_X));
    assert!(punched);
    game.run(0.05);
    let velocity = game.get::<LinearVelocity>().0;
    assert!(velocity.x < -7.0, "a punch adds 10 m/s: {velocity}");
    game.run(1.0);
    assert!(game.position().x < before.x - 1.5);
}

#[test]
fn a_deep_fall_hurts() {
    let mut game = Game::play(ModeKind::Tag, &[FRIEND, STRANGER]);
    let ground = game.position();
    game.set(Position(ground + Vec3::Y * 20.0));
    let mut speed = 0.0_f32;
    for _ in 0..500 {
        let velocity = game.get::<LinearVelocity>().0;
        speed = speed.max(-velocity.y);
        game.frame();
    }
    let lost = FULL_HEALTH - game.round().health();
    let expected = (speed - 30.0).powf(1.3) as i32;
    assert!((35.0..=60.0).contains(&speed), "{speed}");
    assert!(
        (expected - 1..=expected).contains(&lost),
        "{speed} m/s cost {lost}, not {expected}"
    );
}

#[test]
fn a_dead_player_comes_back_in_practice() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.run(1.5);
    game.set(FpsLook {
        yaw: 30.0,
        pitch: -10.0,
    });
    let place = Vec3::new(300.0, -30.0, 0.0);
    game.set(Position(place));
    game.run_until("the death", 2.0, |game| !game.present());
    assert!(matches!(game.view(), View::Dying(_)));
    assert!(!game.round().is_alive());
    game.run(1.0);
    let dead = game.position();
    game.run(0.5);
    assert_eq!(game.position(), dead, "the dead do not fall on");
    game.run_until("the return", 2.0, Game::present);
    assert_eq!(*game.view(), View::Eyes);
    let own = game.own();
    let look = game.app.world().get::<FpsLook>(own).expect("a view");
    assert_eq!((look.yaw, look.pitch), (30.0, -10.0));
    game.run(1.5);
    assert!((game.position().y - STANDING).abs() < 0.05);
    assert_eq!(game.round().health(), FULL_HEALTH);
}

#[test]
fn a_round_begins_with_a_picture_and_a_freeze() {
    let mut game = Game::new(ModeKind::Tag, &[FRIEND, STRANGER]);
    game.start_round();
    assert_eq!(*game.view(), View::Overview { watch: false });
    game.frame();
    assert_eq!(game.camera().translation.y, 90.0);
    game.run(2.0);
    let start = game.position();
    game.press(KeyCode::KeyW);
    game.run(1.0);
    let waiting = game.position();
    assert!(waiting.distance(start) < 0.01, "frozen players do not walk");

    game.run_until("the end of the picture", 12.0, |game| {
        *game.view() == View::Eyes
    });
    assert_eq!(game.round().phase(), ModeState::Freeze);
    game.run_until("the round", 5.0, |game| {
        game.round().phase() == ModeState::Playing
    });
    game.run(0.5);
    assert!(game.position().distance(waiting) > 1.0);
}

#[test]
fn the_dead_watch_the_living() {
    let mut game = Game::play(ModeKind::Tag, &[FRIEND, STRANGER]);
    game.set(Position(Vec3::new(300.0, -30.0, 0.0)));
    game.run_until("the death", 2.0, |game| !game.present());
    game.run(3.0);
    assert!(matches!(game.view(), View::Dying(_)));
    game.run(1.5);
    let watched = game.view().watched().expect("somebody lives");
    game.run(2.0);
    let entity = game.other(watched).expect("a body");
    let body = game
        .app
        .world()
        .get::<Transform>(entity)
        .unwrap()
        .translation;
    let camera = game.camera();
    let distance = camera.translation.distance(body);
    assert!((9.5..=10.1).contains(&distance), "{distance}");
    let towards = (body - camera.translation).normalize();
    assert!(camera.forward().dot(towards) > 0.999);

    // A click goes on to the next player, and a movement key lets the camera fly.
    game.click(MouseButton::Right);
    let next = game.view().watched().expect("somebody lives");
    assert_ne!(next, watched);
    game.run(1.0);
    let before = game.camera().translation;
    game.press(KeyCode::KeyW);
    game.run(1.0);
    game.release(KeyCode::KeyW);
    let after = game.camera().translation;
    assert!((14.0..=16.0).contains(&before.distance(after)));
    game.click(MouseButton::Left);
    game.frame();
    assert!(game.view().watched().is_some());
}

#[test]
fn a_lobby_that_ends_leaves_nothing_behind() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.run(0.5);
    game.app.world_mut().remove_resource::<Online>();
    game.app.update();
    game.app.update();
    assert!(game.other(FRIEND).is_none());
    assert_eq!(*game.view(), View::Eyes);
}

#[test]
fn this_players_punch_pushes_whoever_is_in_front() {
    let mut game = Game::practice(&[FRIEND, STRANGER]);
    game.wait_for_everybody();
    game.stand_at(0.0, 0.0);
    // Packets have the opposite z.
    game.bots[0].go_to(Vec3::new(0.3, STANDING, 2.5));
    game.bots[1].go_to(Vec3::new(0.0, STANDING, -2.0));
    game.run(1.0);
    game.click(MouseButton::Left);
    game.run(0.1);
    assert_eq!(game.cues(), [CombatCue::Punched]);
    let pushes = game.bots[0].pushes();
    assert_eq!(pushes.len(), 1);
    assert!(pushes[0].distance(Vec3::NEG_Z * 10.0) < 0.01, "{pushes:?}");
    assert!(game.bots[1].pushes().is_empty(), "behind the back");

    // The fist rests for 0.75 s, and a click in the meantime is lost.
    game.click(MouseButton::Left);
    game.run(1.0);
    assert_eq!(game.bots[0].pushes().len(), 1);
    // Nobody in reach.
    game.bots[0].go_to(Vec3::new(0.3, STANDING, 9.0));
    game.run(1.0);
    game.click(MouseButton::Left);
    game.run(0.2);
    assert_eq!(game.cues().len(), 2);
    assert_eq!(game.bots[0].pushes().len(), 1);
}

#[test]
fn a_bat_hits_after_a_moment_and_not_through_walls() {
    let mut game = Game::play(ModeKind::KingOfTheHill, &[FRIEND, STRANGER]);
    game.stand_at(0.0, 0.0);
    game.bots[0].go_to(Vec3::new(0.2, STANDING, 3.0));
    game.run(1.0);
    game.click(MouseButton::Left);
    game.run(0.1);
    assert_eq!(game.cues(), [CombatCue::Used { item: BAT }]);
    assert!(game.bots[0].pushes().is_empty(), "the bat is on its way");
    game.run(0.2);
    let pushes = game.bots[0].pushes();
    assert_eq!(pushes.len(), 1);
    assert!((pushes[0].length() - 41.0).abs() < 0.01, "{pushes:?}");
    assert!(pushes[0].z < -40.0, "{pushes:?}");
    assert!(
        matches!(game.cues()[1], CombatCue::Hurt { damage: 0, .. }),
        "bats only push on the hill"
    );

    let wall = (
        Transform::from_xyz(0.0, 2.0, -1.5),
        RigidBody::Static,
        Collider::cuboid(8.0, 8.0, 0.2),
    );
    game.app.world_mut().spawn(wall);
    game.run(1.0);
    game.click(MouseButton::Left);
    game.run(0.5);
    assert_eq!(game.bots[0].pushes().len(), 1);
    assert!(matches!(
        game.cues().last(),
        Some(CombatCue::Struck { item: BAT, .. })
    ));
}

#[test]
fn dropped_items_fall_and_can_be_picked_up_again() {
    let mut game = Game::play(ModeKind::KingOfTheHill, &[FRIEND, STRANGER]);
    game.stand_at(0.0, 0.0);
    game.run(0.6);
    game.tap(KeyCode::KeyQ);
    game.run(1.5);
    assert_eq!(game.count::<DroppedItem>(), 1);
    assert!(game.online().client().hands().held().is_none());
    let world = game.app.world_mut();
    let (item, place) = world
        .query::<(&DroppedItem, &Transform)>()
        .single(world)
        .unwrap();
    assert_eq!(item.item, BAT);
    assert!(place.translation.y < 0.5, "{place:?}");

    game.tap(KeyCode::KeyE);
    game.run(0.2);
    assert_eq!(game.count::<DroppedItem>(), 0);
    let hands = game.online().client().hands();
    assert!(hands.inventory().holds_kind(BAT));
    // Its place in the inventory is still the chosen one.
    assert!(hands.held().is_some());
}

#[test]
fn a_snowball_comes_from_a_pile_and_flies_in_a_curve() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.stand_at(0.0, -26.0);
    game.tap(KeyCode::KeyE);
    game.run(0.7);
    let held = game.online().client().hands().held();
    assert_eq!(held.map(|held| held.item), Some(SNOWBALL));

    // 40 m away the ball is 4 m lower than its first direction.
    game.stand_at(0.0, 0.0);
    game.bots[0].go_to(Vec3::new(0.0, STANDING, 40.0));
    game.run(1.0);
    game.set(FpsLook {
        yaw: 0.0,
        pitch: 5.0,
    });
    game.click(MouseButton::Left);
    game.frame();
    game.frame();
    assert_eq!(game.count::<Snowball>(), 1);
    assert!(game.online().client().hands().held().is_none());
    game.run(1.0);
    assert_eq!(game.count::<Snowball>(), 0);
    let pushes = game.bots[0].pushes();
    assert_eq!(pushes.len(), 1, "{:?}", game.cues());
    assert!((pushes[0].length() - 10.0).abs() < 0.01, "{pushes:?}");
    assert!(pushes[0].z < -9.0, "{pushes:?}");
}

#[test]
fn a_friends_snowball_hits_this_player() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.stand_at(0.0, 0.0);
    game.bots[0].go_to(Vec3::new(0.0, STANDING, 27.0));
    game.run(1.0);
    game.bots[0].act(|client, link| client.interact(link, PILE));
    game.run(1.0);
    // The ball falls 1.8 m on its way of 27 m.
    let aim = vector(game.position() + Vec3::Y * 1.8);
    game.bots[0].act(|client, link| client.use_item(link, aim).expect("a snowball"));
    game.run(0.1);
    assert_eq!(game.count::<Snowball>(), 1);
    game.run(1.0);
    assert_eq!(game.count::<Snowball>(), 0);
    let burst = game.cues().iter().find_map(|cue| match cue {
        CombatCue::Burst { place } => Some(*place),
        _ => None,
    });
    let burst = burst.expect("a burst");
    let gap = burst.xz().distance(game.position().xz());
    assert!((0.85..=0.95).contains(&gap), "body and ball: {gap}");
}
