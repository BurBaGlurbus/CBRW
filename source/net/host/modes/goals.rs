//! Red Light Green Light, Stepping Stones and Race: players have to reach a place in time.

use super::super::super::clock::Repeat;
use super::super::super::facts::share;
use super::super::super::packet::{HostPacket, ModeState, PlayerId};
use super::super::{Host, World};
use super::{Rules, take_due};
use bevy::math::Vec3;
use std::collections::BTreeMap;

/// `GameModeRedLight`: seconds in which the statue turns, less with every green light.
const REACTION: f32 = 1.0;
const REACTION_LOSS: f32 = 0.04;
const SHORTEST_REACTION: f32 = 0.3;
const GREEN_REACTION: f32 = 0.5;
/// The statue looks for players who move by more than this, in metres and radians.
const SCAN: f64 = 0.25;
const MOVEMENT: f32 = 0.7;
const TURN: f32 = 30.0 * std::f32::consts::PI / 180.0;

/// Lava Climb: boulders roll down (`BoulderController` `0x17382E0`).
const BOULDER_MAP: i32 = 54;
const BOULDER_SPAWNERS: i32 = 3;

pub(in super::super) struct RedLight {
    reaction: f32,
    /// Who hears about the next red light, and when.
    warnings: Vec<(f64, PlayerId)>,
    /// While the statue looks: from when, until when.
    look: Option<(f64, f64)>,
    scan: Repeat,
    /// Position and view of everybody the statue has seen since it turned.
    seen: BTreeMap<PlayerId, (Vec3, Vec3)>,
}

impl RedLight {
    pub fn new(now: f64) -> Self {
        Self {
            reaction: REACTION,
            warnings: Vec::new(),
            look: None,
            scan: Repeat::after(now, SCAN),
            seen: BTreeMap::new(),
        }
    }
}

/// How many players a race lets through (`GameModeRace` `0x1862FF0`).
pub(super) fn race_places(players: usize) -> usize {
    match players {
        0..4 => 1,
        4 => 2,
        5 => 3,
        _ => share(players, 0.7),
    }
}

impl Host {
    /// Slow connections hear of it earlier (`0xF8B9D0`).
    pub(super) fn plan_red_light(&mut self) {
        let wait = f64::from(self.between(1.0, 4.0));
        let due = self.now + wait;
        let warnings = self
            .members
            .all()
            .map(|member| (due - 2.0 * self.head_start(member.id), member.id))
            .collect();
        if let Rules::RedLight(light) = &mut self.rules {
            light.warnings = warnings;
            light.look = None;
        }
    }

    pub(super) fn run_red_light(&mut self, world: &dyn World) {
        if self.phase() != ModeState::Playing {
            return;
        }
        let now = self.now;
        let Rules::RedLight(light) = &mut self.rules else {
            return;
        };
        let packet = HostPacket::RedLight {
            red: true,
            seconds: light.reaction,
        };
        let begins = now + f64::from(light.reaction);
        for player in take_due(&mut light.warnings, now) {
            if player == self.me {
                self.follow(&packet);
                self.watch_from(begins);
            }
            self.send(player, &packet);
        }
        let Rules::RedLight(light) = &mut self.rules else {
            return;
        };
        match light.look {
            Some((_, until)) if now >= until => {
                light.reaction = (light.reaction - REACTION_LOSS).max(SHORTEST_REACTION);
                self.turn_statue_away();
                self.plan_red_light();
            }
            Some((from, _)) if now >= from && light.scan.is_due(now) => self.look_around(world),
            _ => {}
        }
    }

    /// The statue looks for a few seconds, longer whenever it has seen somebody move.
    fn watch_from(&mut self, from: f64) {
        let until = from + f64::from(self.between(4.0, 6.0));
        if let Rules::RedLight(light) = &mut self.rules {
            light.look = Some((from, until));
        }
    }

    /// `CheckMovement` `0x117FA50`. Each look remembers or catches at most one player who
    /// moves, but everybody who turns.
    fn look_around(&mut self, world: &dyn World) {
        for player in self.living() {
            let body = self
                .round
                .as_ref()
                .and_then(|round| round.player(player))
                .map(|player| (player.body.position, player.body.view()));
            let Some((at, view)) = body else {
                continue;
            };
            if self.is_safe(player) || !world.statue_sees(at) {
                continue;
            }
            let Rules::RedLight(light) = &mut self.rules else {
                return;
            };
            let Some(&(stood, looked)) = light.seen.get(&player) else {
                light.seen.insert(player, (at, view));
                return;
            };
            let moved = at.distance(stood) > MOVEMENT;
            if moved || view.angle_between(looked) > TURN {
                self.watch_from(self.now);
                self.eliminate(player, Vec3::ZERO);
            }
            if moved {
                return;
            }
        }
    }

    pub(super) fn turn_statue_away(&mut self) {
        if let Rules::RedLight(light) = &mut self.rules {
            light.look = None;
            light.warnings.clear();
            light.seen.clear();
        }
        self.tell_all(&HostPacket::RedLight {
            red: false,
            seconds: GREEN_REACTION,
        });
    }

    /// One stone of every pair holds (`GameModeGlass.OnFreezeOver` `0xCCDE00`).
    pub(super) fn show_stones(&mut self) {
        let stones = i32::try_from(self.objects.stones()).unwrap_or(0);
        let pieces = (0..stones)
            .step_by(2)
            .map(|first| first + self.random.i32(0..2))
            .collect();
        self.tell_all(&HostPacket::GlassPieces { pieces });
    }

    /// Nobody waits for players who are gone (`0x18630F0` and `0x18633C0`).
    pub(super) fn limit_race(&mut self) {
        let living = self.living().len();
        let playing = self.phase() == ModeState::Playing;
        if let Rules::Race(places) = &mut self.rules {
            *places = if playing {
                (*places).min(living)
            } else {
                race_places(living)
            };
        }
    }

    pub(super) fn run_boulders(&mut self) {
        if self.map == BOULDER_MAP
            && self.phase() == ModeState::Playing
            && self.loops.boulders.is_due(self.now)
        {
            let spawner = self.random.i32(0..BOULDER_SPAWNERS);
            self.tell_all(&HostPacket::SpawnBoulder { spawner });
        }
    }
}
