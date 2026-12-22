//! The Floor Is Lava, Death From Above and Block Drop: the map itself removes players.

use super::super::super::facts::{PlatformPlan, share};
use super::super::super::packet::{HostPacket, ModeState, PlayerId};
use super::super::super::tables::ModeKind;
use super::super::{Host, SpawnArea};
use super::{Rules, take_due};
use fastrand::Rng;

/// Blocks fall from the same number on every computer.
const SEEDS: i32 = 69_420;

/// `GameModeFallingPlatforms`.
pub(in super::super) struct Platforms {
    plan: PlatformPlan,
    fallen: i32,
    falls_at: Option<f64>,
    /// Platforms on which nobody has appeared yet.
    free: Vec<usize>,
}

impl Platforms {
    pub fn new(players: usize) -> Self {
        let plan = PlatformPlan::new(players);
        Self {
            plan,
            fallen: 0,
            falls_at: None,
            free: (0..=usize::try_from(plan.platforms).unwrap_or(0)).collect(),
        }
    }

    /// `PiecesManager.GetRandomSpawnPoint` `0x1808AA0`.
    pub fn free_place(&mut self, random: &mut Rng) -> SpawnArea {
        if self.free.is_empty() {
            return SpawnArea::Platform(0);
        }
        let index = random.usize(..self.free.len());
        SpawnArea::Platform(self.free.swap_remove(index))
    }
}

/// `GameModeDeathFromAbove` and `GameModeBlockDrop`.
#[derive(Default)]
pub(in super::super) struct Blocks {
    /// The round is nearly over when only this many live.
    survivors: usize,
    /// Cells without a block in Death From Above.
    holes: i32,
    speed: f32,
    drops_at: Option<f64>,
    /// Who hears about the current drop, and when.
    warnings: Vec<(f64, PlayerId)>,
    seed: i32,
    warned_speed: f32,
}

/// How many the blocks shall catch (`0x182E560` and `0x1475FC0`).
fn victims(kind: ModeKind, players: usize) -> usize {
    match (kind, players) {
        (_, 0 | 1) => 0,
        (_, 2) => 1,
        (_, 3) | (ModeKind::DeathFromAbove, 4) => 2,
        (_, 4 | 5) => 3,
        _ => share(players, 0.3),
    }
}

/// Free cells in the first drop (`0x182FDC0`).
fn first_holes(players: usize) -> i32 {
    let players = i32::try_from(players).unwrap_or(i32::MAX / 8);
    players
        * match players {
            ..3 => 8,
            3..5 => 6,
            5..9 => 3,
            _ => 2,
        }
}

/// `0x182F000`.
fn fewer_holes(holes: i32) -> i32 {
    let loss = match holes {
        ..7 => 1,
        7..17 => 2,
        17..26 => 3,
        26..41 => 5,
        _ => 8,
    };
    (holes - loss).max(1)
}

impl Host {
    /// How many platforms every game has to build.
    pub(super) fn pieces_packet(&self) -> Option<HostPacket> {
        match &self.rules {
            Rules::Platforms(platforms) => {
                let count = platforms.plan.platforms;
                Some(HostPacket::Pieces { count })
            }
            _ => None,
        }
    }

    pub(super) fn plan_falling(&mut self) {
        let first = self.now + f64::from(PlatformPlan::PERIOD);
        if let Rules::Platforms(platforms) = &mut self.rules {
            platforms.falls_at = Some(first);
        }
    }

    /// `SendFallPiece` `0x1736840`.
    pub(super) fn run_falling(&mut self) {
        let standing = self
            .round
            .as_ref()
            .map_or(0, |round| round.facts().platforms.len());
        let (now, playing) = (self.now, self.phase() == ModeState::Playing);
        let Rules::Platforms(platforms) = &mut self.rules else {
            return;
        };
        let due = platforms.falls_at.is_some_and(|due| now >= due);
        if !playing || !due || standing == 0 {
            return;
        }
        platforms.fallen += 1;
        let more = platforms.plan.left_over < platforms.plan.platforms - platforms.fallen;
        platforms.falls_at = more.then_some(now + f64::from(PlatformPlan::PERIOD));
        let piece = self.random.usize(..standing);
        let piece = i32::try_from(piece).unwrap_or(0);
        self.tell_all(&HostPacket::PieceFall { piece });
    }

