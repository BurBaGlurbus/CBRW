//! How the host picks the next mode and map (`GameLoop.NextGame` `0xE15AA0`,
//! `GameModeData` `0x1055220` and `0x1056060`).

use super::super::tables::{DORM, MAPS, MODES, MapSize, ModeKind, net_map, net_mode};
use fastrand::Rng;
use std::ops::RangeInclusive;

/// `GameLoop.smallModes`: what one or two players can play.
const DUELS: [i32; 10] = [6, 4, 3, 8, 15, 12, 14, 16, 17, 18];
/// With fewer living players the host draws from [`DUELS`].
const SMALLEST_CROWD: usize = 3;
/// Draws from [`DUELS`] before any selected mode is good enough.
const DUEL_DRAWS: usize = 100;
/// The search ends when the bag is empty for this many times.
const REFILLS: usize = 3;

/// Maps on which a mode can be played (`GameModeData.compatibleMaps`).
fn maps_of(kind: ModeKind) -> &'static [i32] {
    const FIELDS: &[i32] = &[
        1, 18, 7, 21, 28, 40, 19, 34, 3, 23, 15, 35, 20, 36, 0, 14, 33, 32, 39, 37, 2, 38, 10, 29,
    ];
    match kind {
        ModeKind::Waiting | ModeKind::LightsOut => &[DORM],
        ModeKind::RedLightGreenLight => &[5, 17, 22],
        ModeKind::KingOfTheHill => &[3, 23, 9, 25, 34],
        ModeKind::SteppingStones => &[8, 11, 13, 24, 26, 27, 45, 46],
        ModeKind::Tag | ModeKind::BombTag | ModeKind::HatKing => FIELDS,
        ModeKind::HideAndSeek => &[
            1, 18, 7, 21, 40, 19, 34, 15, 14, 0, 36, 35, 20, 33, 32, 37, 39, 2, 38, 10, 29,
        ],
        ModeKind::FallingPlatforms => &[4, 12, 16, 58],
        ModeKind::TileDrive => &[30, 31],
        ModeKind::Race => &[55, 54, 56, 57],
        ModeKind::BustlingButtons => &[53],
        ModeKind::Practice => &[0],
        ModeKind::DeathFromAbove => &[51, 49, 52],
        ModeKind::BlockDrop => &[47, 48, 50],
        ModeKind::SnowBrawl => &[1, 2, 10, 35, 18, 19, 20, 28, 38, 40, 39, 34, 29, 7],
        ModeKind::DodgeBall => &[43, 42, 41, 44],
        ModeKind::CrabFight => &[61, 59, 60],
    }
}

/// `minPlayers` and `maxPlayers`.
fn players_for(kind: ModeKind) -> RangeInclusive<usize> {
    let (fewest, most) = match kind {
        ModeKind::Race => (3, 256),
        ModeKind::KingOfTheHill => (5, 256),
        ModeKind::TileDrive => (6, 256),
        ModeKind::LightsOut => (8, 256),
        ModeKind::BustlingButtons => (0, 10),
        ModeKind::DeathFromAbove | ModeKind::BlockDrop | ModeKind::CrabFight => (0, 55),
        _ => (0, 256),
    };
    fewest..=most
}

/// Which maps suit this many players, besides those for any number.
fn sizes_for(kind: ModeKind, players: usize) -> &'static [MapSize] {
    // `bigAndMediumMapPlayers` and `mediumAndSmallMapPlayers`.
    let (large_and_medium, medium_and_small) = match kind {
        ModeKind::KingOfTheHill => (8, 8),
        ModeKind::SteppingStones => (7, 7),
        ModeKind::Tag | ModeKind::HatKing => (9, 6),
        ModeKind::SnowBrawl | ModeKind::DodgeBall => (9, 2),
        _ => (9, 5),
    };
    // `bigOnlyMapPlayers`.
    if players >= 100 {
        &[MapSize::Large]
    } else if players >= large_and_medium {
        &[MapSize::Large, MapSize::Medium]
    } else if players >= medium_and_small {
        &[MapSize::Medium, MapSize::Small]
    } else {
        &[MapSize::Small]
    }
}

/// Draws rounds from what the lobby allows.
pub(super) struct Choice {
    maps: [bool; MAPS.len()],
    /// Numbers of the selected modes.
    modes: Vec<i32>,
    /// Selected modes that have not been drawn since the last refill.
    bag: Vec<i32>,
}

impl Choice {
    pub fn new(maps: [bool; MAPS.len()], modes: &[bool; MODES.len()]) -> Self {
        let playable = |only_selected: bool| -> Vec<i32> {
            (0..)
                .zip(MODES.iter().zip(modes))
                .filter(|(_, (mode, selected))| {
                    !mode.kind.is_free_play() && (**selected || !only_selected)
                })
                .map(|(number, _)| number)
                .collect()
        };
        let mut selected = playable(true);
        if selected.is_empty() {
            selected = playable(false);
        }
        Self {
            maps,
            bag: selected.clone(),
            modes: selected,
        }
    }

