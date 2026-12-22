//! The rules of every game mode, as the host judges them. Each file has the modes that work
//! alike; this one calls them at the right moments.
//!
//! What everybody knows, such as who is tagged, is in the round's `ModeFacts`. A [`Rules`]
//! value only has what the host keeps to itself.

mod buttons;
mod falling;
mod fights;
mod goals;
mod points;
mod roles;

use super::super::facts::race_places;
use super::super::items::{BAT, BOMB, STICK};
use super::super::packet::{HostPacket, ModeState, PlayerId};
use super::super::tables::ModeKind;
use super::{Host, World};
use bevy::math::Vec3;
use buttons::Buttons;
use falling::{Blocks, Platforms};
use fights::{Crab, LightsOut, Teams};
use goals::RedLight;
use points::{Points, Tiles};
use roles::Bombs;

/// `GameServer` coroutine `0xF799F0`: a dead player in Practice comes back after this.
const PRACTICE_RESPAWN: f64 = 2.0;

#[derive(Default)]
pub(super) enum Rules {
    /// The lobby and modes that remember nothing besides the facts.
    #[default]
    Simple,
    RedLight(RedLight),
    /// King of The Hill and Hat King.
    Points(Points),
    BombTag(Bombs),
    /// The players who hide.
    HideAndSeek(Vec<PlayerId>),
    LightsOut(LightsOut),
    Platforms(Platforms),
    Tiles(Tiles),
    /// How many reach the goal.
    Race(usize),
    Buttons(Buttons),
    /// Death From Above and Block Drop.
    Blocks(Blocks),
    /// The round ends when only this many are left.
    SnowBrawl(usize),
    DodgeBall(Teams),
    Crab(Crab),
    /// Dead players and when they come back.
    Practice(Vec<(f64, PlayerId)>),
}

impl Rules {
    pub fn new(kind: ModeKind, now: f64, players: usize) -> Self {
        match kind {
            ModeKind::RedLightGreenLight => Self::RedLight(RedLight::new(now)),
            ModeKind::KingOfTheHill | ModeKind::HatKing => Self::Points(Points::new(now)),
            ModeKind::BombTag => Self::BombTag(Bombs::default()),
            ModeKind::HideAndSeek => Self::HideAndSeek(Vec::new()),
            ModeKind::LightsOut => Self::LightsOut(LightsOut::default()),
            ModeKind::FallingPlatforms => Self::Platforms(Platforms::new(players)),
            ModeKind::TileDrive => Self::Tiles(Tiles::new(now)),
            ModeKind::Race => Self::Race(race_places(players)),
            ModeKind::BustlingButtons => Self::Buttons(Buttons::default()),
            ModeKind::DeathFromAbove | ModeKind::BlockDrop => Self::Blocks(Blocks::default()),
            ModeKind::SnowBrawl => Self::SnowBrawl(0),
            ModeKind::DodgeBall => Self::DodgeBall(Teams::default()),
            ModeKind::CrabFight => Self::Crab(Crab::default()),
            ModeKind::Practice => Self::Practice(Vec::new()),
            ModeKind::Waiting | ModeKind::SteppingStones | ModeKind::Tag => Self::Simple,
        }
    }
}

impl Host {
    /// The map has just been built.
    pub(in super::super) fn prepare_mode(&mut self) {
        if let Some(pieces) = self.pieces_packet() {
            self.follow(&pieces);
        }
    }

    /// A player has built the map (`ServerHandle.GameModeLoaded` `0xBEA870`).
    pub(in super::super) fn mode_loaded_by(&mut self, player: PlayerId) {
        if let Some(pieces) = self.pieces_packet() {
            self.send(player, &pieces);
        }
    }

