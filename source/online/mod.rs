//! Connects the network layer to the running game: this player's body, the other players'
//! bodies, the camera and the objects of the map. It opens no windows and draws nothing, so
//! that the offline tests run the same code without a screen.
//!
//! The game inserts [`Online`] when it is in a lobby, builds the maps that [`OnlineNews`]
//! asks for and removes the resource again when the lobby is over.

pub mod aim;
pub mod combat;
pub mod controls;
pub mod doors;
mod hazards;
pub mod level;
pub mod loose;
pub mod map;
pub mod modes;
pub mod motion;
pub mod others;
pub mod own;
pub mod things;
pub mod view;
pub mod voice;

use crate::controller::{FpsController, FpsLook, MovementEvents, Stance};
use crate::net::client::{Client, News, OwnBody};
use crate::net::convert::{look_to_packet, rotation, vector};
use crate::net::host::{BanList, Complaint, Host, HostSettings};
use crate::net::movement::OwnMovement;
use crate::net::packet::{PlayerId, short};
use crate::net::round::Round;
use crate::net::transport::Link;
use avian3d::dynamics::solver::schedule::SubstepSolverSystems;
use avian3d::prelude::{LinearVelocity, SubstepSchedule};
use bevy::ecs::schedule::ScheduleConfigs;
use bevy::ecs::system::ScheduleSystem;
use bevy::input::InputSystems;
use bevy::prelude::*;
use map::MapWorld;
use own::Absent;
use std::collections::HashSet;
use view::View;
use voice::VoiceChat;

/// Physics steps after which a new map's colliders can be found by rays.
const STEPS_TO_SETTLE: u32 = 2;

/// Runs before everything else in a frame, after the devices have been read.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum OnlineSystems {
    /// Reads and writes the network. Whoever has to feed the [`Link`] does it before.
    Exchange,
    /// Bodies follow what has arrived.
    Follow,
}

pub struct OnlinePlugin;

impl Plugin for OnlinePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OnlineNews>()
            .add_message::<combat::CombatCue>()
            .add_message::<MapCue>()
            .add_message::<modes::crab::CrabCue>()
            .init_resource::<map::MapFacts>()
            .init_resource::<level::Parts>()
            .init_resource::<motion::LevelClock>()
            .init_resource::<hazards::Resting>()
            .init_resource::<modes::blocks::Stacks>()
            .init_resource::<modes::crab::Boss>()
            .init_resource::<modes::crab::Bones>()
            .init_resource::<modes::platforms::Platforms>()
            .init_resource::<modes::stage::StageOpen>()
            .init_resource::<modes::statue::Gaze>()
            .init_resource::<modes::tiles::Standing>()
            .init_resource::<view::View>()
            .init_resource::<view::Paused>()
            .init_resource::<controls::Pointer>()
            .init_resource::<combat::Muzzle>()
            .init_resource::<combat::Recoil>()
            .init_resource::<combat::Swing>()
            .init_resource::<things::Reach>()
            .configure_sets(
                PreUpdate,
                (OnlineSystems::Exchange, OnlineSystems::Follow)
                    .chain()
                    .after(InputSystems),
            )
            .add_observer(own::park_new_player)
            .add_observer(level::hide_piece)
            .add_observer(level::show_piece)
            .add_systems(
                PreUpdate,
                controls::watch_pointer.before(OnlineSystems::Exchange),
            )
            .add_systems(
                PreUpdate,
                online((
                    exchange.in_set(OnlineSystems::Exchange),
                    (
                        own::follow,
                        others::sync_bodies,
                        things::sync_items,
                        combat::watch_attacks,
                        combat::throw_snowballs,
                    )
                        .chain()
                        .in_set(OnlineSystems::Follow),
                )),
            )
            .add_systems(
                PreUpdate,
                (
                    things::forget_things,
                    clear_scene.run_if(resource_removed::<Online>),
                )
                    .after(OnlineSystems::Follow),
            )
            .add_systems(
                PreUpdate,
                (
                    (
                        hazards::forget_rests,
                        modes::blocks::forget,
                        modes::crab::forget,
                        modes::platforms::forget,
                        modes::stage::number_buttons,
                        modes::tiles::number_tiles,
                    )
                        .run_if(resource_changed::<level::Parts>),
                    level::show_mode_parts,
                    online((
                        modes::blocks::follow,
                        modes::blocks::stop,
                        modes::boulders::follow,
                        (
                            modes::crab::follow,
                            modes::crab::live,
                            modes::crab::calm_down,
                            modes::crab_attacks::show_marks,
                        )
                            .chain(),
                        modes::platforms::follow,
                        modes::stage::follow,
                        modes::statue::follow,
                        modes::stones::follow,
                        modes::tiles::follow,
                    )),
                )
                    .chain()
                    .after(OnlineSystems::Follow),
            )
            .add_systems(
                FixedUpdate,
                (
                    online((others::move_bodies, others::find_footing, combat::fly).chain()),
                    motion::tick,
                    (
                        motion::move_parts,
                        doors::swing,
                        motion::sound_siren,
                        modes::boulders::wear_off,
                        online((
                            modes::blocks::move_blocks,
                            modes::blocks::move_slab,
                            modes::crab::move_body,
                            modes::platforms::sink,
                            modes::stage::move_buttons,
                            modes::statue::turn,
                            modes::tiles::sink,
                        )),
                    ),
                    hazards::touch_bodies,
                    hazards::touch_zones,
                    online((
                        hazards::burn,
                        hazards::splash,
                        modes::blocks::crush,
                        (
                            modes::crab_attacks::fall,
                            modes::crab_attacks::strike,
                            modes::crab_attacks::spread,
                        )
                            .chain(),
                        modes::stones::step,
                        modes::tiles::step,
                    )),
                )
                    .chain(),
            )
            .add_systems(
                SubstepSchedule,
                doors::stop_wide_open.after(SubstepSolverSystems::Damping),
            )
            .add_systems(FixedPostUpdate, online(settle))
            .add_systems(Update, online((others::turn_models, own::report_falls)))
            .add_systems(
                PostUpdate,
                (
                    online(
                        (
                            view::steer,
                            view::place_camera,
                            things::look_around,
                            things::use_things,
                            combat::recoil,
                            combat::attack,
                            combat::shake,
                        )
                            .chain(),
                    ),
                    view::release_camera.run_if(resource_removed::<Online>),
                    view::shake_on_train,
                )
                    .before(MovementEvents),
            );
    }
}

