//! Death From Above (`DeathFromAboveBlockManager`) and Block Drop (`BlockDropBlockManager`).
//! The host sends a number, and every computer finds the same holes and places with it.

use super::super::level::{OfMap, PartKind, Parts, Piece};
use super::super::map::Volume;
use super::super::motion::{MovingBody, MovingBodyItem};
use super::super::own::Absent;
use super::super::{MapCue, Online, OnlineNews};
use super::{mode_packets, phase_starts};
use crate::controller::{FpsController, build_solid_trimesh, shake_camera, shake_from_afar};
use crate::net::packet::{HostPacket, ModeState};
use crate::shake::ShakePreset;
use avian3d::prelude::*;
use bevy::prelude::*;
use std::sync::LazyLock;

/// Being hit ends every life (`0x12F7F60`, `0x15A2200`).
const DEADLY_DAMAGE: i32 = 9999;
/// Seconds until a player who is still inside is reported again.
const REPORT_REST: f32 = 0.5;
/// How deep a body has to be in a block to be caught by it.
const CAUGHT: f32 = 0.05;
/// The floor of the maps.
const FLOOR: f32 = -21.0;

/// The slab of Death From Above: cells in a row, and the length of their edges.
const CELLS: usize = 12;
const CELL_SIZE: f32 = 8.0;
/// Heights of the slab's middle: out of sight, before its fall, and on the floor.
const SLAB_SKY: f32 = 81.0;
const SLAB_READY: f32 = 64.0;
const SLAB_GROUND: f32 = FLOOR + CELL_SIZE * 0.5;
/// Metres per second, for a wave of speed 1.
const SLAB_SLOW: f32 = 12.0;
const FAST: f32 = 80.0;
/// Seconds before the fall and on the floor.
const SLAB_AIM: f32 = 2.4;
const SLAB_LIE: f32 = 2.0;
/// How fast the shadows of the sun appear and vanish, per second.
const SHADOW_SPEED: f32 = 2.0;

/// Block Drop: blocks in a row, their width and height, and where they appear.
const PLACES: usize = 4;
const BLOCK_WIDTH: f32 = 16.0;
const BLOCK_HEIGHT: f32 = 3.0;
const BLOCK_SKY: f32 = 69.0;
/// Share of the full size per second.
const GROWTH: f32 = 0.8;
/// No collider can have the size zero.
const SMALLEST: f32 = 0.01;
/// `BlockDropBlock.Impact` `0xD53930`: a landing block shakes cameras within this distance.
const SHAKE_REACH: f32 = 50.0;

/// What kills below a block of Block Drop (`KillPlayerOnTrigger`).
static KILL_ZONE: LazyLock<Volume> = LazyLock::new(|| {
    Volume::block(
        Vec3::new(0.0, -1.22, 0.0),
        Quat::IDENTITY,
        Vec3::new(14.703, 3.976, 14.632),
    )
});

/// `System.Random` of the .NET Framework (`CustomPositiveRandom` `0x12D0B30`).
struct SharedRandom {
    table: [i32; 56],
    first: usize,
    second: usize,
}

impl SharedRandom {
    fn new(seed: i32) -> Self {
        let positive = |value: i32| {
            if value < 0 {
                value.wrapping_add(i32::MAX)
            } else {
                value
            }
        };
        let mut table = [0; 56];
        let mut last = 161_803_398_i32.wrapping_sub(seed.checked_abs().unwrap_or(i32::MAX));
        let mut next = 1;
        table[55] = last;
        for step in 1..55 {
            let place = 21 * step % 55;
            table[place] = next;
            next = positive(last.wrapping_sub(next));
            last = table[place];
        }
        for _ in 0..4 {
            for place in 1..56 {
                let other = table[1 + (place + 30) % 55];
                table[place] = positive(table[place].wrapping_sub(other));
            }
        }
        Self {
            table,
            first: 0,
            second: 21,
        }
    }

    fn sample(&mut self) -> i32 {
        for index in [&mut self.first, &mut self.second] {
            *index = if *index >= 55 { 1 } else { *index + 1 };
        }
        let mut value = self.table[self.first].wrapping_sub(self.table[self.second]);
        if value == i32::MAX {
            value -= 1;
        }
        if value < 0 {
            value = value.wrapping_add(i32::MAX);
        }
        self.table[self.first] = value;
        value
    }