    /// The freeze ends (`OnFreezeOver`).
    pub(in super::super) fn start_mode(&mut self) {
        match self.kind() {
            ModeKind::RedLightGreenLight => self.plan_red_light(),
            ModeKind::KingOfTheHill => self.give_everybody(BAT),
            ModeKind::SteppingStones => self.show_stones(),
            ModeKind::Tag => self.tag_first_players(),
            ModeKind::HideAndSeek => self.choose_seekers(),
            ModeKind::BombTag => self.plan_bombs(),
            ModeKind::LightsOut => self.plan_darkness(),
            ModeKind::FallingPlatforms => self.plan_falling(),
            ModeKind::TileDrive => self.form_tile_teams(),
            ModeKind::HatKing => self.hand_out_hats(),
            ModeKind::Race => self.limit_race(),
            ModeKind::BustlingButtons => self.open_buttons(),
            ModeKind::DeathFromAbove | ModeKind::BlockDrop => self.plan_blocks(),
            ModeKind::SnowBrawl => self.plan_brawl(),
            ModeKind::CrabFight => self.plan_crab(),
            ModeKind::Waiting | ModeKind::Practice | ModeKind::DodgeBall => {}
        }
    }

    /// Tells everybody which side they are on (`OnFreezeOverAlert`).
    pub(in super::super) fn alert_roles(&mut self) {
        if !matches!(
            self.kind(),
            ModeKind::Tag | ModeKind::BombTag | ModeKind::HideAndSeek
        ) {
            return;
        }
        for player in self.living() {
            let alert = self.is_marked(player).into();
            self.send(player, &HostPacket::GameModeAlert { alert });
        }
    }

    /// One frame.
    pub(in super::super) fn run_mode(&mut self, world: &mut dyn World) {
        let mut safe = self.living();
        safe.retain(|&player| self.position(player).is_some_and(|at| world.is_safe(at)));
        if let Some(round) = &mut self.round {
            round.set_safe(safe);
        }
        match self.kind() {
            ModeKind::RedLightGreenLight => self.run_red_light(world),
            ModeKind::KingOfTheHill | ModeKind::HatKing => self.run_points(),
            ModeKind::BombTag => self.run_bombs(),
            ModeKind::LightsOut => self.run_darkness(),
            ModeKind::FallingPlatforms => self.run_falling(),
            ModeKind::TileDrive => self.run_tiles(world),
            ModeKind::Race => self.run_boulders(),
            ModeKind::BustlingButtons => self.run_buttons(),
            ModeKind::DeathFromAbove | ModeKind::BlockDrop => self.run_blocks(),
            ModeKind::DodgeBall => self.revive_team(world),
            ModeKind::CrabFight => self.run_crab(world),
            ModeKind::Practice => self.respawn_in_practice(world),
            _ => {}
        }
        if self.loops.goal.is_due(self.now)
            && self.phase() == ModeState::Playing
            && self.goal_reached()
        {
            self.finish_round();
        }
    }

    /// Whether a round that has a goal is over, looked at twice in a second.
    fn goal_reached(&self) -> bool {
        let living = self.living();
        let marked = |player: &PlayerId| self.is_marked(*player);
        let safe = living
            .iter()
            .filter(|&&player| self.is_safe(player))
            .count();
        match (self.kind(), &self.rules) {
            (ModeKind::RedLightGreenLight | ModeKind::SteppingStones, _) => safe == living.len(),
            (ModeKind::Tag, _) => !living.iter().any(marked),
            (_, Rules::HideAndSeek(hiders)) => {
                !living.iter().any(marked) || !living.iter().any(|id| hiders.contains(id))
            }
            (_, Rules::Race(places)) => safe >= *places,
            _ => false,
        }
    }

    /// The round is over: the mode removes whoever has lost (`OnRoundOver`).
    pub(in super::super) fn end_mode(&mut self) {
        match self.kind() {
            ModeKind::RedLightGreenLight => {
                self.turn_statue_away();
                self.eliminate_unsafe();
            }
            ModeKind::SteppingStones | ModeKind::Race => self.eliminate_unsafe(),
            ModeKind::KingOfTheHill | ModeKind::HatKing => self.eliminate_lowest(),
            ModeKind::Tag | ModeKind::HideAndSeek => {
                for player in self.living() {
                    if self.is_marked(player) {
                        self.eliminate(player, Vec3::ZERO);
                    }
                }
                self.take_all_items();
            }
            ModeKind::LightsOut => self.take_all_items(),
            ModeKind::TileDrive => self.eliminate_smallest_team(),
            ModeKind::DodgeBall => self.eliminate_losing_side(),
            _ => {}
        }
    }

