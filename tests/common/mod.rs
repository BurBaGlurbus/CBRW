//! An online game without a window: one player in a Bevy world with the real controller and
//! physics, the others as plain clients in the same process.

// Every test program uses another part of it.
#![allow(dead_code)]

use avian3d::prelude::*;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use fps_controller::controller::*;
use fps_controller::net::client::{Client, News, OwnBody};
use fps_controller::net::convert::vector;
use fps_controller::net::host::HostSettings;
use fps_controller::net::movement::OwnMovement;
use fps_controller::net::packet::{ModeState, PlayerId};
use fps_controller::net::round::{Effect, Round};
use fps_controller::net::tables::{MODES, ModeKind};
use fps_controller::net::transport::{Link, MemoryLink, MemoryLobby};
use fps_controller::online::combat::CombatCue;
use fps_controller::online::level::{Level, OfMap};
use fps_controller::online::modes::crab::CrabCue;
use fps_controller::online::others::OtherPlayer;
use fps_controller::online::own::Absent;
use fps_controller::online::view::View;
use fps_controller::online::{MapCue, Online, OnlineNews, OnlinePlugin};
use fps_controller::voice::session::{Heard, Talk};
use serde_json::{Value, json};
use std::time::Duration;

pub const FRAME: f64 = 0.01;
pub const ME: PlayerId = 1000;
pub const FRIEND: PlayerId = 2000;
pub const STRANGER: PlayerId = 3000;
/// Height of the ground.
pub const FLOOR: f32 = 0.0;
/// A standing player's position.
pub const STANDING: f32 = FLOOR + 1.9;
pub const READY_BUTTON: i32 = 4;
pub const PILE: i32 = 0;
pub const PLAIN_MAP: i32 = 0;

/// A player without a world, on another computer.
pub struct Bot {
    pub id: PlayerId,
    pub link: MemoryLink,
    pub client: Client,
    pub body: Option<OwnMovement>,
    pub news: Vec<News>,
    pub talk: Talk,
    /// Everything that was said to this player.
    pub heard: Vec<Heard>,
}

impl Bot {
    pub fn new(lobby: &MemoryLobby, id: PlayerId, now: f64) -> Self {
        let link = lobby.join(id, &format!("Player {id}"));
        let client = Client::new(now, &link, false);
        let talk = Talk::new(&link);
        Self {
            id,
            link,
            client,
            body: None,
            news: Vec::new(),
            talk,
            heard: Vec::new(),
        }
    }

    pub fn round(&self) -> &Round {
        self.client.round().expect("the bot is in a round")
    }