/// Systems that only run in a lobby.
fn online<M>(
    systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
) -> ScheduleConfigs<ScheduleSystem> {
    systems.run_if(resource_exists::<Online>)
}

/// What the game has to make heard and seen when something happens in the map.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum MapCue {
    /// Lava is about to rise, or falls again.
    Siren {
        on: bool,
    },
    /// Something has thrown this player away.
    Bounced {
        place: Vec3,
    },
    StoneBroken {
        place: Vec3,
    },
    /// This player has stepped on a tile.
    TileTouched,
    /// A platform begins to sink.
    PlatformCracks {
        place: Vec3,
    },
    PlatformBroken {
        pose: Transform,
    },
    /// Lava has burnt this player.
    Burnt,
    /// The slab of Death From Above.
    SlabLowers {
        slab: Entity,
    },
    /// It falls or goes up again.
    SlabMoves {
        slab: Entity,
    },
    SlabLands {
        slab: Entity,
        place: Vec3,
    },
    /// The blocks of Block Drop.
    BlockGrows {
        block: Entity,
    },
    BlockFalls {
        block: Entity,
    },
    BlockLands {
        block: Entity,
        place: Vec3,
    },
    /// The buttons of the stage.
    ButtonPressed {
        place: Vec3,
    },
    ButtonsRise,
    StatueTurns {
        red: bool,
    },
    /// Somebody has fallen through the surface of water or lava.
    Splashed {
        place: Vec3,
        is_lava: bool,
    },
}

/// Everything in the world that only exists because of the lobby. It goes away with it.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct SceneThing;

fn clear_scene(mut commands: Commands, things: Query<Entity, With<SceneThing>>) {
    for entity in &things {
        commands.entity(entity).despawn();
    }
}

/// The lobby that this player is in.
#[derive(Resource)]
pub struct Online {
    link: Box<dyn Link>,
    client: Client,
    /// This player opened the lobby.
    host: Option<Host>,
    /// What the host has complained about: the packet and the reason. The log names each
    /// only once.
    complaints: HashSet<(&'static str, &'static str)>,
    voice: VoiceChat,
    scene: Scene,
}

/// The map in the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scene {
    None,
    /// It has just been built. The network hears of it after a few physics steps.
    Built(u32),
    Started,
}

/// What the game has to load, show and play.
#[derive(Message, Debug, Clone, PartialEq)]
pub struct OnlineNews(pub News);

impl Online {
    /// Starts in a lobby that this player has just entered. `now` is `Time<Real>` in seconds.
    pub fn join(now: f64, link: Box<dyn Link>, streamer_mode: bool) -> Self {
        Self {
            client: Client::new(now, &*link, streamer_mode),
            voice: VoiceChat::new(&*link),
            link,
            host: None,
            complaints: HashSet::new(),
            scene: Scene::None,
        }
    }

    /// Starts in a lobby that this player has just created.
    pub fn open(
        now: f64,
        link: Box<dyn Link>,
        settings: &HostSettings,
        streamer_mode: bool,
    ) -> Self {
        let host = Host::new(now, &*link, settings);
        Self {
            host: Some(host),
            ..Self::join(now, link, streamer_mode)
        }
    }

    /// Starts in a lobby that this player has just created to try out one map.
    pub fn practice(now: f64, link: Box<dyn Link>, map: i32, streamer_mode: bool) -> Self {
        let host = Host::practice(now, &*link, map);
        Self {
            host: Some(host),
            ..Self::join(now, link, streamer_mode)
        }
    }

