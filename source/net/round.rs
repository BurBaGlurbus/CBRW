//! The round that the host runs, as this player knows it: who plays, who watches, who is
//! alive and how much time is left (`GameManager`, `PlayerManager`, `GameMode`).
//!
//! What lasts is a value that can be read at any time, such as [`Round::players`]. What
//! happens in one moment is an [`Effect`]. Positions and angles keep the axes of the packets;
//! the game turns them into its own (`net::convert`).

use super::facts::{BombPlan, MOST_PLATFORMS, ModeFacts, PlatformPlan, race_places};
use super::items::{HeldItem, Item, SNOWBALL, Slot, item};
use super::movement::{OwnMovement, RemoteBody, Whereabouts};
use super::packet::{ClientPacket, HostPacket, ModeState, PlayerAnimation, PlayerId};
use super::tables::{ModeKind, NetMode, WAITING_ROOM, net_mode};
use super::wire::Blob;
use bevy::math::Vec3;
use std::collections::{BTreeMap, HashMap};

/// `ServerConfig..cctor` `0x14152A0`: `roundStartFreeze`, `roundEndTimeout` and
/// `gameOverTimeout`.
pub const FREEZE_SECONDS: f32 = 11.0;
pub const ROUND_END_SECONDS: f32 = 7.0;
pub const GAME_OVER_SECONDS: f32 = 7.0;
/// `countdownTime` and `shortCountdownTime`: the lobby starts a game this long after enough
/// or all players are ready.
pub const COUNTDOWN_SECONDS: f32 = 20.0;
pub const SHORT_COUNTDOWN_SECONDS: f32 = 3.0;
/// The share of ready players that starts the countdown, and the fewest players for a game.
const READY_SHARE: f32 = 0.6;
const FEWEST_PLAYERS: usize = 2;
/// `PlayerStatus.maxHp`.
pub const FULL_HEALTH: i32 = 100;
/// `killer` when nobody did it. The body bursts instead of falling over.
pub const NO_KILLER: PlayerId = 1;
/// `GameManager.PunchPlayer` `0xE299E0`: the push per unit of direction, and how fast the
/// puncher swings.
const PUNCH_PUSH: f32 = 10.0;
const PUNCH_SWING: f32 = 1.6;
/// `PlayerStatus.DamagePlayer` `0x103B3B0`: shorter directions hurt without a push.
const PUSH_THRESHOLD: f32 = 1.5;
/// Unmodified games only send directions of length 1. The host passes any other on as well,
/// and a push without a limit would throw a body out of every number's range.
const LONGEST_DIRECTION: f32 = 1.0;
/// No round lasts longer, so a clock beyond it (in seconds) can only be nonsense.
const LONGEST_CLOCK: f32 = 1e6;
/// `GameModeKing.ScoreUpdate` `0x13B3980` and `GameModeHat.ScoreUpdate` `0xFF9110`: this long
/// on the hill or with a hat is worth one point.
const POINT_SECONDS: f32 = 0.25;
/// `GameModeHnS.Unfreeze` `0xBB7120`: new seekers have to wait.
const SEEKER_WAIT: f32 = 5.0;
/// `GameModeButtons.PressButton` `0x11C7C80`: whoever presses a button waits for the result.
const BUTTON_WAIT: f32 = 3.0;
/// `CrabFightCrabManager.EndRound` `0x13991A0`: every game ends the round by itself after the
/// crab's last animation has begun.
const CRAB_DEATH: i32 = 5;
const CRAB_DEATH_SECONDS: f32 = 3.0;

/// Somebody who has a body in this round, dead or alive.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    /// Shown in front of the name: the place in the host's list, starting at 1.
    pub number: i32,
    /// The name must not be shown.
    pub streamer_mode: bool,
    /// The host knows what this player wears. Only then the original gives them the hair of
    /// everybody who has no other (`OnlinePlayerCosmetics.SetCosmetics` `0xFA6900`).
    pub is_dressed: bool,
    pub alive: bool,
    /// Pressed the ready button in the lobby.
    pub ready: bool,
    pub crouching: bool,
    /// Item in the hands.
    pub item: Option<i32>,
    /// Round trip to the host in milliseconds.
    pub ping: i32,
    /// Where the player is. This player's own body is only a copy of what the game reports.
    pub body: RemoteBody,
}

/// What is left of somebody who has died.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remains {
    /// Ten parts that fly apart.
    Parts,
    /// A body that falls over.
    Body,
}

/// Something that happens in one moment.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// The host has to hear this.
    Tell(ClientPacket),
    /// This player has a body from now on and appears here.
    Spawned {
        position: Vec3,
    },
    /// This player has no body in this round and watches the others. Whoever has asked twice
    /// for a body can be told so although the body is there; that is not reported.
    Watching,
    /// A dead player is back, at this place.
    Respawned {
        player: PlayerId,
        position: Vec3,
    },
    Died {
        player: PlayerId,
        /// [`NO_KILLER`] for falls, explosions and the rules.
        killer: PlayerId,
        direction: Vec3,
    },
    /// Add this to this player's velocity.
    Pushed {
        velocity: Vec3,
    },
    /// This player lost health; `item` is negative when the world did it.
    Hurt {
        damage: i32,
        item: i32,
    },
    /// Somebody else swings their arm, this many times as fast as the animation.
    Swung {
        player: PlayerId,
        speed: f32,
    },
    /// A line for the chat window.
    Said {
        player: PlayerId,
        name: String,
        text: String,
    },
    /// This player's own ready button worked.
    Ready(bool),
    /// Somebody used an object of the map.
    Interacted {
        player: PlayerId,
        object: i32,
    },
    /// An item fell to the ground where its owner was. [`Round::ground`] has it.
    ItemDropped {
        object: i32,
    },
    /// An item is no longer on the ground.
    ItemPickedUp {
        player: PlayerId,
        held: HeldItem,
    },
    /// The host has put an item into this player's inventory, or taken one away.
    ItemGiven {
        held: HeldItem,
    },
    ItemTaken {
        object: i32,
    },
    /// Somebody shot, swung or threw the item in their hand. `aim` is the view direction for
    /// melee weapons and a place in the world for everything else. A snowball that flies has
    /// a number, also this player's own one.
    ItemUsed {
        player: PlayerId,
        item: i32,
        aim: Vec3,
        object: i32,
    },
    /// A new phase of the round has begun. [`Round::alive`] tells how many are left.
    Phase(ModeState),
    /// The game mode did something. [`Round::facts`] already knows it.
    Mode(HostPacket),
    /// The last round is over. The winner is 0 when nobody is left.
    GameOver {
        winner: PlayerId,
    },
    /// Show this player on the win screen.
    Winner {
        winner: PlayerId,
        prize: u64,
    },
}