    pub fn refill(&mut self) {
        self.bag.clone_from(&self.modes);
    }

    /// Numbers of the map and the mode for this many living players.
    pub fn next(&mut self, players: usize, random: &mut Rng) -> (i32, i32) {
        let mode = if players < SMALLEST_CROWD {
            self.duel(random)
        } else {
            self.draw_from_bag(players, random)
        };
        (self.map_for(mode, players, random), mode)
    }

    fn duel(&self, random: &mut Rng) -> i32 {
        (0..DUEL_DRAWS)
            .map(|_| DUELS[random.usize(..DUELS.len())])
            .find(|mode| self.modes.contains(mode))
            .unwrap_or_else(|| self.modes[random.usize(..self.modes.len())])
    }

    /// Drawn modes leave the bag even when they do not fit.
    fn draw_from_bag(&mut self, players: usize, random: &mut Rng) -> i32 {
        let mut refills = 0;
        let mut drawn = self.modes[0];
        loop {
            if self.bag.is_empty() {
                self.refill();
                refills += 1;
                if refills >= REFILLS {
                    return drawn;
                }
            }
            drawn = self.bag.remove(random.usize(..self.bag.len()));
            let fits = |mode: i32| {
                net_mode(mode).is_some_and(|mode| players_for(mode.kind).contains(&players))
            };
            if fits(drawn) {
                return drawn;
            }
        }
    }

    fn map_for(&self, mode: i32, players: usize, random: &mut Rng) -> i32 {
        let Some(kind) = net_mode(mode).map(|mode| mode.kind) else {
            return DORM;
        };
        let sizes = sizes_for(kind, players);
        let maps = maps_of(kind);
        let suitable: Vec<i32> = maps
            .iter()
            .copied()
            .filter(|&number| {
                let selected = usize::try_from(number).is_ok_and(|index| self.maps[index]);
                let size = net_map(number).map(|map| map.size);
                selected && size.is_some_and(|size| size == MapSize::Any || sizes.contains(&size))
            })
            .collect();
        if suitable.is_empty() {
            maps[0]
        } else {
            suitable[random.usize(..suitable.len())]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY_MAP: [bool; MAPS.len()] = [true; MAPS.len()];
    const EVERY_MODE: [bool; MODES.len()] = [true; MODES.len()];

    fn only(modes: &[usize]) -> [bool; MODES.len()] {
        let mut selected = [false; MODES.len()];
        for &mode in modes {
            selected[mode] = true;
        }
        selected
    }

    #[test]
    fn every_mode_has_maps_that_exist() {
        for mode in MODES {
            for &map in maps_of(mode.kind) {
                assert!(net_map(map).is_some(), "{}: {map}", mode.name);
            }
        }
    }

    #[test]
    fn a_crowd_plays_every_fitting_mode_before_one_comes_back() {
        let mut random = Rng::with_seed(1);
        let mut choice = Choice::new(EVERY_MAP, &EVERY_MODE);
        // Twelve players are too many for the buttons and enough for everything else.
        let mut drawn: Vec<i32> = (0..16).map(|_| choice.next(12, &mut random).1).collect();
        drawn.sort_unstable();
        let fitting: Vec<i32> = (1..19).filter(|&mode| mode != 12 && mode != 13).collect();
        assert_eq!(drawn, fitting);
    }

    #[test]
    fn two_players_get_a_mode_for_two() {
        let mut random = Rng::with_seed(2);
        let mut choice = Choice::new(EVERY_MAP, &EVERY_MODE);
        for _ in 0..200 {
            let (map, mode) = choice.next(2, &mut random);
            assert!(DUELS.contains(&mode));
            let size = net_map(map).expect("known map").size;
            // Two players are already enough for the medium maps of these two.
            let brawl = mode == 16 || mode == 17;
            assert!(
                size == MapSize::Small || size == MapSize::Any || brawl && size == MapSize::Medium
            );
        }
    }

    #[test]
    fn only_selected_modes_and_maps_are_drawn() {
        let mut random = Rng::with_seed(3);
        let mut maps = [false; MAPS.len()];
        maps[21] = true;
        let mut choice = Choice::new(maps, &only(&[4]));
        for players in [2, 5, 12] {
            assert_eq!(choice.next(players, &mut random).1, 4);
        }
        assert_eq!(choice.next(12, &mut random), (21, 4));
        // No small map is selected, so the first map of the mode has to do.
        assert_eq!(choice.next(2, &mut random), (1, 4));
        // A mode for five players cannot be avoided when nothing else is selected.
        let mut hill = Choice::new(EVERY_MAP, &only(&[2]));
        assert_eq!(hill.next(3, &mut random).1, 2);
        assert_eq!(Choice::new(EVERY_MAP, &only(&[])).modes.len(), 17);
    }
}
