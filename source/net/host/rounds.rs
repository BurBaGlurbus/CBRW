//! From the lobby through one round after the other to the winner (`GameLoop`, `GameMode`,
//! `GameModeWaiting`, `LoadingScreen`).

use super::super::lobby::{STATE_LOBBY, STATE_PLAYING, key};
use super::super::packet::{HostPacket, LoadingState, ModeState, PlayerId};
use super::super::round::{NO_KILLER, ROUND_END_SECONDS, Round};
use super::super::tables::{DORM, ModeKind, WAITING_ROOM};
use super::items::Objects;
use super::modes::Rules;
use super::{Host, RoundLoops, Stage, World};
use bevy::math::Vec3;

/// `ServerConfig.loadTimeBeforeKicked`: seconds after this host has loaded the map.
const LOAD_LIMIT: f64 = 10.0;
/// The winner's scene fades in and stays (`WinManager.Start` `0x14251E0`).
const WIN_SCREEN: f64 = 0.5 + 11.0;
/// `WinManager.pricePool` per player.
const PRIZE_PER_PLAYER: u64 = 1_000_000;

impl Host {
    /// Everybody loads this map (`ServerSend.LoadMap`).
    pub(super) fn load(&mut self, map: i32, mode: i32) {
        if let Some(round) = self.round.take() {
            self.starters = round.alive();
        }
        (self.map, self.mode) = (map, mode);
        self.stage = Stage::Loading;
        self.load_limit = None;
        self.load_time_over = false;
        self.early.clear();
        for member in self.members.all_mut() {
            (member.loading, member.loaded) = (false, false);
            member.in_scene = false;
        }
        self.send_all(&HostPacket::LoadMap { map, mode });
    }

    /// The world of the map that this host's own client was told to enter exists now
    /// (`GameManager.Start` `0xE2A7C0`). Call it before the client's `scene_started`.
    pub fn scene_started(&mut self, world: &dyn World) {
        if self.stage != Stage::Loading {
            return;
        }
        for member in self.members.all_mut() {
            member.inventory.take_everything();
        }
        self.stage = Stage::InRound;
        self.unstepped = 0.0;
        self.loops = RoundLoops::new(self.now);
        self.objects = Objects::new(world.objects());
        self.round = Some(Round::new(
            self.me,
            self.mode,
            self.starters,
            self.lobby_rules,
        ));
        self.rules = Rules::new(self.kind(), self.now, self.starters);
        self.prepare_mode();
    }

    /// A player's computer has loaded the map (`ServerHandle.LoadingRequestEnterGame`
    /// `0xBEB2C0`).
    pub(super) fn asked_to_enter(&mut self, player: PlayerId) {
        let late = self.load_time_over;
        if let Some(member) = self.members.get_mut(player) {
            if late && !member.loaded {
                member.takes_part = false;
            }
            member.loaded = true;
        }
        let own = player == self.me;
        if own && self.load_limit.is_none() {
            self.load_limit = Some(self.now + LOAD_LIMIT);
        }
        let somebody_loads = self
            .members
            .all()
            .any(|member| member.takes_part && !member.loaded);
        let answer = if self.stage != Stage::InRound && !own {
            let state = LoadingState::WaitingForHost.into();
            HostPacket::LoadingState { state }
        } else if self.started && somebody_loads {
            let state = LoadingState::WaitingForPlayers.into();
            HostPacket::LoadingState { state }
        } else {
            HostPacket::EnterGame
        };
        self.send(player, &answer);
    }

    /// Lets everybody in when the slowest computers take too long (`LoadingScreen.Update`
    /// `0x12AE680`). Whoever has not even begun to load watches.
    pub(super) fn open_after_limit(&mut self) {
        if self.load_time_over || self.load_limit.is_none_or(|limit| self.now < limit) {
            return;
        }
        self.load_time_over = true;
        for member in self.members.all_mut() {
            member.takes_part &= member.loading;
        }
        self.send_all(&HostPacket::EnterGame);
    }

    /// The clock of the current phase has run out (`GameMode.Update` `0x105D330`).
    pub(super) fn phase_over(&mut self) {
        match (self.kind(), self.phase()) {
            (ModeKind::Waiting, _) => self.start_games(),
            (_, ModeState::Freeze) => self.start_round(),
            (_, ModeState::Playing) => {
                self.end_round();
                let state = ModeState::Ended.into();
                self.send_all(&HostPacket::GameModeState { state });
                self.check_game_over();
            }
            (_, ModeState::Ended) => self.next_round(),
            _ if self.winner != 0 && !self.living().is_empty() => self.show_winner(),
            _ => self.back_to_lobby(),
        }
    }

    /// Enough players are ready (`GameLoop.StartGames` `0xE16180`).
    fn start_games(&mut self) {
        self.choice.refill();
        for member in self.members.all_mut() {
            member.takes_part = true;
        }
        self.prize = self.living().len() as u64 * PRIZE_PER_PLAYER;
        self.started = true;
        self.next_round();
        self.changed_data.push((key::STATE, STATE_PLAYING.into()));
    }

