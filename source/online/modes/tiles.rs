//! Tile Drive (`TileManager`, `Tile`): whoever steps on a tile paints it in the colour of
//! their team.

use super::super::level::{PartKind, Parts, Piece};
use super::super::map::MapWorld;
use super::super::others::OtherPlayer;
use super::super::own::Absent;
use super::super::{MapCue, Online, OnlineNews};
use super::mode_packets;
use crate::controller::FpsController;
use crate::net::packet::{HostPacket, ModeState, PlayerId};
use avian3d::prelude::*;
use bevy::prelude::*;
use std::collections::BTreeSet;

/// `Tile.Update`: a tile sinks this far, at this speed, while somebody stands on it.
const DEPTH: f32 = 0.15;
const SPEED: f32 = 1.0;

/// A tile of the map.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct Tile {
    index: i32,
    /// The team that has painted it.
    pub team: Option<usize>,
    sunk: f32,
}

/// Who stands on which tile.
#[derive(Resource, Debug, Default)]
pub(in super::super) struct Standing {
    touched: BTreeSet<(PlayerId, i32)>,
    /// The same as far as the tiles know it: they only notice while the round runs
    /// (`Tile.OnTriggerExit` `0x1446F30`).
    loaded: BTreeSet<(PlayerId, i32)>,
}

/// Every tile of a new map gets its number.
pub(in super::super) fn number_tiles(
    mut commands: Commands,
    parts: Res<Parts>,
    mut standing: ResMut<Standing>,
) {
    *standing = Standing::default();
    for (part, data) in parts.iter() {
        if let (PartKind::Tile { index, .. }, Some(entity)) = (data.kind, parts.entity(part)) {
            commands.entity(entity).try_insert(Tile {
                index,
                ..Tile::default()
            });
        }
    }
}

fn paint(tiles: &mut Query<&mut Tile>, index: i32, team: i32) {
    let team = usize::try_from(team).ok();
    let tile = tiles.iter_mut().find(|tile| tile.index == index);
    if let Some(mut tile) = tile.filter(|tile| tile.team != team) {
        tile.team = team;
    }
}

/// The host sets the colours right every few seconds.
pub(in super::super) fn follow(mut news: MessageReader<OnlineNews>, mut tiles: Query<&mut Tile>) {
    for packet in mode_packets(&mut news) {
        if let HostPacket::TileUpdates { tiles: painted } = packet {
            for &(index, team) in painted {
                paint(&mut tiles, index, team);
            }
        }
    }
}

/// `Tile.OnTriggerEnter` `0x1446B80`: every computer paints for all players at once.
pub(in super::super) fn step(
    online: Res<Online>,
    world: MapWorld,
    own: Query<&Position, (With<FpsController>, Without<Absent>)>,
    others: Query<(&OtherPlayer, &Position), Without<ColliderDisabled>>,
    mut standing: ResMut<Standing>,
    mut tiles: Query<&mut Tile>,
    mut cues: MessageWriter<MapCue>,
) {
    let Some(round) = online.round() else {
        return;
    };
    let me = online.me();
    let bodies = own
        .iter()
        .map(|place| (me, place))
        .chain(others.iter().map(|(player, place)| (player.0, place)));
    let mut touched = BTreeSet::new();
    for (player, place) in bodies {
        touched.extend(world.tiles_at(place.0).map(|tile| (player, tile)));
    }
    if touched == standing.touched {
        return;
    }
    let standing = &mut *standing;
    if round.phase() == ModeState::Playing {
        for &(player, tile) in touched.difference(&standing.touched) {
            if let Some(&team) = round.facts().teams.get(&player) {
                paint(&mut tiles, tile, team);
            }
            if player == me {
                cues.write(MapCue::TileTouched);
            }
            standing.loaded.insert((player, tile));
        }
        for left in standing.touched.difference(&touched) {
            standing.loaded.remove(left);
        }
    }
    standing.touched = touched;
}

/// Tiles give way under the players' feet.
pub(in super::super) fn sink(
    time: Res<Time>,
    parts: Res<Parts>,
    standing: Res<Standing>,
    mut tiles: Query<(&Piece, &mut Tile, &mut Transform)>,
) {
    let step = SPEED * time.delta_secs();
    for (piece, mut tile, mut place) in &mut tiles {
        let mut loaded = standing.loaded.iter();
        let is_loaded = loaded.any(|&(_, index)| index == tile.index);
        let goal = if is_loaded { DEPTH } else { 0.0 };
        if tile.sunk == goal {
            continue;
        }
        let sunk = tile.sunk + (goal - tile.sunk).clamp(-step, step);
        // The colour has not changed, so nothing has to be painted anew.
        tile.bypass_change_detection().sunk = sunk;
        if let (Some(PartKind::Tile { inward, .. }), Some(start)) =
            (parts.kind(piece.0), parts.pose(piece.0))
        {
            place.translation = start.translation + inward * sunk;
        }
    }
}
