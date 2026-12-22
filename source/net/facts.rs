//! What the current game mode has told everybody so far: who is tagged, which stones hold,
//! who has how many points. The same for players and for the host, whose rules read it too.

use super::packet::{HostPacket, PlayerId};
use super::tables::ModeKind;
use std::collections::BTreeMap;

/// `GameModeButtons`: five buttons, one of which is deadly.
pub const BUTTONS: i32 = 5;

/// What the dealer of Bustling Buttons is doing ([`HostPacket::ButtonState`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonState {
    /// The pressed button was harmless.
    Harmless,
    /// The pressed button was the deadly one.
    Deadly,
    /// The current player has to press now.
    Choose,
    /// All buttons are up again.
    Reset,
}

impl ButtonState {
    fn read(state: i32) -> Option<Self> {
        Some(match state {
            0 => Self::Harmless,
            1 => Self::Deadly,
            2 => Self::Choose,
            3 => Self::Reset,
            _ => return None,
        })
    }
}

impl From<ButtonState> for i32 {
    fn from(state: ButtonState) -> Self {
        match state {
            ButtonState::Harmless => 0,
            ButtonState::Deadly => 1,
            ButtonState::Choose => 2,
            ButtonState::Reset => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModeFacts {
    /// Tagged players, the bomber, the seekers, or everybody with a hat. Whoever has two
    /// hats is here twice.
    pub marked: Vec<PlayerId>,
    /// Points in King of The Hill and Hat King.
    pub scores: BTreeMap<PlayerId, i32>,
    /// Teams in Tile Drive.
    pub teams: BTreeMap<PlayerId, i32>,
    /// The team of every coloured tile.
    pub tiles: BTreeMap<i32, i32>,
    /// Stepping Stones that hold.
    pub solid_stones: Vec<i32>,
    /// Pieces of The Floor Is Lava that are still there, in the order of their creation.
    pub platforms: Vec<i32>,
    /// Nobody may move.
    pub red_light: bool,
    /// The lights are out.
    pub dark: bool,
    /// Whose turn it is in Bustling Buttons and who is next.
    pub turn: Option<(PlayerId, PlayerId)>,
    pub buttons: Option<ButtonState>,
    /// Buttons that are down.
    pub pressed: Vec<i32>,
    /// `0..=100`.
    pub crab_health: f32,
    pub crab_difficulty: i32,
    pub crab_target: PlayerId,
}

impl Default for ModeFacts {
    fn default() -> Self {
        Self {
            marked: Vec::new(),
            scores: BTreeMap::new(),
            teams: BTreeMap::new(),
            tiles: BTreeMap::new(),
            solid_stones: Vec::new(),
            platforms: Vec::new(),
            red_light: false,
            dark: false,
            turn: None,
            buttons: None,
            pressed: Vec::new(),
            crab_health: 100.0,
            crab_difficulty: 0,
            crab_target: 0,
        }
    }
}

impl ModeFacts {
    /// Remembers what `packet` says. Returns whether it is about the mode at all.
    pub(super) fn hear(&mut self, packet: &HostPacket) -> bool {
        match packet {
            HostPacket::RedLight { red, .. } => self.red_light = *red,
            HostPacket::GlassPieces { pieces } => self.solid_stones.clone_from(pieces),
            HostPacket::TagPlayer { tagger, tagged } => self.pass(*tagger, *tagged),
            // There is only one bomb at a time.
            HostPacket::SetBomber { to, .. } => self.marked = vec![*to],
            HostPacket::GiveHat { to, from } => self.pass(*from, *to),
            HostPacket::MakeSeeker { player, seeker } => {
                self.marked.retain(|id| id != player);
                if *seeker {
                    self.marked.push(*player);
                }
            }
            HostPacket::ToggleLights { on } => self.dark = !on,
            HostPacket::Pieces { count } => self.platforms = (0..=*count).collect(),
            // The number is a place among the pieces that are left (`0x1736840`).
            HostPacket::PieceFall { piece } => {
                if let Some(index) = usize::try_from(*piece).ok()
                    && index < self.platforms.len()
                {
                    self.platforms.remove(index);
                }
            }
            HostPacket::KingScores { scores } | HostPacket::HatScores { scores } => {
                self.scores.extend(scores.iter().copied());
            }
            HostPacket::TileTeams { teams } => self.teams = teams.iter().copied().collect(),
            HostPacket::TileUpdates { tiles } => self.tiles.extend(tiles.iter().copied()),
            HostPacket::ButtonNextPlayer { player, next } => {
                self.turn = Some((*player, *next));
            }
            HostPacket::ButtonPressed { button, .. } => self.pressed.push(*button),
            HostPacket::ButtonState { state } => {
                self.buttons = ButtonState::read(*state);
                if self.buttons == Some(ButtonState::Reset) {
                    self.pressed.clear();
                }
            }
            HostPacket::CrabHealth { health } => self.crab_health = *health,
            HostPacket::CrabDifficulty { difficulty } => self.crab_difficulty = *difficulty,
            HostPacket::CrabTarget { player } => self.crab_target = *player,
            HostPacket::StrobeLights
            | HostPacket::GameModeAlert { .. }
            | HostPacket::SpawnBoulder { .. }
            | HostPacket::StandoffUpdate { .. }
            | HostPacket::StandoffToggle { .. }
            | HostPacket::FallingBlocks { .. }
            | HostPacket::BlockCrush { .. }
            | HostPacket::CrabAttack { .. }
            | HostPacket::CrabAnimation { .. } => {}
            _ => return false,
        }
        true
    }

    /// The freeze is over: everybody begins with no points (`GameModeKing.OnFreezeOver`
    /// `0x13AE210`, `GameModeHat.OnFreezeOver` `0xFF46C0`).
    pub(super) fn start(&mut self, kind: ModeKind, living: impl Iterator<Item = PlayerId>) {
        if kind.counts_points() {
            self.scores.extend(living.map(|player| (player, 0)));
        }
    }

    /// Each of these players gets a point.
    pub(super) fn score(&mut self, players: &[PlayerId]) {
        for &player in players {
            *self.scores.entry(player).or_default() += 1;
        }
    }

    /// A player who left takes their mark and their points along.
    pub(super) fn forget(&mut self, player: PlayerId) {
        self.marked.retain(|&id| id != player);
        self.scores.remove(&player);
        self.teams.remove(&player);
    }

    /// A mark goes from one player to another. It comes from nobody at the start.
    fn pass(&mut self, from: PlayerId, to: PlayerId) {
        if let Some(place) = self.marked.iter().position(|&id| id == from) {
            self.marked.remove(place);
        }
        self.marked.push(to);
    }
}

/// Rounds a share of the players like `Mathf.RoundToInt`: halves go to the even number.
pub(super) fn share(players: usize, ratio: f32) -> usize {
    (players as f32 * ratio).round_ties_even() as usize
}

/// How a round of Bomb Tag goes for this many living players
/// (`GameModeBombTag.OnFreezeOver` `0x134B9B0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BombPlan {
    pub bombs: usize,
    /// Seconds until a bomb explodes.
    pub fuse: f32,
    /// Length of the round.
    pub seconds: f32,
}

impl BombPlan {
    /// Seconds between an explosion and the next bomb.
    pub const PAUSE: f32 = 3.0;
    const MOST_BOMBS: usize = 6;

    pub fn new(players: usize) -> Self {
        let fuse = match players {
            0..6 => 35.0,
            6..9 => 30.0,
            9..16 => 20.0,
            _ => 15.0,
        };
        let bombs = match players {
            3 | 4 => 2,
            _ => share(players, 0.33),
        };
        Self {
            bombs: bombs.min(Self::MOST_BOMBS),
            fuse,
            seconds: (Self::PAUSE + fuse) * bombs as f32 + 2.0,
        }
    }
}

/// The platforms of The Floor Is Lava (`GameModeFallingPlatforms` `0x1734020` and
/// `0x1734250`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlatformPlan {
    /// Platforms around the one in the middle.
    pub platforms: i32,
    /// This many stay until the end.
    pub left_over: i32,
}

impl PlatformPlan {
    /// Seconds between two falling platforms.
    pub const PERIOD: f32 = 1.5;