/// An item that anybody can pick up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundItem {
    pub held: HeldItem,
    /// Where it fell. Every game lets it roll on by itself.
    pub position: Vec3,
}

/// `MyTimer`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Timer {
    left: f32,
    running: bool,
    /// The time ran out in the last frame.
    ended: bool,
}

impl Timer {
    fn start(seconds: f32) -> Self {
        Self {
            left: seconds,
            running: true,
            ended: false,
        }
    }

    /// `0x11B4C30`: -1 leaves the timer as it is and -2 stops it.
    fn set(&mut self, seconds: f32) {
        if seconds == -2.0 {
            self.running = false;
        } else if seconds != -1.0 {
            *self = Self::start(seconds);
        }
    }

    fn run(&mut self, seconds: f32) {
        self.ended = false;
        if !self.running || self.left <= 0.0 {
            return;
        }
        self.left = (self.left - seconds).max(0.0);
        self.running = self.left > 0.0;
        self.ended = !self.running;
    }
}

/// What the lobby's host has set up (`HostPacket::LobbySettings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LobbyRules {
    /// Voice chat is on, so players are told who watches them.
    pub proximity_chat: bool,
    pub max_players: usize,
}

impl Default for LobbyRules {
    fn default() -> Self {
        Self {
            proximity_chat: true,
            max_players: super::lobby::MAX_PLAYERS as usize,
        }
    }
}

pub struct Round {
    me: PlayerId,
    pub mode: NetMode,
    rules: LobbyRules,
    players: BTreeMap<PlayerId, Player>,
    /// In the order in which they appeared, which is the order for watching them.
    order: Vec<PlayerId>,
    spectators: Vec<PlayerId>,
    /// Whom a spectator watches.
    watched: HashMap<PlayerId, PlayerId>,
    /// Ready marks of players whose bodies have not arrived yet.
    early_ready: HashMap<PlayerId, bool>,
    phase: ModeState,
    /// The phase that the host's last timer named. It is ahead of `phase` for a player who
    /// comes in near the end of a round.
    announced: Option<ModeState>,
    timer: Timer,
    /// Players who started this round.
    starters: usize,
    /// Planned seconds of play.
    length: f32,
    facts: ModeFacts,
    /// So many players of a race get through.
    places: usize,
    /// Living players in the safe zone, on the hill or behind the finish line.
    safe: Vec<PlayerId>,
    /// Time that has not been worth a point yet.
    unscored: f32,
    /// Seconds until the round ends without a packet.
    ends_in: Option<f32>,
    /// Items that players have dropped, by their numbers.
    ground: BTreeMap<i32, GroundItem>,
    frozen: bool,
    /// Seconds in which this player has to wait while the others play.
    waits_for: f32,
    health: i32,
    /// `ServerClock`: moves platforms and lava on every computer in the same way.
    clock: f32,
}

impl Round {
    /// The world of a map has just been built. `starters` counts the players who were alive
    /// when the previous map ended.
    pub fn new(me: PlayerId, mode: i32, starters: usize, rules: LobbyRules) -> Self {
        // `Session` only loads modes that exist.
        let mode = net_mode(mode)
            .or(net_mode(WAITING_ROOM))
            .expect("the lobby is in the table");
        let free_play = mode.kind.is_free_play();
        Self {
            me,
            mode,
            rules,
            players: BTreeMap::new(),
            order: Vec::new(),
            spectators: Vec::new(),
            watched: HashMap::new(),
            early_ready: HashMap::new(),
            phase: ModeState::Freeze,
            announced: None,
            timer: if free_play {
                Timer::default()
            } else {
                Timer::start(FREEZE_SECONDS)
            },
            starters,
            length: mode.seconds(starters),
            facts: ModeFacts::default(),
            places: race_places(starters),
            safe: Vec::new(),
            unscored: 0.0,
            ends_in: None,
            ground: BTreeMap::new(),
            frozen: !free_play,
            waits_for: 0.0,
            health: FULL_HEALTH,
            clock: 0.0,
        }
    }

    pub fn me(&self) -> PlayerId {
        self.me
    }

    pub fn rules(&self) -> LobbyRules {
        self.rules
    }

    /// The host has changed the lobby.
    pub fn set_rules(&mut self, rules: LobbyRules) {
        self.rules = rules;
    }

