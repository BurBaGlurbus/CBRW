//! Lights out, Snow Brawl, Dodgeball and Crab Fight: players, or a crab, hurt each other.

use super::super::super::clock::Repeat;
use super::super::super::facts::share;
use super::super::super::items::{BAT, KATANA, KNIFE, PIPE, PISTOL, STICK};
use super::super::super::packet::{HostPacket, ModeState, PlayerId};
use super::super::super::tables::ModeKind;
use super::super::{Host, World};
use super::{Rules, take_due};
use bevy::math::Vec3;

/// `GameModeLights` `0xD69020`: the lights go out this long after the start.
const DARKNESS: f64 = 10.0;
const DARK_WEAPONS: [i32; 6] = [BAT, KNIFE, PIPE, KATANA, STICK, PISTOL];

/// `GameModeDodgeball`: the winners' dead come back after this.
const REVIVAL: f64 = 1.0;

/// `CrabFightCrabManager` `0xD67C50`: the crab appears, then attacks for the first time.
const CRAB_ARRIVAL: f64 = 2.5;
const FIRST_ATTACK: f64 = 5.0;
const HEALTH_PERIOD: f64 = 1.0;
/// Seconds of its five attacks: jump, slam, rain, spikes and double jump.
const ATTACKS: [f64; 5] = [5.0, 3.0167, 6.0, 7.0167, 7.2];
const RAIN: usize = 2;
const SPIKES: usize = 3;
const DEATH_ANIMATION: i32 = 5;

#[derive(Default)]
pub(in super::super) struct LightsOut {
    dark_at: Option<f64>,
    strobe_at: Option<f64>,
}

/// The two sides of a dodgeball match.
#[derive(Default)]
pub(in super::super) struct Teams {
    sides: [Vec<PlayerId>; 2],
    revivals: Vec<(f64, PlayerId)>,
    /// Somebody comes back, so one living player is not the winner yet.
    waiting: bool,
}

impl Teams {
    /// The side of a player. New ones fill the smaller side (`0x10277F0`).
    pub fn join(&mut self, player: PlayerId) -> usize {
        if let Some(side) = self.side_of(player) {
            return side;
        }
        let side = usize::from(self.sides[0].len() > self.sides[1].len());
        self.sides[side].push(player);
        side
    }

    fn side_of(&self, player: PlayerId) -> Option<usize> {
        self.sides.iter().position(|side| side.contains(&player))
    }
}

/// `CrabFightCrabManager`.
#[derive(Default)]
pub(in super::super) struct Crab {
    health: f32,
    difficulty: i32,
    health_packets: Option<Repeat>,
    arrives_at: Option<f64>,
    attacks_at: Option<f64>,
    attack_ends_at: Option<f64>,
    /// Balls (`0`) and spikes (`1`) of the current attack.
    shots: Vec<(f64, i32)>,
    dead: bool,
}

impl Host {
    pub(super) fn plan_darkness(&mut self) {
        self.rules = Rules::LightsOut(LightsOut {
            dark_at: Some(self.now + DARKNESS),
            strobe_at: None,
        });
    }

    pub(super) fn run_darkness(&mut self) {
        let now = self.now;
        if self.phase() != ModeState::Playing {
            return;
        }
        let strobe = now + f64::from(self.between(20.0, 40.0));
        let Rules::LightsOut(lights) = &mut self.rules else {
            return;
        };
        if lights.dark_at.is_some_and(|due| now >= due) {
            *lights = LightsOut {
                dark_at: None,
                strobe_at: Some(strobe),
            };
            self.tell_all(&HostPacket::ToggleLights { on: false });
            for player in self.living() {
                let weapon = DARK_WEAPONS[self.random.usize(..DARK_WEAPONS.len())];
                self.give(player, weapon);
            }
        } else if lights.strobe_at.is_some_and(|due| now >= due) {
            lights.strobe_at = None;
            self.tell_all(&HostPacket::StrobeLights);
        }
    }

    /// `GameModeSnowBrawl` `0x12EA3E0`.
    pub(super) fn plan_brawl(&mut self) {
        let players = self.bodies();
        self.rules = Rules::SnowBrawl(match players {
            0 | 1 => 0,
            2..5 => 1,
            5 | 6 => 2,
            _ => share(players, 0.5),
        });
    }

    /// `0x12EA2A0`. The original counts the dead as well, so only players who leave end the
    /// round here.
    pub(super) fn check_brawl(&mut self) {
        let Rules::SnowBrawl(survivors) = self.rules else {
            return;
        };
        if self.phase() == ModeState::Playing && self.bodies() <= survivors {
            self.finish_round();
        }
    }