    /// Nobody on this list can come into a lobby that this player has created.
    pub fn with_bans(mut self, banned: BanList) -> Self {
        self.host = self.host.map(|host| host.with_bans(banned));
        self
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// The round of the map in the world.
    pub fn round(&self) -> Option<&Round> {
        self.client.round()
    }

    pub fn me(&self) -> PlayerId {
        self.link.me()
    }

    /// Where somebody's body is, or was when they died, in Bevy's axes. The object that is this
    /// player in the original never turns, only the camera does.
    pub fn body_of(&self, player: PlayerId) -> Option<Transform> {
        let body = &self.round()?.player(player)?.body;
        let turn = if player == self.me() {
            Quat::IDENTITY
        } else {
            rotation(body.rotation)
        };
        Some(Transform::from_translation(vector(body.position)).with_rotation(turn))
    }

    pub fn link(&self) -> &dyn Link {
        &*self.link
    }

    /// The rules of the lobby, if this player opened it.
    pub fn host(&mut self) -> Option<&mut Host> {
        self.host.as_mut()
    }

    pub fn is_host(&self) -> bool {
        self.host.is_some()
    }

    /// Whether somebody in Steam's lobby belongs on the list of players. Only the host knows
    /// who has just come or has been sent away.
    pub fn lists(&self, member: PlayerId) -> bool {
        let host = self.host.as_ref();
        host.is_none_or(|host| host.has_begun_to_load(member))
    }

    /// This player does something that others may have to hear.
    pub fn act<T>(&mut self, action: impl FnOnce(&mut Client, &mut dyn Link) -> T) -> T {
        action(&mut self.client, &mut *self.link)
    }

    /// The map that [`News::LoadMap`] asked for can be built.
    pub fn map_loaded(&mut self) {
        self.client.map_loaded();
    }

    /// The old map is gone from the world.
    pub fn scene_ended(&mut self) {
        self.scene = Scene::None;
        self.client.scene_ended();
    }

    /// The map stands in the world, together with [`map::MapFacts`] and a player that waits
    /// for its place.
    pub fn scene_built(&mut self) {
        self.scene = Scene::Built(0);
    }

    /// Whether the map in the world takes part in the game.
    pub fn in_scene(&self) -> bool {
        self.scene == Scene::Started
    }
}

/// Counts physics steps, because rays find new colliders only after one.
fn settle(mut online: ResMut<Online>) {
    if let Scene::Built(steps) = &mut online.scene {
        *steps += 1;
    }
}

/// One frame of the network. The host's rules and the host's own player read the same
/// messages, because both live at the same address.
fn exchange(
    time: Res<Time<Real>>,
    mut online: ResMut<Online>,
    mut world: MapWorld,
    players: Query<(&Transform, &LinearVelocity, &FpsLook, &FpsController), Without<Absent>>,
    mut view: ResMut<View>,
    mut news: MessageWriter<OnlineNews>,
) {
    let now = time.elapsed_secs_f64();
    let own = players
        .iter()
        .next()
        .map(|(body, velocity, look, controller)| {
            let (yaw, pitch) = look_to_packet(look.yaw, look.pitch);
            OwnBody {
                movement: OwnMovement {
                    position: vector(body.translation),
                    yaw,
                    pitch,
                    velocity: vector(velocity.0),
                },
                crouching: controller.stance != Stance::Standing,
            }
        });
    let online = &mut *online;
    let incoming = online.link.receive();
    let link = &mut *online.link;
    if let Scene::Built(steps) = online.scene
        && steps >= STEPS_TO_SETTLE
    {
        online.scene = Scene::Started;
        if let Some(host) = &mut online.host {
            host.scene_started(&world);
        }
        if online.client.scene_started(link) {
            *view = View::Overview {
                watch: false,
                camera: None,
            };
        }
    }
    if let Some(host) = &mut online.host {
        let own = own.map(|own| own.movement);
        host.update(now, link, &incoming, own, &mut world);
        for complaint in host.take_complaints() {
            let Complaint {
                from,
                packet,
                reason,
            } = complaint;
            if online.complaints.insert((packet, reason)) {
                info!("Ignored {packet} of player {}: it {reason}", short(from));
            }
        }
        for player in host.take_dismissed() {
            online.client.dismiss(link, player);
            online.voice.dismiss(link, player);
        }
    }
    if online.scene == Scene::Started {
        let safe = safe_players(online.client.round(), &world);
        online.client.set_safe(safe);
    }
    for item in online.client.update(now, link, &incoming, own) {
        news.write(OnlineNews(item));
    }
    online.voice.update(now, link, &incoming, &online.client);
}

/// Everybody alive in the safe zone, on the hill or behind the finish line.
fn safe_players(round: Option<&Round>, world: &MapWorld) -> Vec<PlayerId> {
    use crate::net::host::World;
    round
        .into_iter()
        .flat_map(Round::players)
        .filter(|(_, player)| player.alive && world.is_safe(player.body.position))
        .map(|(id, _)| id)
        .collect()
}