    pub fn new(players: usize) -> Self {
        let players = i32::try_from(players).unwrap_or(i32::MAX / 4);
        Self {
            platforms: players * if players > 12 { 3 } else { 4 },
            left_over: match players {
                2 | 3 => 1,
                4 | 5 => 2,
                _ => players,
            },
        }
    }

    /// Length of the round.
    pub fn seconds(&self) -> f32 {
        (self.platforms - self.left_over + 1) as f32 * Self::PERIOD
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_go_from_one_player_to_the_next() {
        let mut facts = ModeFacts::default();
        for (tagger, tagged) in [(0, 5), (0, 6), (5, 7)] {
            assert!(facts.hear(&HostPacket::TagPlayer { tagger, tagged }));
        }
        assert_eq!(facts.marked, [6, 7]);
        facts.forget(6);
        assert_eq!(facts.marked, [7]);
        assert!(!facts.hear(&HostPacket::FreezePlayers { frozen: true }));
    }

    #[test]
    fn falling_platforms_are_counted_among_the_rest() {
        let mut facts = ModeFacts::default();
        facts.hear(&HostPacket::Pieces { count: 4 });
        for piece in [1, 1, 9] {
            facts.hear(&HostPacket::PieceFall { piece });
        }
        assert_eq!(facts.platforms, [0, 3, 4]);
    }

    #[test]
    fn round_lengths_depend_on_the_players() {
        let bombs: Vec<(usize, f32)> = [2, 3, 5, 8, 12, 30]
            .map(BombPlan::new)
            .map(|plan| (plan.bombs, plan.seconds))
            .to_vec();
        assert_eq!(
            bombs,
            [
                (1, 40.0),
                (2, 78.0),
                (2, 78.0),
                (3, 101.0),
                (4, 94.0),
                (6, 182.0)
            ]
        );
        let lava = [2, 5, 12, 13].map(|players| PlatformPlan::new(players).seconds());
        assert_eq!(lava, [12.0, 28.5, 55.5, 40.5]);
    }
}