    /// `0x182EA30`.
    pub(super) fn plan_blocks(&mut self) {
        let players = self.living().len();
        let above = self.kind() == ModeKind::DeathFromAbove;
        self.rules = Rules::Blocks(Blocks {
            survivors: players - victims(self.kind(), players),
            holes: first_holes(players),
            speed: if above { 1.2 } else { 1.1 },
            ..Blocks::default()
        });
        self.drop_blocks();
    }

    /// Plans who hears when about the next drop (`0x182E6D0` and `0x1476140`).
    fn drop_blocks(&mut self) {
        let above = self.kind() == ModeKind::DeathFromAbove;
        let seed = self.random.i32(0..SEEDS);
        let now = self.now;
        let early: Vec<(PlayerId, f64)> = self
            .present
            .iter()
            .map(|&(player, _)| (player, self.head_start(player)))
            .collect();
        let Rules::Blocks(blocks) = &mut self.rules else {
            return;
        };
        let speed = blocks.speed;
        let delay = 1.0 / f64::from(speed);
        let round_trips = if above { 2.0 } else { 1.0 };
        blocks.warnings = early
            .into_iter()
            .map(|(player, early)| (now + (delay - round_trips * early).max(0.0), player))
            .collect();
        (blocks.seed, blocks.warned_speed) = (seed, speed);
        if above {
            blocks.holes = fewer_holes(blocks.holes);
            blocks.speed = (speed + 0.09).min(2.5);
            // Down in two steps, a rest on the ground and up again (`0xF8BBD0`).
            blocks.drops_at = Some(now + delay + 8.05 / f64::from(speed));
        } else {
            blocks.speed = (speed + 0.02).min(3.0);
            blocks.drops_at = Some(now + 1.5 / f64::from(blocks.speed));
        }
    }

    pub(super) fn run_blocks(&mut self) {
        let above = self.kind() == ModeKind::DeathFromAbove;
        let (now, playing) = (self.now, self.phase() == ModeState::Playing);
        let Rules::Blocks(blocks) = &mut self.rules else {
            return;
        };
        if !playing {
            blocks.drops_at = None;
            blocks.warnings.clear();
            return;
        }
        let (speed, seed) = (blocks.warned_speed, blocks.seed);
        let packet = if above {
            let holes = blocks.holes;
            HostPacket::FallingBlocks { holes, speed, seed }
        } else {
            HostPacket::BlockCrush { speed, seed }
        };
        let drops = blocks.drops_at.is_some_and(|due| now >= due);
        for player in take_due(&mut blocks.warnings, now) {
            self.send(player, &packet);
        }
        if drops {
            self.drop_blocks();
        }
    }

    /// Enough players are gone (`0x182EE20` and `0x1477680`).
    pub(super) fn check_blocks(&mut self) {
        let last_seconds = if self.kind() == ModeKind::DeathFromAbove {
            5.0
        } else {
            1.0
        };
        let Rules::Blocks(blocks) = &self.rules else {
            return;
        };
        if self.phase() == ModeState::Playing
            && self.living().len() <= blocks.survivors
            && self.seconds_left() > last_seconds
        {
            self.set_time_left(last_seconds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_leave_less_room_every_time() {
        assert_eq!([2, 4, 8, 20].map(first_holes), [16, 24, 24, 40]);
        let mut holes = first_holes(20);
        let mut drops = 0;
        while holes > 1 {
            holes = fewer_holes(holes);
            drops += 1;
        }
        assert_eq!((holes, drops), (1, 16));
        let caught = |kind| [1, 2, 3, 4, 5, 10].map(|players| victims(kind, players));
        assert_eq!(caught(ModeKind::DeathFromAbove), [0, 1, 2, 2, 3, 3]);
        assert_eq!(caught(ModeKind::BlockDrop), [0, 1, 2, 3, 3, 3]);
    }
}
