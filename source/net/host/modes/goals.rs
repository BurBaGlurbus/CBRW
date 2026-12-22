//! Red Light Green Light, Stepping Stones and Race: players have to reach a place in time.

use super::super::super::clock::Repeat;
use super::super::super::packet::{HostPacket, ModeState, PlayerId};
use super::super::{Host, World};
use super::{Rules, take_due};
use bevy::math::{Quat, Vec3};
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
    /// When the statue has turned round and remembers everybody it sees.
    turned_at: Option<f64>,
    /// It has done that and looks for whoever moves.
    looks: bool,
    /// When the light gets green again.
    green_at: Option<f64>,
    scan: Repeat,
    /// Position and view of everybody the statue has seen since it turned.
    seen: BTreeMap<PlayerId, (Vec3, Quat)>,
}

impl RedLight {
    pub fn new(now: f64) -> Self {
        Self {
            reaction: REACTION,
            warnings: Vec::new(),
            turned_at: None,
            looks: false,
            green_at: None,
            scan: Repeat::after(now, SCAN),
            seen: BTreeMap::new(),
        }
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
        }
    }

    pub(super) fn run_red_light(&mut self, world: &dyn World) {
        let (now, playing) = (self.now, self.phase() == ModeState::Playing);
        let Rules::RedLight(light) = &mut self.rules else {
            return;
        };
        let scan = light.scan.is_due(now);
        if !playing {
            return;
        }
        let packet = HostPacket::RedLight {
            red: true,
            seconds: light.reaction,
        };
        let turned_at = now + f64::from(light.reaction);
        for player in take_due(&mut light.warnings, now) {
            if player == self.me {
                self.follow(&packet);
                self.wait_for_green();
                if let Rules::RedLight(light) = &mut self.rules {
                    light.turned_at = Some(turned_at);
                }
            }
            self.send(player, &packet);
        }
        let Rules::RedLight(light) = &mut self.rules else {
            return;
        };
        if light.green_at.is_some_and(|due| now >= due) {
            light.reaction = (light.reaction - REACTION_LOSS).max(SHORTEST_REACTION);
            self.turn_statue_away();
            self.plan_red_light();
        } else if light.turned_at.is_some_and(|due| now >= due) {
            (light.turned_at, light.looks) = (None, true);
            self.remember_everybody(world);
        } else if light.looks && scan {
            self.look_around(world);
        }
    }

    /// The light stays red for some seconds from now, longer whenever the statue has seen
    /// somebody move (`0x118A750` and `0x1184EA0`).
    fn wait_for_green(&mut self) {
        let green_at = self.now + f64::from(self.between(4.0, 6.0));
        if let Rules::RedLight(light) = &mut self.rules {
            light.green_at = Some(green_at);
        }
    }

    /// Where a living player is and looks, if the statue sees them. The view is the last one
    /// that has arrived, not the one that the body still turns to.
    fn seen_by_statue(&self, player: PlayerId, world: &dyn World) -> Option<(Vec3, Quat)> {
        let body = &self.round.as_ref()?.player(player)?.body;
        world
            .statue_sees(player, body.position)
            .then(|| (body.position, body.sent_view()))
    }

    /// The first look, at everybody at once, in the safe zone or not (`0x11832F0`).
    fn remember_everybody(&mut self, world: &dyn World) {
        let living = self.living().into_iter();
        let seen = living
            .filter_map(|player| Some((player, self.seen_by_statue(player, world)?)))
            .collect();
        if let Rules::RedLight(light) = &mut self.rules {
            light.seen = seen;
        }
    }

    /// `CheckMovement` `0x117FA50`. Each look catches at most one player who moves, but
    /// everybody who turns, and it ends with the first player who was hidden until now.
    fn look_around(&mut self, world: &dyn World) {
        for player in self.living() {
            if self.is_safe(player) {
                continue;
            }
            let Some((at, view)) = self.seen_by_statue(player, world) else {
                continue;
            };
            let Rules::RedLight(light) = &mut self.rules else {
                return;
            };
            let Some(&(stood, looked)) = light.seen.get(&player) else {
                light.seen.insert(player, (at, view));
                return;
            };
            let moved = at.distance(stood) > MOVEMENT;
            if moved || view.angle_between(looked) > TURN {
                self.wait_for_green();
                self.eliminate(player, Vec3::ZERO);
            }
            if moved {
                return;
            }
        }
    }

    pub(super) fn turn_statue_away(&mut self) {
        if let Rules::RedLight(light) = &mut self.rules {
            (light.turned_at, light.looks, light.green_at) = (None, false, None);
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
        let pieces: Vec<i32> = (0..stones)
            .step_by(2)
            .map(|first| first + self.random.i32(0..2))
            .collect();
        self.objects.harden(&pieces);
        self.tell_all(&HostPacket::GlassPieces { pieces });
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
