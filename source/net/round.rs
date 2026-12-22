//! The round that the host runs, as this player knows it: who plays, who watches, who is
//! alive and how much time is left (`GameManager`, `PlayerManager`, `GameMode`).
//!
//! What lasts is a value that can be read at any time, such as [`Round::players`]. What
//! happens in one moment is an [`Effect`]. Positions and angles keep the axes of the packets;
//! the game turns them into its own (`net::convert`).

use super::movement::{OwnMovement, RemoteBody, Whereabouts};
use super::packet::{ClientPacket, HostPacket, ModeState, PlayerAnimation, PlayerId};
use super::tables::{ModeKind, NetMode, WAITING_ROOM, net_mode};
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

/// Somebody who has a body in this round, dead or alive.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    /// Shown in front of the name: the place in the host's list, starting at 1.
    pub number: i32,
    /// The name must not be shown.
    pub streamer_mode: bool,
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

/// Something that happens in one moment.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// The host has to hear this.
    Tell(ClientPacket),
    /// This player has a body from now on and appears here.
    Spawned { position: Vec3 },
    /// This player has no body in this round and watches the others.
    Watching,
    /// A dead player is back, at this place.
    Respawned { player: PlayerId, position: Vec3 },
    Died {
        player: PlayerId,
        /// [`NO_KILLER`] for falls, explosions and the rules.
        killer: PlayerId,
        direction: Vec3,
    },
    /// Add this to this player's velocity.
    Pushed { velocity: Vec3 },
    /// This player lost health; `item` is negative when the world did it.
    Hurt { damage: i32, item: i32 },
    /// Somebody else swings their arm, this many times as fast as the animation.
    Swung { player: PlayerId, speed: f32 },
    /// A line for the chat window.
    Said {
        player: PlayerId,
        name: String,
        text: String,
    },
    /// This player's own ready button worked.
    Ready(bool),
    /// Somebody used an object of the map.
    Interacted { player: PlayerId, object: i32 },
    /// A new phase of the round has begun. [`Round::alive`] tells how many are left.
    Phase(ModeState),
    /// The last round is over. The winner is 0 when nobody is left.
    GameOver { winner: PlayerId },
    /// Show this player on the win screen.
    Winner { winner: PlayerId, prize: u64 },
}

/// `MyTimer`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Timer {
    left: f32,
    running: bool,
}