    /// `GameLoop.NextGame` `0xE15AA0`.
    fn next_round(&mut self) {
        let living = self.living();
        if self.kind() != ModeKind::Waiting {
            // Players who should have taken part but never appeared watch from now on.
            let round = self.round.as_ref();
            for member in self.members.all_mut() {
                member.takes_part &= round.is_some_and(|round| round.player(member.id).is_some());
            }
        }
        for member in self.members.all_mut() {
            member.inventory.take_everything();
        }
        let (map, mode) = self.choice.next(living.len(), &mut self.random);
        self.load(map, mode);
    }

    /// The freeze is over (`GameMode.StartRound` `0x105CB90`).
    fn start_round(&mut self) {
        let state = ModeState::Playing.into();
        let begin = HostPacket::GameModeState { state };
        self.follow(&begin);
        self.start_mode();
        self.tell_all(&HostPacket::FreezePlayers { frozen: false });
        self.sync_clocks();
        self.alert_roles();
        self.send_all(&begin);
        self.check_game_over();
    }

    /// Ends the round here, with everything that the mode does then. The caller tells the
    /// others (`GameMode.EndRound` `0x105C450`).
    pub(super) fn end_round(&mut self) {
        if matches!(self.phase(), ModeState::Ended | ModeState::GameOver) {
            return;
        }
        let state = ModeState::Ended.into();
        self.follow(&HostPacket::GameModeState { state });
        self.end_mode();
    }

    /// The goal of the mode is reached before the time is up.
    pub(super) fn finish_round(&mut self) {
        self.end_round();
        self.send_all(&HostPacket::GameModeTimer {
            seconds: ROUND_END_SECONDS,
            state: ModeState::Ended.into(),
        });
    }

    /// Changes the clock of the running phase for everybody.
    pub(super) fn set_time_left(&mut self, seconds: f32) {
        let state = self.phase().into();
        self.tell_all(&HostPacket::GameModeTimer { seconds, state });
    }

    /// `GameLoop.CheckGameOver` `0xE15680`.
    pub(super) fn check_game_over(&mut self) {
        let phase = self.phase();
        if !self.started
            || self.round.is_none()
            || self.kind() == ModeKind::Waiting
            || matches!(phase, ModeState::Freeze | ModeState::GameOver)
        {
            return;
        }
        match self.living()[..] {
            [] => self.game_over(0),
            [_] if phase == ModeState::Playing => {
                if !lasts_to_the_end(self.kind()) {
                    self.end_round();
                    let survivor = self.living().first().copied();
                    self.game_over(survivor.unwrap_or(0));
                }
            }
            [survivor] if self.may_end_alone() => self.game_over(survivor),
            _ => {}
        }
    }

    fn game_over(&mut self, winner: PlayerId) {
        // An elimination at the end of the round may have come first.
        if self.phase() == ModeState::GameOver {
            return;
        }
        let ended = self.phase() == ModeState::Ended;
        let prize = self.prize;
        let packet = HostPacket::GameOver { winner, prize };
        self.winner = winner;
        self.follow(&packet);
        if !ended {
            self.end_mode();
        }
        self.stop_mode();
        self.send_all(&packet);
    }

    fn show_winner(&mut self) {
        let (winner, prize) = (self.winner, self.prize);
        self.send_all(&HostPacket::ShowWinner { winner, prize });
        self.stage = Stage::WinScreen(self.now + WIN_SCREEN);
        self.round = None;
    }

    /// `GameLoop.RestartLobby` `0xE15F50`.
    pub(super) fn back_to_lobby(&mut self) {
        self.choice.refill();
        self.started = false;
        self.winner = 0;
        self.changed_data.push((key::STATE, STATE_LOBBY.into()));
        self.load(DORM, WAITING_ROOM);
    }

    /// Somebody dies and drops everything (`GameServer.PlayerDied` `0x126B2E0`).
    pub(super) fn kill(&mut self, player: PlayerId, killer: PlayerId, direction: Vec3) {
        self.announce_death(player, killer, direction);
        if !self.kind().keeps_items() && self.position(player).is_some() {
            self.drop_everything(player);
        }
    }

    /// Everybody sees the death, and the rules follow it.
    pub(super) fn announce_death(&mut self, player: PlayerId, killer: PlayerId, direction: Vec3) {
        let Some(round) = &self.round else {
            return;
        };
        let Some(alive) = round.player(player).map(|player| player.alive) else {
            return;
        };
        let packet = HostPacket::PlayerDied {
            player,
            killer,
            direction,
        };
        self.follow(&packet);
        if alive {
            self.check_game_over();
        }
        self.player_died(player, killer);
        self.send_all(&packet);
        let frozen = self.phase() == ModeState::Freeze;
        if let Some(member) = self.members.get_mut(player).filter(|_| !frozen) {
            member.takes_part = false;
        }
    }

    /// The rules remove a player.
    pub(super) fn eliminate(&mut self, player: PlayerId, direction: Vec3) {
        self.kill(player, NO_KILLER, direction);
    }
}

/// `GameModeData.waitForRoundOver`: the last player still has to survive until the end.
fn lasts_to_the_end(kind: ModeKind) -> bool {
    matches!(
        kind,
        ModeKind::Waiting
            | ModeKind::RedLightGreenLight
            | ModeKind::SteppingStones
            | ModeKind::FallingPlatforms
            | ModeKind::Race
            | ModeKind::BustlingButtons
            | ModeKind::Practice
            | ModeKind::BlockDrop
            | ModeKind::DodgeBall
            | ModeKind::CrabFight
    )
}