    /// Whether a snowball hits an opponent; `None` when snowballs only do damage.
    pub(in super::super) fn dodgeball_hit(
        &self,
        attacker: PlayerId,
        target: PlayerId,
    ) -> Option<bool> {
        match &self.rules {
            Rules::DodgeBall(teams) if self.phase() == ModeState::Playing => {
                let living = self.living();
                let both_live = [attacker, target].iter().all(|id| living.contains(id));
                Some(both_live && teams.side_of(attacker) != teams.side_of(target))
            }
            _ => None,
        }
    }

    /// Living players on each side.
    fn side_strength(&self) -> Option<[usize; 2]> {
        let Rules::DodgeBall(teams) = &self.rules else {
            return None;
        };
        let living = self.living();
        Some([0, 1].map(|side| {
            let on_side = |player: &&PlayerId| teams.side_of(**player) == Some(side);
            living.iter().filter(on_side).count()
        }))
    }

    /// One side is empty (`0x1027960`). Nobody is told: the regular timer packet says it.
    pub(super) fn check_sides(&mut self) {
        let empty = self.side_strength().is_some_and(|sides| sides.contains(&0));
        if empty && self.phase() == ModeState::Playing {
            self.end_round();
        }
    }

    /// The weaker side loses, and the dead of the other one play on (`0x1027BC0`).
    pub(super) fn eliminate_losing_side(&mut self) {
        let Some([first, second]) = self.side_strength() else {
            return;
        };
        let loser = match first.cmp(&second) {
            std::cmp::Ordering::Less => Some(0),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(1),
        };
        let living = self.living();
        let Rules::DodgeBall(teams) = &mut self.rules else {
            return;
        };
        let due = self.now + REVIVAL;
        let sides = teams.sides.iter().enumerate();
        let winners = sides.filter(|(side, _)| Some(*side) != loser);
        let dead: Vec<PlayerId> = winners
            .flat_map(|(_, side)| side)
            .copied()
            .filter(|player| !living.contains(player))
            .collect();
        let losers = loser.map_or(Vec::new(), |side| teams.sides[side].clone());
        // Dodgeball players who left have no body to come back to.
        let round = self.round.as_ref();
        let has_body = |player: &PlayerId| round.is_some_and(|r| r.player(*player).is_some());
        teams.revivals = dead
            .into_iter()
            .filter(has_body)
            .map(|player| (due, player))
            .collect();
        teams.waiting = !teams.revivals.is_empty();
        for (_, player) in teams.revivals.clone() {
            if let Some(member) = self.members.get_mut(player) {
                member.takes_part = true;
            }
        }
        for player in losers {
            if living.contains(&player) {
                self.eliminate(player, Vec3::NEG_Y);
            }
        }
    }

    pub(super) fn revive_team(&mut self, world: &mut dyn World) {
        let now = self.now;
        let Rules::DodgeBall(teams) = &mut self.rules else {
            return;
        };
        for player in take_due(&mut teams.revivals, now) {
            self.respawn(player, world);
        }
        if let Rules::DodgeBall(teams) = &mut self.rules
            && teams.revivals.is_empty()
        {
            teams.waiting = false;
        }
    }

    /// Whether one living player after the end of a round has won the game.
    pub(in super::super) fn may_end_alone(&self) -> bool {
        !matches!(&self.rules, Rules::DodgeBall(teams) if teams.waiting)
    }

    pub(super) fn plan_crab(&mut self) {
        self.rules = Rules::Crab(Crab {
            health: 100.0,
            arrives_at: Some(self.now + CRAB_ARRIVAL),
            ..Crab::default()
        });
    }

    pub(super) fn run_crab(&mut self, world: &dyn World) {
        let now = self.now;
        if self.phase() != ModeState::Playing {
            return;
        }
        let Rules::Crab(crab) = &mut self.rules else {
            return;
        };
        let health = crab.health;
        if crab
            .health_packets
            .as_mut()
            .is_some_and(|due| due.is_due(now))
        {
            self.tell_all(&HostPacket::CrabHealth { health });
        }
        let Rules::Crab(crab) = &mut self.rules else {
            return;
        };
        if crab.arrives_at.is_some_and(|due| now >= due) {
            crab.arrives_at = None;
            crab.attacks_at = Some(now + FIRST_ATTACK);
            crab.health_packets = Some(Repeat::after(now, HEALTH_PERIOD));
            self.choose_crab_target();
        } else if crab.attacks_at.is_some_and(|due| now >= due) {
            self.crab_attack();
        } else if crab.attack_ends_at.is_some_and(|due| now >= due) {
            crab.attack_ends_at = None;
            let difficulty = crab.difficulty as f32;
            let rest = self.random.f32() * (7.0 - 1.6 * difficulty) + 3.0 - difficulty;
            crab.attacks_at = Some(now + f64::from(rest));
            self.choose_crab_target();
        }
        let shots = match &mut self.rules {
            Rules::Crab(crab) => take_due(&mut crab.shots, now),
            _ => Vec::new(),
        };
        for attack in shots {
            self.crab_shot(attack, world);
        }
    }