    /// Everybody with a body, dead or alive.
    pub fn players(&self) -> impl Iterator<Item = (PlayerId, &Player)> {
        self.order
            .iter()
            .filter_map(|&id| Some((id, self.players.get(&id)?)))
    }

    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        self.players.get(&id)
    }

    pub fn own(&self) -> Option<&Player> {
        self.players.get(&self.me)
    }

    /// This player has a body and lives.
    pub fn is_alive(&self) -> bool {
        self.own().is_some_and(|player| player.alive)
    }

    /// What is left of somebody whom `killer` has killed (`GameManager.PlayerDied` `0xE28C10`).
    /// In Practice nothing is, unless nobody did it.
    pub fn remains(&self, killer: PlayerId) -> Option<Remains> {
        match killer {
            NO_KILLER => Some(Remains::Parts),
            _ if self.mode.kind == ModeKind::Practice => None,
            _ => Some(Remains::Body),
        }
    }

    pub fn alive(&self) -> usize {
        self.players.values().filter(|player| player.alive).count()
    }

    pub fn spectators(&self) -> &[PlayerId] {
        &self.spectators
    }

    pub fn phase(&self) -> ModeState {
        self.phase
    }

    /// Whether the round has yet to begin, as far as this player knows.
    pub fn is_ahead(&self) -> bool {
        self.phase == ModeState::Freeze
            && self
                .announced
                .is_none_or(|state| state == ModeState::Freeze)
    }

    /// What the game mode has told everybody.
    pub fn facts(&self) -> &ModeFacts {
        &self.facts
    }

    /// Items that players have dropped, by their numbers.
    pub fn ground(&self) -> &BTreeMap<i32, GroundItem> {
        &self.ground
    }

    /// This player can look around but not move.
    pub fn frozen(&self) -> bool {
        self.frozen || self.waits_for > 0.0
    }

    /// So many players of a race get through.
    pub fn places(&self) -> usize {
        self.places
    }

    /// Living players in the safe zone, on the hill or behind the finish line.
    pub fn safe(&self) -> &[PlayerId] {
        &self.safe
    }

    /// The game's world says who is safe now. Every game looks for itself.
    pub fn set_safe(&mut self, players: Vec<PlayerId>) {
        self.safe = players;
    }

    pub fn health(&self) -> i32 {
        self.health
    }

    pub fn clock(&self) -> f32 {
        self.clock
    }

    /// Seconds until the current phase ends, or until the lobby starts a game. `None` while
    /// nothing is planned.
    pub fn seconds_left(&self) -> Option<f32> {
        self.timer.running.then_some(self.timer.left)
    }

    /// Seconds of play that were planned at the start (`totalRoundTime`). The host can give
    /// more time later, which does not count here.
    pub fn length(&self) -> f32 {
        self.length
    }

    /// What the clocks in the map show: always the same for a mode until the round begins,
    /// then the time that is left (`GameModeTimer.SlowUpdate` `0x10432D0`).
    pub fn round_seconds(&self) -> f32 {
        match self.phase {
            ModeState::Freeze => self.mode.shown_seconds,
            ModeState::Playing => self.timer.left,
            _ => 0.0,
        }
    }

    /// Players who pressed the ready button, and players in the lobby.
    pub fn ready_count(&self) -> (usize, usize) {
        let ready = self.players.values().filter(|player| player.ready).count();
        (ready, self.players.len())
    }

    /// The game says where this player's own body is.
    pub fn place_own_body(&mut self, own: OwnMovement) {
        if let Some(player) = self.players.get_mut(&self.me) {
            player.body.place(own.position);
            player.body.face(own.yaw, own.pitch);
            player.body.velocity = own.velocity;
        }
    }

    /// Where the lobby members are, for [`super::movement::MovementSender`]. The dead are
    /// where the player is whom they watch (`UpdateDistancesList` `0xD8C920`).
    pub fn whereabouts(
        &self,
        members: impl Iterator<Item = PlayerId>,
    ) -> Vec<(PlayerId, Whereabouts)> {
        let position = |id: &PlayerId| self.players.get(id).map(|player| player.body.position);
        members
            .map(|id| {
                let watching = self.watched.get(&id).and_then(position);
                let at = match (self.players.get(&id), watching) {
                    (Some(player), Some(at)) if !player.alive => Whereabouts::Playing(at),
                    (Some(player), _) => Whereabouts::Playing(player.body.position),
                    (None, Some(at)) => Whereabouts::Watching(at),
                    (None, None) => Whereabouts::Elsewhere,
                };
                (id, at)
            })
            .collect()
    }

    /// The next player to watch, with their place in the list of the living. `current` is the
    /// place of the last one: when that player has died, their neighbours follow
    /// (`MoveCamera.SpectateToggle` `0x136FFC0`).
    pub fn next_to_watch(
        &self,
        current: Option<usize>,
        forward: bool,
    ) -> Option<(usize, PlayerId)> {
        let living: Vec<PlayerId> = self
            .players()
            .filter(|(_, player)| player.alive)
            .map(|(id, _)| id)
            .collect();
        let last = living.len().checked_sub(1)?;
        let next = match (current, forward) {
            (None, _) => 0,
            (Some(place), true) => place + 1,
            (Some(place), false) => place.checked_sub(1).unwrap_or(last),
        };
        let next = next % living.len();
        Some((next, living[next]))
    }

    /// One drawn frame.
    pub fn update(&mut self, seconds: f32) -> Vec<Effect> {
        let mut effects = Vec::new();
        for (&id, player) in &mut self.players {
            if id != self.me {
                player.body.turn(seconds);
            }
        }
        // `ServerClock.Update` `0x1037CF0`.
        if self.phase != ModeState::Freeze || self.mode.kind == ModeKind::Practice {
            self.clock += seconds;
        }
        self.waits_for = (self.waits_for - seconds).max(0.0);
        self.facts.run(seconds);
        self.count_points(seconds);
        self.timer.run(seconds);
        self.ends_in = self.ends_in.map(|left| left - seconds);
        if self.ends_in.is_some_and(|left| left <= 0.0) {
            self.ends_in = None;
            self.end(&mut effects);
        }
        effects
    }

    /// Whether the time of the current phase ended in the last [`Round::update`]. Only the
    /// host acts then; everybody else waits for its word.
    pub fn time_is_up(&self) -> bool {
        self.timer.ended
    }

    /// Every game counts for itself, and the host corrects the result now and then.
    fn count_points(&mut self, seconds: f32) {
        if self.phase != ModeState::Playing || !self.mode.kind.counts_points() {
            return;
        }
        self.unscored += seconds;
        while self.unscored >= POINT_SECONDS {
            self.unscored -= POINT_SECONDS;
            let winning = match self.mode.kind {
                ModeKind::KingOfTheHill => self.safe.clone(),
                _ => self.facts.marked.clone(),
            };
            self.facts.score(&winning);
        }
    }

    /// One physics step.
    pub fn fixed_step(&mut self, seconds: f32) {
        for (&id, player) in &mut self.players {
            if id != self.me {
                player.body.fixed_step(seconds);
            }
        }
    }

    /// A player's own message about where they are.
    pub fn moved(&mut self, player: PlayerId, position: Vec3) {
        if let Some(player) = self.other(player) {
            player.body.move_to(position);
        }
    }

    /// A player's own message about where they look.
    pub fn turned(&mut self, player: PlayerId, yaw: f32, pitch: f32) {
        if let Some(player) = self.other(player) {
            player.body.look(yaw, pitch);
        }
    }

    /// A player has left the lobby (`GameManager.RemovePlayer` `0xE29C20`).
    pub fn left(&mut self, player: PlayerId) {
        self.order.retain(|&id| id != player);
        self.spectators.retain(|&id| id != player);
        self.watched.remove(&player);
        self.early_ready.remove(&player);
        self.facts.forget(player);
        if self.players.remove(&player).is_some() {
            self.count_ready();
        }
    }

    /// This player loses health, for example in a fall (`PlayerStatus.DamagePlayer`
    /// `0x103B3B0`). `direction` points from the player to whatever did it.
    pub fn hurt(
        &mut self,
        damage: i32,
        direction: Vec3,
        attacker: PlayerId,
        item: i32,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.health <= 0 || !self.is_alive() {
            return effects;
        }
        self.health = self.health.saturating_sub(damage);
        if direction.length() > PUSH_THRESHOLD {
            effects.push(Effect::Pushed {
                velocity: -direction,
            });
        }
        effects.push(Effect::Hurt { damage, item });
        if self.health < 1 {
            self.health = 0;
            // The host answers with the death, which everybody sees at the same time.
            effects.push(Effect::Tell(ClientPacket::PlayerDied {
                killer: attacker,
                direction,
            }));
        }
        effects
    }

    /// Applies what the host said. Packets about unknown players change nothing.
    pub fn hear(&mut self, packet: HostPacket) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.facts.hear(&packet) {
            self.follow_mode(&packet);
            effects.push(Effect::Mode(packet));
            return effects;
        }
        match packet {
            HostPacket::SpawnPlayer {
                player,
                position,
                number,
                streamer_mode,
                inventory,
            } => {
                self.spawn(player, position, number, streamer_mode, &mut effects);
                self.dress(player, &inventory);
            }
            HostPacket::SerializedInventory { player, inventory } => {
                self.dress(player, &inventory);
            }
            HostPacket::SpawnSpectator { player } => {
                if !self.spectators.contains(&player) {
                    self.spectators.push(player);
                    // `MoveCamera.StartSpectating` `0x136C990`: whoever has a body stays with
                    // it, also after death.
                    if player == self.me && self.own().is_none() {
                        effects.push(Effect::Watching);
                    }
                }
            }
            HostPacket::RespawnPlayer { player, position } => {
                self.respawn(player, position, &mut effects);
            }
            HostPacket::PlayerDied {
                player,
                killer,
                direction,
            } => {
                if let Some(dead) = self.players.get_mut(&player).filter(|p| p.alive) {
                    dead.alive = false;
                    dead.item = None;
                    if self.phase == ModeState::Playing && killer != player {
                        *self.facts.kills.entry(killer).or_default() += 1;
                    }
                    self.places = self.places.min(self.alive());
                    self.watched.remove(&player);
                    effects.push(Effect::Died {
                        player,
                        killer,
                        direction,
                    });
                }
            }
            HostPacket::FreezePlayers { frozen } => self.frozen = frozen,
            HostPacket::PlayerAnimation {
                player,
                animation,
                active,
            } => match animation.into() {
                PlayerAnimation::Crouch => {
                    if let Some(player) = self.other(player) {
                        player.crouching = active;
                    }
                }
                PlayerAnimation::Melee => self.swing(player, 1.0, &mut effects),
                PlayerAnimation::Other(_) => {}
            },
            HostPacket::PlayerActiveItem { player, item } => {
                if let Some(player) = self.players.get_mut(&player) {
                    player.item = (item >= 0).then_some(item);
                }
            }
            HostPacket::DamagePlayer {
                attacker,
                target,
                damage,
                direction,
                item,
            } => effects = self.hit(attacker, target, damage, direction, item),
            HostPacket::PunchPlayer {
                puncher,
                target,
                direction,
            } => {
                if target == self.me && self.is_alive() {
                    effects.push(Effect::Pushed {
                        velocity: direction.clamp_length_max(LONGEST_DIRECTION) * PUNCH_PUSH,
                    });
                }
                self.swing(puncher, PUNCH_SWING, &mut effects);
            }
            HostPacket::Interact { player, object } => {
                effects.push(match self.ground.remove(&object) {
                    Some(GroundItem { held, .. }) => Effect::ItemPickedUp { player, held },
                    None => Effect::Interacted { player, object },
                });
            }
            HostPacket::DropItem {
                player,
                item: number,
                object,
                ammo,
            } => {
                let owner = self.players.get(&player);
                if let Some(position) = owner.map(|player| player.body.position)
                    && item(number).is_some()
                {
                    let held = HeldItem {
                        item: number,
                        object,
                        ammo,
                    };
                    self.ground.insert(object, GroundItem { held, position });
                    effects.push(Effect::ItemDropped { object });
                }
            }
            HostPacket::ForceGiveItem {
                item: number,
                object,
            } => {
                if let Some(Item { ammo, .. }) = item(number) {
                    let held = HeldItem {
                        item: number,
                        object,
                        ammo,
                    };
                    effects.push(Effect::ItemGiven { held });
                }
            }
            HostPacket::ForceRemoveItem { object } => effects.push(Effect::ItemTaken { object }),
            HostPacket::UseItem {
                player,
                item: number,
                direction: aim,
                object,
            } => {
                let shown = self.players.get(&player).and_then(|player| player.item);
                let seen = if player == self.me {
                    number == SNOWBALL
                } else {
                    shown == Some(number)
                };
                if seen {
                    effects.push(Effect::ItemUsed {
                        player,
                        item: number,
                        aim,
                        object,
                    });
                }
            }
            HostPacket::PlayerPings { pings } => {
                for (player, ping) in pings {
                    if let Some(player) = self.players.get_mut(&player) {
                        player.ping = ping;
                    }
                }
            }
            HostPacket::SpectatingWho { spectator, target } => {
                if self.players.contains_key(&target) {
                    self.watched.insert(spectator, target);
                }
            }
            HostPacket::AllReadyPlayers { ready } => {
                for (player, ready) in ready {
                    self.set_ready(player, ready);
                }
                self.count_ready();
            }
            HostPacket::PlayerReady { player, ready } => {
                self.set_ready(player, ready);
                self.count_ready();
                if player == self.me {
                    effects.push(Effect::Ready(ready));
                }
            }
            HostPacket::SyncClock { seconds } => {
                if seconds.abs() <= LONGEST_CLOCK {
                    self.clock = seconds;
                }
            }
            HostPacket::GameModeTimer { seconds, state } => {
                let state = state.into();
                self.announced = Some(state);
                match (self.phase, state) {
                    (ModeState::Freeze, ModeState::Playing) => self.start(&mut effects),
                    (ModeState::Playing, ModeState::Ended) => self.end(&mut effects),
                    _ => {}
                }
                self.timer.set(seconds);
            }
            HostPacket::GameModeState { state } => match state.into() {
                ModeState::Playing => self.start(&mut effects),
                ModeState::Ended => self.end(&mut effects),
                _ => {}
            },
            // Some hosts say it twice when the last player goes, but the host's own time runs
            // from the first (`GameLoop.CheckGameOver` `0xE15680`).
            HostPacket::GameOver { .. } if self.phase == ModeState::GameOver => {}
            HostPacket::GameOver { winner, .. } => {
                self.end(&mut effects);
                self.phase = ModeState::GameOver;
                self.timer = Timer::start(GAME_OVER_SECONDS);
                effects.push(Effect::GameOver { winner });
            }
            _ => {}
        }
        effects
    }

    /// What a packet of the mode means for the round itself.
    fn follow_mode(&mut self, packet: &HostPacket) {
        let me = self.me;
        match (self.mode.kind, packet) {
            (ModeKind::FallingPlatforms, HostPacket::Pieces { count }) => {
                self.length = PlatformPlan {
                    platforms: (*count).clamp(0, MOST_PLATFORMS),
                    ..PlatformPlan::new(self.starters)
                }
                .seconds();
            }
            (
                ModeKind::HideAndSeek,
                HostPacket::MakeSeeker {
                    player,
                    seeker: true,
                },
            ) if *player == me => self.waits_for = SEEKER_WAIT,
            (ModeKind::BustlingButtons, HostPacket::ButtonPressed { player, .. })
                if *player == me =>
            {
                self.waits_for = BUTTON_WAIT;
            }
            (
                ModeKind::CrabFight,
                HostPacket::CrabAnimation {
                    animation: CRAB_DEATH,
                },
            ) => self.ends_in = Some(CRAB_DEATH_SECONDS),
            _ => {}
        }
    }

    /// Somebody else's entry, whose body follows messages.
    fn other(&mut self, player: PlayerId) -> Option<&mut Player> {
        if player == self.me {
            return None;
        }
        self.players.get_mut(&player)
    }

    fn dress(&mut self, player: PlayerId, inventory: &Blob) {
        if let Some(player) = self.players.get_mut(&player) {
            player.is_dressed |= !inventory.0.is_empty();
        }
    }

    /// `GameManager.SpawnPlayer` `0xE2A370`: a known player keeps the body they have.
    fn spawn(
        &mut self,
        id: PlayerId,
        position: Vec3,
        number: i32,
        streamer_mode: bool,
        effects: &mut Vec<Effect>,
    ) {
        if self.players.contains_key(&id) {
            return;
        }
        self.players.insert(
            id,
            Player {
                number,
                streamer_mode,
                is_dressed: false,
                alive: true,
                ready: self.early_ready.remove(&id).unwrap_or(false),
                crouching: false,
                item: None,
                ping: 0,
                body: RemoteBody::new(position),
            },
        );
        self.order.push(id);
        self.count_ready();
        if id == self.me {
            effects.push(Effect::Spawned { position });
        }
    }

    /// `GameManager.RespawnPlayer` `0xE29D70`.
    fn respawn(&mut self, id: PlayerId, position: Vec3, effects: &mut Vec<Effect>) {
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        player.alive = true;
        player.body.place(position);
        if id == self.me {
            self.health = FULL_HEALTH;
        }
        effects.push(Effect::Respawned {
            player: id,
            position,
        });
    }

    /// Somebody was hit or fell (`GameManager.PlayerTookDamage` `0xE29340`). Every game works
    /// out the damage of its own player only.
    fn hit(
        &mut self,
        attacker: PlayerId,
        target: PlayerId,
        damage: i32,
        direction: Vec3,
        number: i32,
    ) -> Vec<Effect> {
        let by_another = attacker != target;
        let direction = direction.clamp_length_max(LONGEST_DIRECTION);
        let (mut damage, direction) = match item(number) {
            // What the attacker claims does not count.
            Some(item) => (item.damage, direction * item.push),
            None if number < 0 && !by_another => (damage, direction),
            None => return Vec::new(),
        };
        if target != self.me || !self.is_alive() {
            return Vec::new();
        }
        if self.mode.kind == ModeKind::HideAndSeek && by_another {
            let seeker = self.facts.marked.contains(&target);
            damage = if seeker { 0 } else { damage * 3 };
        }
        let harmless = matches!(self.mode.kind, ModeKind::Waiting | ModeKind::KingOfTheHill);
        if self.phase != ModeState::Playing || harmless {
            damage = 0;
        } else if self.mode.kind == ModeKind::Race {
            damage = (damage as f32 * 0.4).round_ties_even() as i32;
        }
        if number == SNOWBALL {
            damage = self.snowball_damage(damage);
        }
        self.hurt(damage, direction, attacker, number)
    }

    /// Snowballs only hurt in Snow Brawl, and more when few play.
    fn snowball_damage(&self, damage: i32) -> i32 {
        match (self.mode.kind, self.starters) {
            _ if self.phase != ModeState::Playing => 0,
            (ModeKind::SnowBrawl, 0..5) => damage * 3,
            (ModeKind::SnowBrawl, 5..7) => damage * 2,
            (ModeKind::SnowBrawl, 7..13) => (damage as f32 * 1.5) as i32,
            (ModeKind::SnowBrawl, _) => damage,
            _ => 0,
        }
    }

    /// The damage that this player claims and sees when hitting `target` from `distance`
    /// away (`ItemMelee` `0x1421640`, `ItemGun` `0x1192820`, `ThrownSnowball`
    /// `0x172F680`). `hurtbox` is the factor of the part of the body that was hit. `None`
    /// when the hit does not count at all.
    pub fn hit_damage(
        &self,
        target: PlayerId,
        item: &Item,
        distance: f32,
        hurtbox: f32,
    ) -> Option<i32> {
        let damage = item.damage_at(distance);
        Some(match (item.slot, self.mode.kind) {
            (Slot::Throwable, _) => self.snowball_damage(item.damage),
            (Slot::Melee, ModeKind::HideAndSeek) if self.facts.marked.contains(&target) => {
                return None;
            }
            (Slot::Melee, ModeKind::HideAndSeek) => damage * 3,
            (Slot::Melee, ModeKind::KingOfTheHill) => 0,
            (Slot::Melee, _) => damage,
            _ => (damage as f32 * hurtbox) as i32,
        })
    }

    fn swing(&self, player: PlayerId, speed: f32, effects: &mut Vec<Effect>) {
        if player != self.me && self.players.get(&player).is_some_and(|p| p.alive) {
            effects.push(Effect::Swung { player, speed });
        }
    }

    fn set_ready(&mut self, id: PlayerId, ready: bool) {
        match self.players.get_mut(&id) {
            Some(player) => player.ready = ready,
            None => {
                self.early_ready.insert(id, ready);
            }
        }
    }

    /// The lobby's countdown is not sent: everybody works it out from the ready marks
    /// (`GameModeWaiting.UpdateLobbyTimer` `0x105C170`).
    fn count_ready(&mut self) {
        if self.mode.kind != ModeKind::Waiting {
            return;
        }
        let (ready, players) = self.ready_count();
        let enough = ready >= FEWEST_PLAYERS && ready as f32 >= READY_SHARE * players as f32;
        if !enough {
            self.timer.running = false;
        } else if ready == players || players >= self.rules.max_players {
            self.timer = Timer::start(SHORT_COUNTDOWN_SECONDS);
        } else if !self.timer.running {
            self.timer = Timer::start(COUNTDOWN_SECONDS);
        }
    }

    /// `GameMode.StartRound` `0x105CB90`. The freeze ends with its own packet.
    fn start(&mut self, effects: &mut Vec<Effect>) {
        if self.phase != ModeState::Freeze {
            return;
        }
        self.phase = ModeState::Playing;
        match self.mode.kind {
            // Known since the platforms were laid out.
            ModeKind::FallingPlatforms => {}
            ModeKind::BombTag => self.length = BombPlan::new(self.alive()).seconds,
            _ => self.length = self.mode.seconds(self.alive()),
        }
        self.timer = Timer::start(self.length);
        self.places = race_places(self.alive());
        let living = self.players.iter().filter(|(_, player)| player.alive);
        self.facts.start(self.mode.kind, living.map(|(&id, _)| id));
        effects.push(Effect::Phase(self.phase));
    }

    /// `GameMode.EndRound` `0x105C450`.
    fn end(&mut self, effects: &mut Vec<Effect>) {
        if matches!(self.phase, ModeState::Ended | ModeState::GameOver) {
            return;
        }
        self.phase = ModeState::Ended;
        self.facts.end();
        self.timer = Timer::start(ROUND_END_SECONDS);
        effects.push(Effect::Phase(self.phase));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: PlayerId = 10;
    const ANN: PlayerId = 20;
    const BOB: PlayerId = 30;
    const TAG: i32 = 4;

    fn spawn(player: PlayerId) -> HostPacket {
        HostPacket::SpawnPlayer {
            player,
            position: Vec3::new(player as f32, 2.0, 3.0),
            number: 1,
            streamer_mode: false,
            inventory: Blob(Vec::new()),
        }
    }

    fn round(mode: i32, players: &[PlayerId]) -> Round {
        let mut round = Round::new(ME, mode, players.len(), LobbyRules::default());
        for &player in players {
            round.hear(spawn(player));
        }
        round
    }

    fn died(player: PlayerId) -> HostPacket {
        HostPacket::PlayerDied {
            player,
            killer: NO_KILLER,
            direction: Vec3::NEG_Y,
        }
    }

    #[test]
    fn a_player_appears_once() {
        let mut round = round(TAG, &[]);
        assert_eq!(
            round.hear(spawn(ME)),
            [Effect::Spawned {
                position: Vec3::new(10.0, 2.0, 3.0)
            }]
        );
        assert_eq!(round.hear(spawn(ANN)), []);
        round.hear(died(ANN));
        assert_eq!(round.hear(spawn(ANN)), []);
        assert_eq!((round.players().count(), round.alive()), (2, 1));
        assert!(round.is_alive());
        round.left(ANN);
        assert_eq!(round.players().count(), 1);
    }

    #[test]
    fn a_body_falls_over_or_bursts() {
        const PRACTICE: i32 = 13;
        let practice = round(PRACTICE, &[ME, ANN]);
        assert_eq!(practice.remains(NO_KILLER), Some(Remains::Parts));
        assert_eq!(practice.remains(ANN), None);
        let round = round(TAG, &[ME, ANN]);
        assert_eq!(round.remains(NO_KILLER), Some(Remains::Parts));
        assert_eq!(round.remains(ANN), Some(Remains::Body));
        assert_eq!(round.remains(ME), Some(Remains::Body));
    }

    #[test]
    fn players_are_dressed_when_their_inventory_is_known() {
        let mut round = round(TAG, &[ME, ANN]);
        let is_dressed = |round: &Round| round.player(ANN).unwrap().is_dressed;
        let known = |inventory: Vec<u8>| HostPacket::SerializedInventory {
            player: ANN,
            inventory: Blob(inventory),
        };
        assert!(!is_dressed(&round));
        round.hear(known(Vec::new()));
        assert!(!is_dressed(&round));
        round.hear(known(vec![1, 2, 3]));
        assert!(is_dressed(&round));
    }

    #[test]
    fn packets_about_strangers_change_nothing() {
        let mut round = round(TAG, &[ME]);
        let direction = Vec3::X;
        for packet in [
            died(ANN),
            HostPacket::RespawnPlayer {
                player: ANN,
                position: Vec3::ZERO,
            },
            HostPacket::PlayerActiveItem {
                player: ANN,
                item: 4,
            },
            HostPacket::PlayerAnimation {
                player: ANN,
                animation: 1,
                active: true,
            },
            HostPacket::PunchPlayer {
                puncher: ANN,
                target: BOB,
                direction,
            },
            HostPacket::PlayerPings {
                pings: vec![(ANN, 5)],
            },
        ] {
            assert_eq!(round.hear(packet), []);
        }
        round.moved(ANN, Vec3::ONE);
        assert_eq!(round.players().count(), 1);
    }

    #[test]
    fn a_round_goes_through_its_phases_on_the_hosts_word() {
        let mut round = round(TAG, &[ME, ANN]);
        assert!(round.frozen());
        assert_eq!(round.seconds_left(), Some(11.0));
        assert_eq!(round.round_seconds(), 120.0, "the same for any players");
        // The own countdown ends without any effect.
        round.update(20.0);
        assert!(round.phase() == ModeState::Freeze && round.is_ahead());
        assert_eq!(
            round.hear(HostPacket::GameModeState { state: 1 }),
            [Effect::Phase(ModeState::Playing)]
        );
        assert!(round.frozen(), "the freeze ends with its own packet");
        round.hear(HostPacket::FreezePlayers { frozen: false });
        assert!(!round.frozen());
        round.update(10.0);
        assert_eq!(round.round_seconds(), 40.0);

        assert_eq!(
            round.hear(HostPacket::GameModeTimer {
                seconds: 7.0,
                state: 2
            }),
            [Effect::Phase(ModeState::Ended)]
        );
        assert_eq!(round.hear(HostPacket::GameModeState { state: 2 }), []);
        assert_eq!(
            round.hear(HostPacket::GameOver {
                winner: ANN,
                prize: 2_000_000
            }),
            [Effect::GameOver { winner: ANN }]
        );
        assert_eq!(round.hear(HostPacket::GameModeState { state: 2 }), []);
        assert_eq!(round.phase(), ModeState::GameOver);
        round.update(3.0);
        let again = HostPacket::GameOver {
            winner: BOB,
            prize: 1_000_000,
        };
        assert_eq!(round.hear(again), []);
        assert_eq!(round.seconds_left(), Some(GAME_OVER_SECONDS - 3.0));
    }

    #[test]
    fn a_late_player_learns_the_phase_from_the_timer() {
        let mut end = round(TAG, &[ANN]);
        end.hear(HostPacket::GameModeTimer {
            seconds: 4.0,
            state: 2,
        });
        assert!(end.phase() == ModeState::Freeze && !end.is_ahead());

        let mut late = round(TAG, &[ANN]);
        late.hear(HostPacket::GameModeTimer {
            seconds: 33.0,
            state: 1,
        });
        assert_eq!(late.phase(), ModeState::Playing);
        assert_eq!(late.seconds_left(), Some(33.0));
        late.hear(HostPacket::GameModeTimer {
            seconds: -1.0,
            state: 1,
        });
        assert_eq!(late.seconds_left(), Some(33.0));
        late.hear(HostPacket::GameModeTimer {
            seconds: -2.0,
            state: 1,
        });
        assert_eq!(late.seconds_left(), None);
    }

    #[test]
    fn the_lobby_counts_down_when_enough_are_ready() {
        let mut lobby = round(WAITING_ROOM, &[ME, ANN, BOB]);
        assert!(!lobby.frozen());
        let ready = |player, ready| HostPacket::PlayerReady { player, ready };
        assert_eq!(lobby.hear(ready(ME, true)), [Effect::Ready(true)]);
        assert_eq!(lobby.seconds_left(), None);
        lobby.hear(ready(ANN, true));
        assert_eq!(lobby.seconds_left(), Some(20.0));
        lobby.update(5.0);
        lobby.hear(ready(ANN, true));
        assert_eq!(lobby.seconds_left(), Some(15.0));
        lobby.hear(ready(BOB, true));
        assert_eq!(lobby.seconds_left(), Some(3.0));
        lobby.hear(ready(BOB, false));
        lobby.hear(ready(ANN, false));
        assert_eq!(lobby.seconds_left(), None);
    }

    #[test]
    fn ready_marks_can_arrive_before_the_players() {
        let mut lobby = round(WAITING_ROOM, &[]);
        lobby.hear(HostPacket::AllReadyPlayers {
            ready: vec![(ANN, true), (BOB, false)],
        });
        for player in [ME, ANN, BOB] {
            lobby.hear(spawn(player));
        }
        assert_eq!(lobby.ready_count(), (1, 3));
        // The mark goes with the player, also when no body has come yet.
        const CAT: PlayerId = 40;
        lobby.hear(HostPacket::PlayerReady {
            player: CAT,
            ready: true,
        });
        lobby.left(CAT);
        lobby.hear(spawn(CAT));
        assert_eq!(lobby.ready_count(), (1, 4));
    }

    #[test]
    fn damage_pushes_and_kills_once() {
        let mut round = round(TAG, &[ME, ANN]);
        let direction = Vec3::new(3.0, 0.0, 0.0);
        assert_eq!(
            round.hurt(40, direction, ANN, 4),
            [
                Effect::Pushed {
                    velocity: -direction
                },
                Effect::Hurt {
                    damage: 40,
                    item: 4
                }
            ]
        );
        assert_eq!(round.health(), 60);
        let effects = round.hurt(9999, Vec3::NEG_Y, ME, -2);
        assert_eq!(
            effects.last(),
            Some(&Effect::Tell(ClientPacket::PlayerDied {
                killer: ME,
                direction: Vec3::NEG_Y
            }))
        );
        assert_eq!(round.hurt(10, Vec3::NEG_Y, ME, -2), []);
        assert!(round.is_alive(), "until the host says otherwise");
        assert_eq!(round.hear(died(ME)).len(), 1);
        assert_eq!(round.hear(died(ME)), []);
        round.hear(HostPacket::RespawnPlayer {
            player: ME,
            position: Vec3::ZERO,
        });
        assert_eq!((round.is_alive(), round.health()), (true, FULL_HEALTH));
    }

    #[test]
    fn absurd_numbers_from_a_host_do_no_harm() {
        let mut round = round(TAG, &[ME, ANN]);
        round.hear(HostPacket::GameModeState { state: 1 });
        round.hear(HostPacket::SyncClock { seconds: -0.2 });
        round.hear(HostPacket::SyncClock { seconds: 1e30 });
        assert_eq!(round.clock(), -0.2);
        for packet in [
            HostPacket::PunchPlayer {
                puncher: ANN,
                target: ME,
                direction: Vec3::splat(f32::MAX),
            },
            HostPacket::DamagePlayer {
                attacker: ANN,
                target: ME,
                damage: 0,
                direction: Vec3::splat(-1e30),
                item: 4,
            },
            HostPacket::DamagePlayer {
                attacker: ME,
                target: ME,
                damage: i32::MIN,
                direction: Vec3::splat(1e30),
                item: -2,
            },
        ] {
            for effect in round.hear(packet) {
                if let Effect::Pushed { velocity } = effect {
                    assert!(velocity.length() <= 41.01, "{velocity}");
                }
            }
        }
        assert!(round.is_alive());
    }

    #[test]
    fn weapons_do_their_own_damage_and_only_while_the_round_runs() {
        let hit = |attacker, target, item| HostPacket::DamagePlayer {
            attacker,
            target,
            damage: 9999,
            direction: Vec3::X,
            item,
        };
        let hurt = |effects: Vec<Effect>| {
            effects.into_iter().find_map(|effect| match effect {
                Effect::Hurt { damage, .. } => Some(damage),
                _ => None,
            })
        };
        const BAT: i32 = 4;
        let mut round = round(TAG, &[ME, ANN]);
        assert_eq!(hurt(round.hear(hit(ANN, ME, BAT))), Some(0));
        round.hear(HostPacket::GameModeState { state: 1 });
        assert_eq!(
            round.hear(hit(ANN, ME, BAT)),
            [
                Effect::Pushed {
                    velocity: Vec3::new(-41.0, 0.0, 0.0)
                },
                Effect::Hurt {
                    damage: 12,
                    item: BAT
                }
            ]
        );
        assert_eq!(hurt(round.hear(hit(ANN, ME, SNOWBALL))), Some(0));
        assert_eq!(round.hear(hit(ME, ANN, BAT)), []);
        assert_eq!(
            round.hear(hit(ANN, ME, -2)),
            [],
            "the world only hurts itself"
        );
        assert_eq!(round.hear(hit(ANN, ME, 99)), []);
        assert_eq!(hurt(round.hear(hit(ME, ME, -2))), Some(9999));
    }

    #[test]
    fn seekers_cannot_be_hurt_and_hiders_die_quickly() {
        const HIDE_AND_SEEK: i32 = 5;
        let mut round = round(HIDE_AND_SEEK, &[ME, ANN]);
        round.hear(HostPacket::GameModeState { state: 1 });
        let stab = HostPacket::DamagePlayer {
            attacker: ANN,
            target: ME,
            damage: 0,
            direction: Vec3::ZERO,
            item: 7,
        };
        round.hear(stab.clone());
        assert_eq!(round.health(), 100 - 36);
        let seek = HostPacket::MakeSeeker {
            player: ME,
            seeker: true,
        };
        assert_eq!(round.hear(seek.clone()), [Effect::Mode(seek)]);
        round.hear(stab);
        assert_eq!(round.health(), 100 - 36);
    }

    #[test]
    fn new_seekers_and_whoever_presses_a_button_have_to_wait() {
        let seek = |player| HostPacket::MakeSeeker {
            player,
            seeker: true,
        };
        let press = |player| HostPacket::ButtonPressed { player, button: 2 };
        for (mode, packets, seconds) in [
            (5, [seek(ANN), seek(ME)], SEEKER_WAIT),
            (12, [press(ANN), press(ME)], BUTTON_WAIT),
        ] {
            let mut round = round(mode, &[ME, ANN]);
            round.hear(HostPacket::FreezePlayers { frozen: false });
            let [other, own] = packets;
            round.hear(other);
            assert!(!round.frozen());
            round.hear(own);
            round.update(seconds - 0.1);
            assert!(round.frozen());
            round.update(0.2);
            assert!(!round.frozen());
        }
    }

    #[test]
    fn everybody_counts_points_and_the_host_corrects_them() {
        const HAT_KING: i32 = 10;
        let mut round = round(HAT_KING, &[ME, ANN, BOB]);
        round.hear(HostPacket::GiveHat { to: ANN, from: 0 });
        round.update(1.0);
        round.hear(HostPacket::GameModeState { state: 1 });
        round.update(1.1);
        let score = |round: &Round, player| round.facts().scores.get(&player).copied();
        assert_eq!(score(&round, ANN), Some(4));
        assert_eq!(score(&round, ME), Some(0));
        round.hear(HostPacket::GiveHat { to: ME, from: ANN });
        round.update(0.5);
        assert_eq!((score(&round, ANN), score(&round, ME)), (Some(4), Some(2)));
        round.hear(HostPacket::HatScores {
            scores: vec![(ANN, 7)],
        });
        assert_eq!((score(&round, ANN), score(&round, ME)), (Some(7), Some(2)));
    }

    #[test]
    fn the_crabs_death_ends_the_round_without_a_packet() {
        const CRAB_FIGHT: i32 = 18;
        let mut round = round(CRAB_FIGHT, &[ME, ANN]);
        round.hear(HostPacket::GameModeState { state: 1 });
        round.hear(HostPacket::CrabAnimation { animation: 5 });
        assert_eq!(round.update(2.9), []);
        assert_eq!(round.update(0.2), [Effect::Phase(ModeState::Ended)]);
        assert_eq!(round.update(3.0), []);
    }

    #[test]
    fn a_punch_moves_only_its_target() {
        let mut round = round(TAG, &[ME, ANN, BOB]);
        let punch = |puncher, target| HostPacket::PunchPlayer {
            puncher,
            target,
            direction: Vec3::X,
        };
        assert_eq!(
            round.hear(punch(ANN, ME)),
            [
                Effect::Pushed {
                    velocity: Vec3::new(10.0, 0.0, 0.0)
                },
                Effect::Swung {
                    player: ANN,
                    speed: 1.6
                }
            ]
        );
        assert_eq!(round.hear(punch(ME, BOB)), []);
        assert_eq!(round.hear(punch(BOB, 0)).len(), 1);
    }

    #[test]
    fn spectators_go_through_the_living_players() {
        const CAT: PlayerId = 40;
        let mut round = round(TAG, &[BOB, ANN, CAT, ME]);
        round.hear(died(ME));
        assert_eq!(round.next_to_watch(None, true), Some((0, BOB)));
        assert_eq!(round.next_to_watch(Some(0), true), Some((1, ANN)));
        assert_eq!(round.next_to_watch(Some(2), true), Some((0, BOB)));
        assert_eq!(round.next_to_watch(Some(0), false), Some((2, CAT)));
        // The neighbours of a dead player follow, not the first in the list.
        round.hear(died(ANN));
        assert_eq!(round.next_to_watch(Some(1), false), Some((0, BOB)));
        assert_eq!(round.next_to_watch(Some(1), true), Some((0, BOB)));
        round.hear(died(CAT));
        round.hear(died(BOB));
        assert_eq!(round.next_to_watch(Some(0), true), None);
    }

    #[test]
    fn a_spectator_is_where_the_watched_player_is() {
        let mut round = round(TAG, &[ME, ANN]);
        round.hear(HostPacket::SpawnSpectator { player: BOB });
        let at = |round: &Round| round.whereabouts([ANN, BOB, 99].into_iter());
        let ann = Vec3::new(20.0, 2.0, 3.0);
        assert_eq!(
            at(&round),
            [
                (ANN, Whereabouts::Playing(ann)),
                (BOB, Whereabouts::Elsewhere),
                (99, Whereabouts::Elsewhere),
            ]
        );
        round.hear(HostPacket::SpectatingWho {
            spectator: BOB,
            target: ANN,
        });
        assert_eq!(at(&round)[1], (BOB, Whereabouts::Watching(ann)));
        // Nobody can watch somebody who does not exist.
        round.hear(HostPacket::SpectatingWho {
            spectator: BOB,
            target: 99,
        });
        assert_eq!(at(&round)[1], (BOB, Whereabouts::Watching(ann)));
        // The dead stay where they died until they watch somebody.
        round.hear(spawn(40));
        round.hear(died(40));
        let dead = |round: &Round| round.whereabouts([40].into_iter())[0].1;
        let grave = Vec3::new(40.0, 2.0, 3.0);
        assert_eq!(dead(&round), Whereabouts::Playing(grave));
        round.hear(HostPacket::SpectatingWho {
            spectator: 40,
            target: ANN,
        });
        assert_eq!(dead(&round), Whereabouts::Playing(ann));
    }

    #[test]
    fn whoever_has_a_body_does_not_become_a_spectator() {
        let spectator = || HostPacket::SpawnSpectator { player: ME };
        let mut late = round(TAG, &[ANN]);
        assert_eq!(late.hear(spectator()), [Effect::Watching]);
        assert_eq!(late.hear(spectator()), []);
        let mut playing = round(TAG, &[ME, ANN]);
        assert_eq!(playing.hear(spectator()), []);
        assert!(playing.is_alive());
    }
}