impl Timer {
    fn start(seconds: f32) -> Self {
        Self {
            left: seconds,
            running: true,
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

    /// Whether the time is up now.
    fn run(&mut self, seconds: f32) -> bool {
        if !self.running || self.left <= 0.0 {
            return false;
        }
        self.left = (self.left - seconds).max(0.0);
        self.running = self.left > 0.0;
        !self.running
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
    timer: Timer,
    /// Players who started this round.
    starters: usize,
    frozen: bool,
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
            timer: if free_play {
                Timer::default()
            } else {
                Timer::start(FREEZE_SECONDS)
            },
            starters,
            frozen: !free_play,
            health: FULL_HEALTH,
            clock: 0.0,
        }
    }

    pub fn me(&self) -> PlayerId {
        self.me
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

    pub fn alive(&self) -> usize {
        self.players.values().filter(|player| player.alive).count()
    }

    pub fn spectators(&self) -> &[PlayerId] {
        &self.spectators
    }

    pub fn phase(&self) -> ModeState {
        self.phase
    }

    /// Players can look around but not move.
    pub fn frozen(&self) -> bool {
        self.frozen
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

    /// The big clock: the length of the round before it starts, then the time that is left
    /// (`GameModeTimer.SlowUpdate` `0x10432D0`).
    pub fn round_seconds(&self) -> f32 {
        match self.phase {
            ModeState::Freeze => self.mode.seconds(self.starters),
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
            player.body.look(own.yaw, own.pitch);
        }
    }

    /// Where the lobby members are, for [`super::movement::MovementSender`].
    pub fn whereabouts(
        &self,
        members: impl Iterator<Item = PlayerId>,
    ) -> Vec<(PlayerId, Whereabouts)> {
        let position = |id: &PlayerId| self.players.get(id).map(|player| player.body.position);
        members
            .map(|id| {
                let watching = self.watched.get(&id).and_then(position);
                let at = match (position(&id), watching) {
                    (Some(at), _) => Whereabouts::Playing(at),
                    (None, Some(at)) => Whereabouts::Watching(at),
                    (None, None) => Whereabouts::Elsewhere,
                };
                (id, at)
            })
            .collect()
    }

    /// The next player to watch after `current` in either direction
    /// (`MoveCamera.SpectateToggle` `0x136FFC0`).
    pub fn next_to_watch(&self, current: Option<PlayerId>, forward: bool) -> Option<PlayerId> {
        let living: Vec<PlayerId> = self
            .players()
            .filter(|(_, player)| player.alive)
            .map(|(id, _)| id)
            .collect();
        let place = living.iter().position(|id| Some(*id) == current);
        let last = living.len().checked_sub(1)?;
        let next = match (place, forward) {
            (None, _) => 0,
            (Some(place), true) => (place + 1) % living.len(),
            (Some(place), false) => place.checked_sub(1).unwrap_or(last),
        };
        living.get(next).copied()
    }

    /// One drawn frame.
    pub fn update(&mut self, seconds: f32) {
        for (&id, player) in &mut self.players {
            if id != self.me {
                player.body.turn(seconds);
            }
        }
        // `ServerClock.Update` `0x1037CF0`.
        if self.phase != ModeState::Freeze || self.mode.kind == ModeKind::Practice {
            self.clock += seconds;
        }
        // Only the host acts when the time is up; everybody else waits for its word.
        self.timer.run(seconds);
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
        self.health -= damage;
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
        match packet {
            HostPacket::SpawnPlayer {
                player,
                position,
                number,
                streamer_mode,
                ..
            } => self.spawn(player, position, number, streamer_mode, &mut effects),
            HostPacket::SpawnSpectator { player } => {
                if !self.spectators.contains(&player) {
                    self.spectators.push(player);
                    if player == self.me {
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
            HostPacket::PunchPlayer {
                puncher,
                target,
                direction,
            } => {
                if target == self.me && self.is_alive() {
                    effects.push(Effect::Pushed {
                        velocity: direction * PUNCH_PUSH,
                    });
                }
                self.swing(puncher, PUNCH_SWING, &mut effects);
            }
            HostPacket::ChatMessage { sender, name, text } => {
                effects.push(Effect::Said {
                    player: sender,
                    name,
                    text,
                });
            }
            HostPacket::Interact { player, object } => {
                effects.push(Effect::Interacted { player, object });
            }
            HostPacket::PlayerPings { pings } => {
                for (player, ping) in pings {
                    if let Some(player) = self.players.get_mut(&player) {
                        player.ping = ping;
                    }
                }
            }
            HostPacket::SpectatingWho { spectator, target } => {
                self.watched.insert(spectator, target);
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
            HostPacket::SyncClock { seconds } => self.clock = seconds,
            HostPacket::GameModeTimer { seconds, state } => {
                match (self.phase, state.into()) {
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
            HostPacket::GameOver { winner, .. } => {
                self.end(&mut effects);
                self.phase = ModeState::GameOver;
                self.timer = Timer::start(GAME_OVER_SECONDS);
                effects.push(Effect::GameOver { winner });
            }
            HostPacket::ShowWinner { winner, prize } => {
                effects.push(Effect::Winner { winner, prize });
            }
            _ => {}
        }
        effects
    }

    /// Somebody else's entry, whose body follows messages.
    fn other(&mut self, player: PlayerId) -> Option<&mut Player> {
        if player == self.me {
            return None;
        }
        self.players.get_mut(&player)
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
        // The host counts its living players again, except in the two modes that prepare
        // something for the planned length.
        let players = match self.mode.kind {
            ModeKind::BombTag | ModeKind::FallingPlatforms => self.starters,
            _ => self.alive(),
        };
        self.timer = Timer::start(self.mode.seconds(players));
        effects.push(Effect::Phase(self.phase));
    }

    /// `GameMode.EndRound` `0x105C450`.
    fn end(&mut self, effects: &mut Vec<Effect>) {
        if matches!(self.phase, ModeState::Ended | ModeState::GameOver) {
            return;
        }
        self.phase = ModeState::Ended;
        self.timer = Timer::start(ROUND_END_SECONDS);
        effects.push(Effect::Phase(self.phase));
    }
}

#[cfg(test)]
mod tests {
    use super::super::wire::Blob;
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
        assert_eq!(round.round_seconds(), 50.0);
        // The own countdown ends without any effect.
        round.update(20.0);
        assert_eq!(round.phase(), ModeState::Freeze);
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
    }

    #[test]
    fn a_late_player_learns_the_phase_from_the_timer() {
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
        let mut round = round(TAG, &[BOB, ANN, ME]);
        round.hear(died(ME));
        assert_eq!(round.next_to_watch(None, true), Some(BOB));
        assert_eq!(round.next_to_watch(Some(BOB), true), Some(ANN));
        assert_eq!(round.next_to_watch(Some(ANN), true), Some(BOB));
        assert_eq!(round.next_to_watch(Some(BOB), false), Some(ANN));
        round.hear(died(BOB));
        assert_eq!(round.next_to_watch(Some(BOB), true), Some(ANN));
        round.hear(died(ANN));
        assert_eq!(round.next_to_watch(Some(ANN), true), None);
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
        assert_eq!(
            round.hear(HostPacket::SpawnSpectator { player: ME }),
            [Effect::Watching]
        );
    }
}
