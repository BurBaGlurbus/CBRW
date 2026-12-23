//! What moves is smeared (`MotionBlurRenderer.Render` `0x8115B0`, profile "GamePP"), if the
//! player's settings say so.
//!
//! How far things have moved since the last frame comes out of Bevy's prepass, which is only
//! drawn for this. The sky and materials without a prepass stand still in the world.

use super::painter::{Bench, Input, Painter, Plan, Shot, Step};
use bevy::{prelude::*, render::render_resource::TextureView, shader::ShaderDefVal};

/// Of the picture's height: no way is longer.
const LONGEST: u32 = 5;
const HUNDRED: u32 = 100;
/// The longest ways are collected in pictures that are smaller by this, and then in tiles.
const SMALL: u32 = 8;

pub struct Motion {
    /// For pictures with one sample per pixel, and with several.
    record: [Step; 2],
    shrink_first: Step,
    shrink: Step,
    collect: Step,
    spread: Step,
    smear: Step,
}

/// How many pixels of a picture that is smaller by [`SMALL`] make a tile, to either side.
/// Nothing reaches further than the next tile.
pub fn tile_width(size: UVec2) -> u32 {
    let longest = LONGEST * size.y / HUNDRED;
    longest.div_ceil(SMALL).max(1)
}

impl Motion {
    pub fn new(bench: &Bench) -> Self {
        let switch = |name: &'static str, value| vec![ShaderDefVal::Bool(name.into(), value)];
        let plan = |name, entry, reads| Plan {
            name,
            shader: "motion",
            entry,
            switches: switch("IS_KEPT", false),
            reads,
            ..default()
        };
        let record = |is_multisampled, reads| {
            bench.prepare(Plan {
                switches: switch("IS_MULTISAMPLED", is_multisampled),
                ..plan("record_ways", "record", reads)
            })
        };
        const PICTURE: Input = Input::Picture;
        Self {
            record: [
                record(false, &[Input::Numbers, Input::Depth]),
                record(true, &[Input::NumbersSamples, Input::DepthSamples]),
            ],
            shrink_first: bench.prepare(Plan {
                switches: switch("IS_KEPT", true),
                ..plan("shrink_ways", "shrink", &[PICTURE])
            }),
            shrink: bench.prepare(plan("shrink_ways", "shrink", &[PICTURE])),
            collect: bench.prepare(plan("collect_ways", "collect", &[PICTURE])),
            spread: bench.prepare(plan("spread_ways", "spread", &[PICTURE])),
            smear: bench.prepare(plan("smear", "smear", &[PICTURE; 3])),
        }
    }

    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        let others = [
            &self.shrink_first,
            &self.shrink,
            &self.collect,
            &self.spread,
            &self.smear,
        ];
        self.record.iter().chain(others)
    }

    pub fn draw(&self, painter: &mut Painter, shot: &Shot, motion: &TextureView) {
        let camera = shot.camera;
        let tile = tile_width(shot.size) * SMALL;
        let part = |of: u32| (shot.size / of).max(UVec2::ONE);
        let ways = painter.canvas("ways", shot.size);
        let small = [2, 4, SMALL].map(|of| painter.canvas("small_ways", part(of)));
        let tiles = ["longest_ways", "longest_ways_around"];
        let [own, around] = tiles.map(|name| painter.canvas(name, part(tile)));
        let record = &self.record[usize::from(shot.depth.is_multisampled)];
        painter.draw(record, camera, &[motion, shot.depth.view], &ways);
        painter.draw(&self.shrink_first, camera, &[&ways], &small[0]);
        painter.draw(&self.shrink, camera, &[&small[0]], &small[1]);
        painter.draw(&self.shrink, camera, &[&small[1]], &small[2]);
        painter.draw(&self.collect, camera, &[&small[2]], &own);
        painter.draw(&self.spread, camera, &[&own], &around);
        let picture = shot.target.post_process_write();
        let inputs = [picture.source, &ways, &around];
        painter.draw(&self.smear, camera, &inputs, picture.destination);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_are_as_large_as_the_longest_way() {
        // `((maxRadius - 1) / 8 + 1) * 8` for 54, 72, 36 and 108 pixels.
        let widths = [1080, 1440, 720, 2160].map(|height| tile_width(UVec2::new(1, height)));
        assert_eq!(widths.map(|width| width * SMALL), [56, 72, 40, 112]);
    }
}
