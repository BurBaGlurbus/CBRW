//! The parts of a map that belong to the rules of one game mode. The host only names them;
//! every player's computer builds, moves and breaks them for itself.

pub mod blocks;
pub(super) mod boulders;
pub mod crab;
pub mod crab_attacks;
pub(super) mod platforms;
pub mod stage;
pub(super) mod statue;
pub(super) mod stones;
pub mod tiles;

use super::OnlineNews;
use crate::controller::{FpsCamera, FpsController, shake_from_afar};
use crate::net::client::News;
use crate::net::packet::{HostPacket, ModeState};
use crate::net::round::Effect;
use crate::shake::ShakePreset;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

/// What the host has said about the mode.
fn mode_packets<'a>(
    news: &'a mut MessageReader<'_, '_, OnlineNews>,
) -> impl Iterator<Item = &'a HostPacket> {
    news.read().filter_map(|OnlineNews(item)| match item {
        News::Round(Effect::Mode(packet)) => Some(packet),
        _ => None,
    })
}

/// Whether the round has just begun or ended.
fn phase_starts(news: &mut MessageReader<OnlineNews>, wanted: ModeState) -> bool {
    news.read()
        .filter(|OnlineNews(item)| *item == News::Round(Effect::Phase(wanted)))
        .count()
        > 0
}

/// Shakes the camera, less and less with its distance from what has happened, also if it is
/// behind somebody else (`CrabFightCrabAttackShake.Start` `0x143ED60`, `BlockDropBlock.Impact`
/// `0xD53930`).
#[derive(SystemParam)]
pub(super) struct Quake<'w, 's> {
    cameras: Query<'w, 's, (&'static FpsCamera, &'static Transform)>,
    players: Query<'w, 's, &'static mut FpsController>,
}

impl Quake<'_, '_> {
    fn shake(&mut self, preset: ShakePreset, place: Vec3, reach: f32) {
        for (camera, eyes) in &self.cameras {
            if let Ok(mut player) = self.players.get_mut(camera.player) {
                let distance = eyes.translation.distance(place);
                shake_from_afar(&mut player, preset, distance, reach);
            }
        }
    }
}