    /// The whole game is over (`OnGameOver`).
    pub(in super::super) fn stop_mode(&mut self) {
        match self.kind() {
            ModeKind::RedLightGreenLight => self.turn_statue_away(),
            ModeKind::KingOfTheHill | ModeKind::HatKing => self.send_points(),
            _ => {}
        }
    }

    /// Somebody has died, whatever the reason.
    pub(in super::super) fn player_died(&mut self, player: PlayerId, killer: PlayerId) {
        match self.kind() {
            ModeKind::HideAndSeek => self.reward_seeker(player, killer),
            ModeKind::HatKing => self.pass_hat_on(player),
            ModeKind::Practice => {
                let due = self.now + PRACTICE_RESPAWN;
                if let Rules::Practice(dead) = &mut self.rules {
                    dead.push((due, player));
                }
            }
            _ => {}
        }
        self.player_gone(player);
    }

    /// Somebody has died or left.
    pub(in super::super) fn player_gone(&mut self, player: PlayerId) {
        match self.kind() {
            ModeKind::BombTag => self.bomber_gone(player),
            ModeKind::Race => self.limit_race(),
            ModeKind::DeathFromAbove | ModeKind::BlockDrop => self.check_blocks(),
            ModeKind::SnowBrawl => self.check_brawl(),
            ModeKind::DodgeBall => self.check_sides(),
            _ => {}
        }
    }

    /// A weapon has hit somebody (`GameServer.CheckHit` `0x126A040`).
    pub(in super::super) fn hit(&mut self, attacker: PlayerId, target: PlayerId, item: i32) {
        let passes = self.is_marked(attacker) && !self.is_marked(target) && attacker != target;
        match self.kind() {
            ModeKind::Tag if passes && item == STICK => self.pass_tag(attacker, target),
            ModeKind::BombTag if passes && item == BOMB => self.pass_bomb(attacker, target),
            _ => {}
        }
    }

    /// `GameServer.CheckPush`.
    pub(in super::super) fn punched(&mut self, puncher: PlayerId, target: PlayerId) {
        let known = self.position(target).is_some();
        if self.kind() == ModeKind::HatKing
            && known
            && !self.is_marked(puncher)
            && self.is_marked(target)
        {
            let (to, from) = (puncher, target);
            self.tell_all(&HostPacket::GiveHat { to, from });
        }
    }

    fn respawn_in_practice(&mut self, world: &mut dyn World) {
        let now = self.now;
        let Rules::Practice(dead) = &mut self.rules else {
            return;
        };
        for player in take_due(dead, now) {
            self.respawn(player, world);
        }
    }

    fn is_marked(&self, player: PlayerId) -> bool {
        self.round
            .as_ref()
            .is_some_and(|round| round.facts().marked.contains(&player))
    }

    fn eliminate_unsafe(&mut self) {
        for player in self.living() {
            if !self.is_safe(player) {
                self.eliminate(player, Vec3::ZERO);
            }
        }
    }

    /// `GameServer.ForceGiveAllWeapon` `0x126A680`.
    fn give_everybody(&mut self, item: i32) {
        for player in self.living() {
            self.give(player, item);
        }
    }

    /// Different living players, drawn at random.
    fn draw_living(&mut self, count: usize) -> Vec<PlayerId> {
        let mut players = self.living();
        self.random.shuffle(&mut players);
        players.truncate(count);
        players
    }

    fn between(&mut self, lowest: f32, highest: f32) -> f32 {
        lowest + self.random.f32() * (highest - lowest)
    }

    /// Seconds by which a packet for this player goes out earlier, so that it arrives in time.
    fn head_start(&self, player: PlayerId) -> f64 {
        let ping = self.members.get(player).map_or(0, |member| member.ping);
        if player == self.me {
            0.0
        } else {
            f64::from(ping) / 1000.0
        }
    }

    fn seconds_left(&self) -> f32 {
        self.round
            .as_ref()
            .and_then(|round| round.seconds_left())
            .unwrap_or(0.0)
    }
}

/// Takes out everything whose time has come, in the order in which it was planned.
fn take_due<T: Copy>(planned: &mut Vec<(f64, T)>, now: f64) -> Vec<T> {
    let due = planned
        .iter()
        .filter(|(time, _)| *time <= now)
        .map(|(_, what)| *what)
        .collect();
    planned.retain(|(time, _)| *time > now);
    due
}
