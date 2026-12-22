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
use crate::net::client::News;
use crate::net::packet::{HostPacket, ModeState};
use crate::net::round::Effect;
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
