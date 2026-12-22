//! King of The Hill, Hat King and Tile Drive: the players with the least are out.

use super::super::super::clock::Repeat;
use super::super::super::facts::share;
use super::super::super::packet::{HostPacket, ModeState, PlayerId};
use super::super::super::tables::ModeKind;
use super::super::{Host, World};
use super::Rules;
use bevy::math::Vec3;
use std::collections::BTreeMap;

/// `GameModeKing.SendScoreUpdate` `0x13B7EB0`.
const SCORES: f64 = 5.0;
/// `TileManager` `0x13651F0`.
const TILES: f64 = 3.0;

/// The points themselves are in the round's `ModeFacts`, because every game counts them.
pub(in super::super) struct Points {
    send: Repeat,
}

impl Points {
    pub fn new(now: f64) -> Self {
        Self {
            send: Repeat::after(now, SCORES),
        }
    }
}

pub(in super::super) struct Tiles {
    /// Tiles that have changed their colour since the last packet.
    changed: BTreeMap<i32, i32>,
    send: Repeat,
}

impl Tiles {
    pub fn new(now: f64) -> Self {
        Self {
            changed: BTreeMap::new(),
            send: Repeat::after(now, TILES),
        }
    }
}

/// `GameModeKing` `0x13ADFD0`.
fn losers(players: usize) -> usize {
    match players {
        0 | 1 => 0,
        2 => 1,
        3 => 2,
        4 | 5 => 3,
        _ => share(players, 0.3),
    }
}

impl Host {
    pub(super) fn run_points(&mut self) {
        let now = self.now;
        if let Rules::Points(points) = &mut self.rules
            && points.send.is_due(now)
        {
            self.send_points();
        }
    }

    pub(super) fn send_points(&mut self) {
        let Some(facts) = self.round.as_ref().map(|round| round.facts()) else {
            return;
        };
        let scores = facts.scores.iter().map(|(&id, &score)| (id, score));
        let scores = scores.collect();
        let packet = if self.kind() == ModeKind::HatKing {
            HostPacket::HatScores { scores }
        } else {
            HostPacket::KingScores { scores }
        };
        self.tell_all(&packet);
    }

    /// Players with the same score stay or go together (`0x13AE4B0`).
    pub(super) fn eliminate_lowest(&mut self) {
        let mut left = losers(self.living().len());
        while left > 0 {
            let Some(facts) = self.round.as_ref().map(|round| round.facts()) else {
                return;
            };
            let score = |player: &PlayerId| facts.scores.get(player).copied().unwrap_or(0);
            let living = self.living();
            let Some(lowest) = living.iter().map(score).min() else {
                return;
            };
            let group: Vec<PlayerId> = living
                .iter()
                .copied()
                .filter(|player| score(player) == lowest)
                .collect();
            if group.len() > left {
                return;
            }
            left -= group.len();
            for player in group {
                self.eliminate(player, Vec3::ZERO);
            }
        }
    }

    /// `GameModeHat.OnFreezeOver` `0xFF46C0`.
    pub(super) fn hand_out_hats(&mut self) {
        let players = self.bodies();
        let hats = match players {
            3 => 1,
            5 => 2,
            _ => share(players, 0.5),
        };
        for to in self.draw_living(hats) {
            self.tell_all(&HostPacket::GiveHat { to, from: 0 });
        }
    }

    /// The hat of a dead player flies to somebody else, who may already have one. The dead
    /// one stays in the list, where nobody counts them (`0xFF4E60`).
    pub(super) fn pass_hat_on(&mut self, dead: PlayerId) {
        if !self.is_marked(dead) {
            return;
        }
        if let [to] = self.draw_living(1)[..] {
            self.tell_all(&HostPacket::GiveHat { to, from: 0 });
        }
    }

    /// `GameModeTileDrive.OnFreezeOver` `0x11F7990`.
    pub(super) fn form_tile_teams(&mut self) {
        let living = self.living();
        let players = living.len();
        let count = match players {
            0..3 => 2,
            _ if players.is_multiple_of(3) => 3,
            _ if players % 4 <= players % 3 => 4,
            _ => 3,
        };
        let teams = living.into_iter().zip((0..count).cycle()).collect();
        self.tell_all(&HostPacket::TileTeams { teams });
    }

    /// Whoever steps on a tile paints it in the colour of the team.
    pub(super) fn run_tiles(&mut self, world: &dyn World) {
        if self.phase() == ModeState::Playing {
            for player in self.living() {
                self.paint_tile(player, world);
            }
        }
        let now = self.now;
        let Rules::Tiles(tiles) = &mut self.rules else {
            return;
        };
        if tiles.send.is_due(now) {
            let tiles = std::mem::take(&mut tiles.changed).into_iter().collect();
            self.send_all(&HostPacket::TileUpdates { tiles });
        }
    }

    fn paint_tile(&mut self, player: PlayerId, world: &dyn World) {
        let tile = self.position(player).and_then(|at| world.tile(at));
        let (Some(tile), Some(round)) = (tile, &self.round) else {
            return;
        };
        let facts = round.facts();
        let Some(&team) = facts.teams.get(&player) else {
            return;
        };
        if facts.tiles.get(&tile) == Some(&team) {
            return;
        }
        if let Rules::Tiles(tiles) = &mut self.rules {
            tiles.changed.insert(tile, team);
        }
        let tiles = vec![(tile, team)];
        self.follow(&HostPacket::TileUpdates { tiles });
    }

    /// `GameModeTileDrive.OnRoundOver` `0x11F7B60`.
    pub(super) fn eliminate_smallest_team(&mut self) {
        let Some(facts) = self.round.as_ref().map(|round| round.facts()) else {
            return;
        };
        let teams = facts.teams.clone();
        let count = teams.values().max().map_or(0, |last| last + 1);
        let painted = |team: &i32| facts.tiles.values().filter(|owner| *owner == team).count();
        let Some(loser) = (0..count).min_by_key(painted) else {
            return;
        };
        for player in self.living() {
            if teams.get(&player) == Some(&loser) {
                self.eliminate(player, Vec3::ZERO);
            }
        }
    }
}