    fn choose_crab_target(&mut self) {
        if let [player] = self.draw_living(1)[..] {
            self.tell_all(&HostPacket::CrabTarget { player });
        }
    }

    /// `0x139D630`.
    fn crab_attack(&mut self) {
        let now = self.now;
        let attack = self.random.usize(..ATTACKS.len());
        let shots = |kind: i32, first: f64, period: f64, count: u32| {
            (0..count)
                .map(|shot| (now + first + f64::from(shot) * period, kind))
                .collect()
        };
        let Rules::Crab(crab) = &mut self.rules else {
            return;
        };
        crab.attacks_at = None;
        crab.attack_ends_at = Some(now + ATTACKS[attack]);
        crab.shots = match attack {
            RAIN => shots(0, 0.667, 0.5, 11),
            SPIKES => shots(1, 0.833, 0.8, 6),
            _ => Vec::new(),
        };
        let animation = i32::try_from(attack).unwrap_or(0);
        self.tell_all(&HostPacket::CrabAnimation { animation });
    }

    /// A ball falls where somebody runs to, or a spike rises there.
    fn crab_shot(&mut self, attack: i32, world: &dyn World) {
        let Some(player) = self.draw_living(1).first().copied() else {
            return;
        };
        let round = self.round.as_ref();
        let Some(body) = round
            .and_then(|round| round.player(player))
            .map(|p| &p.body)
        else {
            return;
        };
        let (at, velocity) = (body.position, body.velocity);
        let position = if attack == 0 {
            at + velocity * 1.2 + self.within_ball(8.0) + Vec3::Y * 120.0
        } else {
            let ahead = Vec3::new(velocity.x, 5.0, velocity.z);
            world.below(at + ahead + self.within_ball(3.0))
        };
        self.tell_all(&HostPacket::CrabAttack { position, attack });
    }

    /// A random point in a ball around the origin.
    fn within_ball(&mut self, radius: f32) -> Vec3 {
        loop {
            let point = Vec3::new(
                self.between(-1.0, 1.0),
                self.between(-1.0, 1.0),
                self.between(-1.0, 1.0),
            );
            if point.length_squared() <= 1.0 {
                return point * radius;
            }
        }
    }

    /// A hit takes the same from the crab, whatever the weapon (`0x1398FF0`).
    pub(in super::super) fn hurt_crab(&mut self) {
        let players = self.living().len();
        if self.kind() != ModeKind::CrabFight || self.phase() != ModeState::Playing {
            return;
        }
        let Rules::Crab(crab) = &mut self.rules else {
            return;
        };
        if crab.dead || crab.health_packets.is_none() {
            return;
        }
        let strength = match players {
            0 | 1 => 5.0,
            2..5 => 6.0,
            5..11 => 7.0,
            11..21 => 8.0,
            _ => 5.0,
        };
        crab.health -= strength / players.max(1) as f32;
        if crab.health <= 0.0 {
            // Every game sees this and ends the round by itself a few seconds later.
            crab.dead = true;
            crab.health_packets = None;
            (crab.attacks_at, crab.attack_ends_at) = (None, None);
            crab.shots.clear();
            let animation = DEATH_ANIMATION;
            self.tell_all(&HostPacket::CrabAnimation { animation });
            return self.tell_all(&HostPacket::CrabHealth { health: 0.0 });
        }
        // The crab gets angrier with every quarter that it has lost.
        let anger = ((100.0 - crab.health) / 25.0) as i32;
        if anger > crab.difficulty {
            crab.difficulty += 1;
            let difficulty = crab.difficulty;
            self.tell_all(&HostPacket::CrabDifficulty { difficulty });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dodgeball_players_fill_both_sides() {
        let mut teams = Teams::default();
        let sides: Vec<usize> = [1, 2, 3, 2, 4].map(|player| teams.join(player)).to_vec();
        assert_eq!(sides, [0, 1, 0, 1, 1]);
        assert_eq!(teams.side_of(3), Some(0));
        assert_eq!(teams.side_of(9), None);
    }
}