    /// A number below `end` (`Next` `0x12CC910`).
    fn below(&mut self, end: usize) -> usize {
        const SHARE: f64 = 4.656612875245797e-10;
        (f64::from(self.sample()) * SHARE * end as f64) as usize
    }
}

/// Which cells of the slab have a block, as `[x][y]` (`MakeNewBlocks` `0xDA04A0`).
type Cells = [[bool; CELLS]; CELLS];

fn cells_with_holes(holes: i32, seed: i32) -> Cells {
    let mut random = SharedRandom::new(seed);
    let mut rest: Vec<usize> = (0..CELLS * CELLS).collect();
    for _ in 0..holes.clamp(0, (CELLS * CELLS) as i32) {
        rest.remove(random.below(rest.len()));
    }
    let mut cells = Cells::default();
    for cell in rest {
        cells[cell / CELLS][cell % CELLS] = true;
    }
    cells
}

/// The middle of a cell, seen from the middle of the slab. Unity's second axis is mirrored.
fn cell_middle(x: usize, y: usize) -> Vec3 {
    let along = |index: usize| (index as f32 + 0.5 - CELLS as f32 * 0.5) * CELL_SIZE;
    Vec3::new(along(x), 0.0, -along(y))
}

/// The outside of all blocks. Walls between two of them would only catch players.
fn slab_collider(cells: &Cells) -> Option<Collider> {
    let is_block = |x: i32, y: i32| {
        usize::try_from(x)
            .ok()
            .zip(usize::try_from(y).ok())
            .is_some_and(|(x, y)| x < CELLS && y < CELLS && cells[x][y])
    };
    let (mut corners, mut triangles) = (Vec::new(), Vec::new());
    let mut wall = |middle: Vec3, normal: Vec3| {
        let side = normal.any_orthonormal_vector();
        let up = normal.cross(side);
        let start = corners.len() as u32;
        let half = CELL_SIZE * 0.5;
        corners.extend(
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(a, b)| middle + (normal + side * a + up * b) * half),
        );
        triangles.extend([[start, start + 1, start + 2], [start, start + 2, start + 3]]);
    };
    for (x, column) in cells.iter().enumerate() {
        for (y, _) in column.iter().enumerate().filter(|(_, block)| **block) {
            let middle = cell_middle(x, y);
            wall(middle, Vec3::Y);
            wall(middle, Vec3::NEG_Y);
            let (x, y) = (x as i32, y as i32);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if !is_block(x + dx, y + dy) {
                    wall(middle, Vec3::new(dx as f32, 0.0, -dy as f32));
                }
            }
        }
    }
    build_solid_trimesh(corners, triangles)
}

/// Whether a block of the slab is over or around this place.
fn is_below_block(cells: &Cells, place: Vec3, radius: f32) -> bool {
    let half = CELL_SIZE * 0.5;
    cells.iter().enumerate().any(|(x, column)| {
        column
            .iter()
            .enumerate()
            .filter(|(_, block)| **block)
            .any(|(y, _)| {
                let off = (place - cell_middle(x, y)).abs() - half;
                let outside = Vec2::new(off.x, off.z).max(Vec2::ZERO);
                outside.length() < radius - CAUGHT
            })
    })
}

/// The slab, on its way down and up again.
#[derive(Component, Debug)]
pub struct Slab {
    cells: Cells,
    speed: f32,
    height: f32,
    shadow: f32,
    state: SlabState,
}

impl Slab {
    /// How strong the shadows of the sun are, from 0 to 1. The maps have none otherwise.
    #[must_use]
    pub fn shadow(&self) -> f32 {
        self.shadow
    }