    pub fn update(&mut self, now: f64) {
        let incoming = self.link.receive();
        let own = self.body.map(|movement| OwnBody {
            movement,
            crouching: false,
        });
        self.talk.update(now, &mut self.link, &incoming);
        self.heard.extend_from_slice(self.talk.heard());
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
    pub fn pushes(&self) -> Vec<Vec3> {
        self.news
            .iter()
            .filter_map(|news| match news {
                News::Round(Effect::Pushed { velocity }) => Some(vector(*velocity)),
                _ => None,
            })
            .collect()
    }

    /// Falls to the flat ground at once.
    pub fn stand(&mut self, position: Vec3) {
        self.body = Some(OwnMovement {
            position: position.with_y(STANDING),
            yaw: 0.0,
            pitch: 0.0,
            velocity: Vec3::ZERO,
        });
    }

    pub fn go_to(&mut self, position: Vec3) {
        if let Some(body) = &mut self.body {
            body.position = position;
        }
    }

    pub fn act<T>(&mut self, action: impl FnOnce(&mut Client, &mut dyn Link) -> T) -> T {
        action(&mut self.client, &mut self.link)
    }
}

pub struct Game {
    pub app: App,
    pub lobby: MemoryLobby,
    pub bots: Vec<Bot>,
    pub now: f64,
}

/// Everything that this player's attacks and the map have shown.
#[derive(Resource, Default)]
struct Cues {
    combat: Vec<CombatCue>,
    map: Vec<MapCue>,
    crab: Vec<CrabCue>,
}

fn collect_cues(
    mut combat: MessageReader<CombatCue>,
    mut map: MessageReader<MapCue>,
    mut crab: MessageReader<CrabCue>,
    mut all: ResMut<Cues>,
) {
    all.combat.extend(combat.read().copied());
    all.map.extend(map.read().copied());
    all.crab.extend(crab.read().copied());
}

/// The map of all rounds, as the importer would write it.
#[derive(Resource)]
struct TestMap(String);

/// What every map brings with it.
type OfThisMap = Or<(With<FpsController>, With<FpsCamera>, With<OfMap>)>;

/// Builds the same map whenever the lobby asks for one.
fn build_map(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    mut online: ResMut<Online>,
    map: Res<TestMap>,
    old: Query<Entity, OfThisMap>,
) {
    for OnlineNews(item) in news.read() {
        match item {
            News::LoadMap { .. } => online.map_loaded(),
            News::EnterMap => {
                for entity in &old {
                    commands.entity(entity).try_despawn();
                }
                online.scene_ended();
                let level = Level::read(&map.0).expect("a readable map");
                level.build(&[]).spawn(&mut commands);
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

/// A level floor, a pile of snow and the button of the lobby.
pub fn flat_map() -> Value {
    json!({
        "colliders": [block([0.0, FLOOR - 0.5, 0.0], [400.0, 1.0, 400.0])],
        "parts": [],
        "network": {
            "spawn_zones": [{ "center": [0.0, FLOOR + 20.0, 0.0], "size": [30.0, 30.0] }],
            "kill_height": FLOOR - 20.0,
            "objects": [
                { "id": READY_BUTTON, "kind": "ready_button", "position": [5.0, FLOOR + 1.0, 5.0] },
                { "id": PILE, "kind": "snow_pile", "position": [0.0, FLOOR, -30.0] },
            ],
            "zones": [],
            "overview": {
                "position": [0.0, 90.0, 0.0],
                "rotation": [0.0, 0.0, 0.0, 1.0],
                "field_of_view": 45.0,
            },
        },
    })
}

/// A solid box of a map.
pub fn block(middle: [f32; 3], size: [f32; 3]) -> Value {
    json!({
        "shape": "box",
        "pos": middle,
        "rot": [0.0, 0.0, 0.0, 1.0],
        "size": size,
        "kind": "solid",
        "sensor": false,
    })
}

/// The same as a volume that players can reach into.
pub fn volume(middle: [f32; 3], size: [f32; 3]) -> Value {
    json!({
        "form": "box",
        "center": middle,
        "rotation": [0.0, 0.0, 0.0, 1.0],
        "size": size,
    })
}

/// `more` in addition to what `base` has.
pub fn with(mut base: Value, more: Value) -> Value {
    fn merge(base: &mut Value, more: Value) {
        match (base, more) {
            (Value::Object(base), Value::Object(more)) => {
                for (key, value) in more {
                    merge(base.entry(key).or_insert(Value::Null), value);
                }
            }
            (Value::Array(base), Value::Array(more)) => base.extend(more),
            (base, more) => *base = more,
        }
    }
    merge(&mut base, more);
    base
}

impl Game {
    /// The player opens a lobby that only plays one mode, and the bots join it.
    pub fn new(mode: ModeKind, bots: &[PlayerId]) -> Self {
        Self::on(flat_map(), mode, bots)
    }

    pub fn on(map: Value, mode: ModeKind, bots: &[PlayerId]) -> Self {
        let mut settings = HostSettings::default();
        for (allowed, table) in settings.modes.iter_mut().zip(MODES) {
            *allowed = table.kind == mode;
        }
        Self::start(map, bots, |link| Online::open(0.0, link, &settings, false))
    }

    pub fn practice(bots: &[PlayerId]) -> Self {
        Self::practice_on(flat_map(), bots)
    }

    pub fn practice_on(map: Value, bots: &[PlayerId]) -> Self {
        Self::start(map, bots, |link| {
            Online::practice(0.0, link, PLAIN_MAP, false)
        })
    }

    pub fn start(
        map: Value,
        bots: &[PlayerId],
        open: impl FnOnce(Box<dyn Link>) -> Online,
    ) -> Self {
        // Every run is the same.
        fastrand::seed(7);
        let lobby = MemoryLobby::recorded();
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
        .insert_resource(TestMap(map.to_string()))
        .insert_resource(online)
        .init_resource::<Cues>()
        .add_systems(Update, build_map.run_if(resource_exists::<Online>))
        .add_systems(Last, collect_cues);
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

    pub fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as usize {
            self.frame();
        }
    }

    pub fn frame(&mut self) {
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

    pub fn run_until(&mut self, what: &str, limit: f64, done: impl Fn(&mut Self) -> bool) {
        for _ in 0..(limit / FRAME) as usize {
            if done(self) {
                return;
            }
            self.frame();
        }
        panic!("{what} did not happen within {limit} s");
    }

    pub fn online(&self) -> &Online {
        self.app.world().resource::<Online>()
    }

    pub fn round(&self) -> &Round {
        self.online().round().expect("this player is in a round")
    }

    pub fn view(&self) -> &View {
        self.app.world().resource::<View>()
    }

    /// This player's body.
    pub fn own(&mut self) -> Entity {
        let world = self.app.world_mut();
        world
            .query_filtered::<Entity, With<FpsController>>()
            .single(world)
            .expect("one player")
    }

    pub fn get<C: Component + Clone>(&mut self) -> C {
        let own = self.own();
        self.app.world().get::<C>(own).expect("a component").clone()
    }

    pub fn set<C: Component<Mutability = bevy::ecs::component::Mutable>>(&mut self, value: C) {
        let own = self.own();
        *self.app.world_mut().get_mut::<C>(own).expect("a component") = value;
    }

    pub fn position(&mut self) -> Vec3 {
        self.get::<Position>().0
    }

    /// Whether this player has a body in the world.
    pub fn present(&mut self) -> bool {
        let world = self.app.world_mut();
        !world
            .query_filtered::<(), (With<FpsController>, Without<Absent>)>()
            .query(world)
            .is_empty()
    }

    pub fn camera(&mut self) -> Transform {
        let world = self.app.world_mut();
        *world
            .query_filtered::<&Transform, With<FpsCamera>>()
            .single(world)
            .expect("one camera")
    }

    pub fn other(&mut self, id: PlayerId) -> Option<Entity> {
        let world = self.app.world_mut();
        world
            .query::<(Entity, &OtherPlayer)>()
            .iter(world)
            .find(|(_, other)| other.0 == id)
            .map(|(entity, _)| entity)
    }

    pub fn press(&mut self, key: KeyCode) {
        let world = self.app.world_mut();
        world.resource_mut::<ButtonInput<KeyCode>>().press(key);
    }

    pub fn release(&mut self, key: KeyCode) {
        let world = self.app.world_mut();
        world.resource_mut::<ButtonInput<KeyCode>>().release(key);
    }

    /// Presses something for one frame.
    pub fn click(&mut self, button: MouseButton) {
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

    pub fn tap(&mut self, key: KeyCode) {
        self.press(key);
        self.frame();
        self.release(key);
    }

    /// Stands on the ground and looks along Bevy's -z.
    pub fn stand_at(&mut self, x: f32, z: f32) {
        self.set(Position(Vec3::new(x, STANDING, z)));
        self.set(LinearVelocity::ZERO);
        self.set(FpsLook::default());
        self.run(0.3);
    }

    pub fn cues(&self) -> &[CombatCue] {
        &self.app.world().resource::<Cues>().combat
    }

    pub fn map_cues(&self) -> &[MapCue] {
        &self.app.world().resource::<Cues>().map
    }

    pub fn crab_cues(&self) -> &[CrabCue] {
        &self.app.world().resource::<Cues>().crab
    }

    /// Players appear anywhere, so a trap can catch them before a test begins.
    pub fn forget_cues(&mut self) {
        *self.app.world_mut().resource_mut::<Cues>() = Cues::default();
    }

    pub fn count<C: Component>(&mut self) -> usize {
        let world = self.app.world_mut();
        world.query::<&C>().iter(world).count()
    }

    /// The first round of a mode has begun.
    pub fn play(mode: ModeKind, bots: &[PlayerId]) -> Self {
        Self::play_on(flat_map(), mode, bots)
    }

    pub fn play_on(map: Value, mode: ModeKind, bots: &[PlayerId]) -> Self {
        let mut game = Self::on(map, mode, bots);
        game.start_round();
        game.run_until("the round", 15.0, |game| {
            game.round().phase() == ModeState::Playing
        });
        game
    }

    pub fn wait_for_everybody(&mut self) {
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
    pub fn start_round(&mut self) {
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