    fn fade_shadow(&mut self, step: f32) {
        self.shadow = match self.state {
            SlabState::Lowering => (self.shadow + SHADOW_SPEED * step).min(1.0),
            SlabState::Rising => (self.shadow - SHADOW_SPEED * step).max(0.0),
            SlabState::Still => self.shadow,
            _ => 1.0,
        };
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SlabState {
    Lowering,
    Aiming { left: f32 },
    Falling,
    Lying { left: f32 },
    Rising,
    Still,
}

/// A block of Block Drop.
#[derive(Component, Debug)]
pub(in super::super) struct Block {
    speed: f32,
    place: Vec3,
    /// Where it will lie.
    floor: f32,
    state: BlockState,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BlockState {
    Growing { size: f32 },
    Aiming { left: f32 },
    Falling,
    Still,
}

/// How many blocks lie on every place, or are about to.
#[derive(Resource, Debug, Default)]
pub(in super::super) struct Stacks([u16; PLACES * PLACES]);

/// A new map has no blocks.
pub(in super::super) fn forget(mut stacks: ResMut<Stacks>) {
    *stacks = Stacks::default();
}

pub(in super::super) fn follow(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    parts: Res<Parts>,
    slabs: Query<Entity, With<Slab>>,
    mut stacks: ResMut<Stacks>,
    mut cues: MessageWriter<MapCue>,
) {
    // The map has only one slab, and every wave makes it anew.
    let mut wave = None;
    for packet in mode_packets(&mut news) {
        match *packet {
            HostPacket::FallingBlocks { holes, speed, seed } if speed > 0.0 => {
                wave = Some((holes, speed, seed));
            }
            HostPacket::BlockCrush { speed, seed } if speed > 0.0 => {
                let place = SharedRandom::new(seed).below(PLACES * PLACES);
                let height = f32::from(stacks.0[place]);
                stacks.0[place] = stacks.0[place].saturating_add(1);
                let block = Block {
                    speed,
                    place: block_place(place),
                    floor: FLOOR + (height + 0.5) * BLOCK_HEIGHT,
                    state: BlockState::Growing { size: 0.0 },
                };
                if let Some(block) = spawn_block(&mut commands, &parts, block) {
                    cues.write(MapCue::BlockGrows { block });
                }
            }
            _ => {}
        }
    }
    if let Some((holes, speed, seed)) = wave {
        for old in &slabs {
            commands.entity(old).try_despawn();
        }
        let slab = spawn_slab(&mut commands, &parts, cells_with_holes(holes, seed), speed);
        cues.write(MapCue::SlabLowers { slab });
    }
}

/// `BlockDropBlockManager.Awake` `0x181E840`.
fn block_place(index: usize) -> Vec3 {
    let along = |index: usize| (index as f32 + 0.5 - PLACES as f32 * 0.5) * BLOCK_WIDTH;
    Vec3::new(along(index / PLACES), BLOCK_SKY, -along(index % PLACES))
}

fn spawn_slab(commands: &mut Commands, parts: &Parts, cells: Cells, speed: f32) -> Entity {
    let mut slab = commands.spawn((
        Name::new("Slab"),
        OfMap,
        Transform::from_xyz(0.0, SLAB_SKY, 0.0),
        Visibility::default(),
        TransformInterpolation,
    ));
    if let Some(collider) = slab_collider(&cells) {
        slab.insert((RigidBody::Kinematic, collider, Friction::ZERO));
    }
    if let Some(part) = parts.find(|kind| kind == PartKind::Slab) {
        slab.with_children(|slab| {
            for (x, column) in cells.iter().enumerate() {
                for (y, _) in column.iter().enumerate().filter(|(_, block)| **block) {
                    slab.spawn((Piece(part), Transform::from_translation(cell_middle(x, y))));
                }
            }
        });
    }
    slab.insert(Slab {
        cells,
        speed,
        height: SLAB_SKY,
        shadow: 0.0,
        state: SlabState::Lowering,
    });
    slab.id()
}

fn spawn_block(commands: &mut Commands, parts: &Parts, block: Block) -> Option<Entity> {
    let part = parts.find(|kind| kind == PartKind::FallingBlock)?;
    let rotation = parts
        .pose(part)
        .map_or(Quat::IDENTITY, |pose| pose.rotation);
    let pose = Transform::from_translation(block.place)
        .with_rotation(rotation)
        .with_scale(Vec3::splat(SMALLEST));
    let entity = parts.spawn(commands, part, pose);
    commands.entity(entity).insert(block);
    Some(entity)
}

/// The round is over: nothing falls any more (`OnRoundOver` `0x182EB20`, `0x14765C0`).
pub(in super::super) fn stop(
    mut news: MessageReader<OnlineNews>,
    mut slabs: Query<&mut Slab>,
    mut blocks: Query<&mut Block>,
) {
    if phase_starts(&mut news, ModeState::Ended) {
        for mut slab in &mut slabs {
            slab.state = SlabState::Still;
        }
        for mut block in &mut blocks {
            block.state = BlockState::Still;
        }
    }
}

/// Moves `height` towards `goal`. Returns whether it has arrived.
fn approach(height: &mut f32, goal: f32, way: f32) -> bool {
    *height += (goal - *height).clamp(-way, way);
    *height == goal
}

/// `DeathFromAboveBlockManager`'s coroutine `0xF8BBD0`.
pub(in super::super) fn move_slab(
    time: Res<Time>,
    mut slabs: Query<(Entity, &mut Slab, MovingBody)>,
    mut players: Query<&mut FpsController>,
    mut cues: MessageWriter<MapCue>,
) {
    let step = time.delta_secs();
    for (entity, mut slab, mut body) in &mut slabs {
        let speed = slab.speed;
        let state = slab.state;
        let next = match state {
            SlabState::Lowering => approach(&mut slab.height, SLAB_READY, SLAB_SLOW * speed * step)
                .then_some(SlabState::Aiming {
                    left: SLAB_AIM / speed,
                }),
            SlabState::Aiming { left } if left <= 0.0 => {
                cues.write(MapCue::SlabMoves { slab: entity });
                Some(SlabState::Falling)
            }
            SlabState::Aiming { left } => Some(SlabState::Aiming { left: left - step }),
            SlabState::Falling => approach(&mut slab.height, SLAB_GROUND, FAST * speed * step)
                .then(|| {
                    cues.write(MapCue::SlabLands {
                        slab: entity,
                        place: Vec3::Y * FLOOR,
                    });
                    for mut player in &mut players {
                        shake_camera(&mut player, ShakePreset::HEAVY);
                    }
                    SlabState::Lying {
                        left: SLAB_LIE / speed,
                    }
                }),
            SlabState::Lying { left } if left <= 0.0 => {
                cues.write(MapCue::SlabMoves { slab: entity });
                Some(SlabState::Rising)
            }
            SlabState::Lying { left } => Some(SlabState::Lying { left: left - step }),
            SlabState::Rising => approach(&mut slab.height, SLAB_SKY, FAST * speed * step)
                .then_some(SlabState::Still),
            SlabState::Still => None,
        };
        slab.fade_shadow(step);
        if let Some(next) = next {
            slab.state = next;
        }
        drive_to(&mut body, Vec3::Y * slab.height, step);
    }
}

fn drive_to(body: &mut MovingBodyItem, place: Vec3, step: f32) {
    let mut goal = body.pose();
    goal.translation = place;
    body.drive(&goal, step);
}

/// `BlockDropBlockManager`'s coroutine `0xF80360`.
pub(in super::super) fn move_blocks(
    time: Res<Time>,
    mut blocks: Query<(Entity, &mut Block, MovingBody, &mut Transform)>,
    mut players: Query<(&Position, &mut FpsController), Without<Block>>,
    mut cues: MessageWriter<MapCue>,
) {
    let step = time.delta_secs();
    for (entity, mut block, mut body, mut transform) in &mut blocks {
        let speed = block.speed;
        let state = block.state;
        let floor = block.floor;
        let next = match state {
            BlockState::Growing { size } if size >= 1.0 => {
                Some(BlockState::Aiming { left: 1.0 / speed })
            }
            BlockState::Growing { size } => {
                let size = size + GROWTH * speed * step;
                transform.scale = Vec3::splat(size.clamp(SMALLEST, 1.0));
                Some(BlockState::Growing { size })
            }
            BlockState::Aiming { left } if left <= 0.0 => {
                cues.write(MapCue::BlockFalls { block: entity });
                Some(BlockState::Falling)
            }
            BlockState::Aiming { left } => Some(BlockState::Aiming { left: left - step }),
            BlockState::Falling => {
                approach(&mut block.place.y, floor, FAST * speed * step).then(|| {
                    cues.write(MapCue::BlockLands {
                        block: entity,
                        place: block.place,
                    });
                    for (position, mut player) in &mut players {
                        let distance = position.distance(block.place);
                        shake_from_afar(&mut player, ShakePreset::MEDIUM, distance, SHAKE_REACH);
                    }
                    BlockState::Still
                })
            }
            BlockState::Still => None,
        };
        if let Some(next) = next {
            block.state = next;
        }
        drive_to(&mut body, block.place, step);
    }
}

/// Whoever is caught below a slab or a block dies. Every computer looks after its own
/// player.
pub(in super::super) fn crush(
    time: Res<Time>,
    mut online: ResMut<Online>,
    slabs: Query<&Slab>,
    blocks: Query<&Block>,
    players: Query<&Position, (With<FpsController>, Without<Absent>)>,
    mut rest: Local<f32>,
) {
    use super::super::map::{BODY_HALF_HEIGHT, BODY_RADIUS};
    *rest -= time.delta_secs();
    let is_caught = |place: &Position| {
        let by_slab = |slab: &Slab| {
            let half = CELL_SIZE * 0.5;
            let (head, feet) = (place.y + BODY_HALF_HEIGHT, place.y - BODY_HALF_HEIGHT);
            matches!(slab.state, SlabState::Falling | SlabState::Lying { .. })
                && slab.height - half < head - CAUGHT
                && slab.height + half > feet
                && is_below_block(&slab.cells, place.0, BODY_RADIUS)
        };
        let by_block = |block: &Block| {
            block.state == BlockState::Falling
                && KILL_ZONE.touches_player(&Transform::from_translation(block.place), place.0)
        };
        slabs.iter().any(by_slab) || blocks.iter().any(by_block)
    };
    if *rest <= 0.0 && players.iter().any(is_caught) {
        *rest = REPORT_REST;
        online.act(|client, link| client.hurt_by_world(link, DEADLY_DAMAGE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Computed from the description in the research notes, by an independent program.
    #[test]
    fn the_numbers_are_those_of_the_game() {
        let mut random = SharedRandom::new(0);
        assert_eq!(
            [random.sample(), random.sample(), random.sample()],
            [1_559_595_546, 1_755_192_844, 1_649_316_166]
        );
        let mut random = SharedRandom::new(1);
        assert_eq!(
            [random.sample(), random.sample(), random.sample()],
            [534_011_718, 237_820_880, 1_002_897_798]
        );
        let places = [0, 1, 2, 3, 12_345, 69_419].map(|seed| SharedRandom::new(seed).below(16));
        assert_eq!(places, [11, 3, 12, 4, 1, 15]);
        assert_eq!(block_place(11), Vec3::new(8.0, BLOCK_SKY, -24.0));
        assert_eq!(block_place(1), Vec3::new(-24.0, BLOCK_SKY, 8.0));
    }

    #[test]
    fn the_holes_are_where_the_host_expects_them() {
        let holes = |count, seed| {
            let cells = cells_with_holes(count, seed);
            let mut holes = Vec::new();
            for (x, column) in cells.iter().enumerate() {
                holes.extend((0..CELLS).filter(|&y| !column[y]).map(|y| (x, y)));
            }
            holes
        };
        assert_eq!(holes(4, 0), [(6, 6), (8, 8), (9, 2), (9, 9)]);
        assert_eq!(
            holes(6, 12_345),
            [(0, 9), (0, 11), (6, 2), (9, 4), (9, 7), (9, 11)]
        );
        assert_eq!(cell_middle(9, 2), Vec3::new(28.0, 0.0, 28.0));
        assert_eq!(holes(1000, 7).len(), CELLS * CELLS);
        assert_eq!(holes(i32::MAX, 7).len(), CELLS * CELLS);
    }

    #[test]
    fn the_sun_casts_shadows_while_the_slab_is_down() {
        let mut slab = Slab {
            cells: Cells::default(),
            speed: 1.0,
            height: SLAB_SKY,
            shadow: 0.0,
            state: SlabState::Lowering,
        };
        let step = 0.02;
        for _ in 0..13 {
            slab.fade_shadow(step);
        }
        assert!((slab.shadow() - 0.52).abs() < 1e-5);
        slab.state = SlabState::Aiming { left: 1.0 };
        slab.fade_shadow(step);
        assert_eq!(slab.shadow(), 1.0);
        slab.state = SlabState::Rising;
        slab.fade_shadow(step);
        assert!((slab.shadow() - 0.96).abs() < 1e-5);
        for _ in 0..60 {
            slab.fade_shadow(step);
        }
        assert_eq!(slab.shadow(), 0.0);
    }

    #[test]
    fn a_hole_saves_whoever_stands_in_it() {
        let cells = cells_with_holes(4, 0);
        let hole = cell_middle(8, 8);
        assert!(!is_below_block(&cells, hole, 0.6));
        assert!(!is_below_block(&cells, hole + Vec3::X * 3.4, 0.6));
        assert!(is_below_block(&cells, hole + Vec3::X * 3.6, 0.6));
        // Holes 8 8 and 9 9 only touch at a corner.
        assert!(is_below_block(
            &cells,
            hole + Vec3::new(4.0, 0.0, -4.0),
            0.6
        ));
        assert!(is_below_block(&cells, cell_middle(0, 0), 0.6));
        assert!(!is_below_block(&cells, Vec3::X * 60.0, 0.6));
        assert!(slab_collider(&cells).is_some());
        assert!(slab_collider(&Cells::default()).is_none());
    }
}
