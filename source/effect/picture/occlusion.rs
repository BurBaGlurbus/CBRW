//! Gaps and corners get less light (`MultiScaleVO.GenerateAOMap` `0x812BD0` with the profile
//! "GamePP"). The numbers that only the shaders need are there.
//!
//! The original reads how far away things are from a picture of its own, which has one sample per
//! pixel. Here it is what the camera has drawn itself. With several samples per pixel the first
//! one counts, which does not lie in the middle of the pixel. That only shows at edges.

use super::painter::{Bench, Calculation, Input, Painter, Plan, Shot, Step, Work};
use bevy::{prelude::*, render::render_resource::TextureView, shader::ShaderDefVal};
use std::array::from_fn;

/// The openness is found for so many sizes of the picture, each half as wide and high.
const LEVELS: usize = 4;
/// Each picture of distances is dealt out onto so many tiles, 4 by 4.
const TILES: u32 = 16;
/// So many invocations of a shader make a group, to either side.
const GROUP: u32 = 8;

pub struct Occlusion {
    measure: [Calculation; 2],
    shrink: Calculation,
    look_around: Calculation,
    enlarge: Calculation,
    enlarge_first: Calculation,
}

/// What it finds out. Both are as large as the picture.
pub struct Found {
    pub openness: TextureView,
    pub distances: TextureView,
}

/// Half as wide and high as often as `level` says.
fn size_at(size: UVec2, level: u32) -> UVec2 {
    size.map(|length| length.div_ceil(1 << level))
}

/// So many groups are needed for that many invocations.
fn groups_for(invocations: UVec2, layers: u32) -> UVec3 {
    invocations
        .map(|count| count.div_ceil(GROUP))
        .extend(layers)
}

impl Occlusion {
    pub fn new(bench: &Bench) -> Self {
        let has_own = |value| vec![ShaderDefVal::Bool("HAS_OWN".into(), value)];
        const NEW: Input = Input::Output;
        const NEW_STACK: Input = Input::OutputStack;
        const OLD: Input = Input::Numbers;
        let measure = |is_multisampled, reads| {
            bench.prepare_calculation(Plan {
                name: "measure_distances",
                shader: "distance",
                entry: "measure",
                switches: vec![ShaderDefVal::Bool(
                    "IS_MULTISAMPLED".into(),
                    is_multisampled,
                )],
                reads,
                ..default()
            })
        };
        const ONE: Input = Input::Depth;
        const SEVERAL: Input = Input::DepthSamples;
        Self {
            measure: [
                measure(false, &[ONE, NEW, NEW_STACK, NEW, NEW_STACK, NEW]),
                measure(true, &[SEVERAL, NEW, NEW_STACK, NEW, NEW_STACK, NEW]),
            ],
            shrink: bench.prepare_calculation(Plan {
                name: "shrink_distances",
                shader: "distance",
                entry: "shrink",
                reads: &[OLD, NEW, NEW_STACK, NEW, NEW_STACK],
                ..default()
            }),
            look_around: bench.prepare_calculation(Plan {
                name: "find_occlusion",
                shader: "occlusion",
                entry: "look_around",
                reads: &[Input::NumbersStack, NEW],
                ..default()
            }),
            enlarge: bench.prepare_calculation(Plan {
                name: "enlarge_occlusion",
                shader: "enlarge",
                entry: "enlarge",
                switches: has_own(true),
                reads: &[OLD, OLD, OLD, NEW, OLD],
                ..default()
            }),
            enlarge_first: bench.prepare_calculation(Plan {
                name: "finish_occlusion",
                shader: "enlarge",
                entry: "enlarge",
                switches: has_own(false),
                reads: &[OLD, OLD, OLD, NEW],
                ..default()
            }),
        }
    }

    pub fn is_ready(&self, painter: &Painter) -> bool {
        let others = [
            &self.shrink,
            &self.look_around,
            &self.enlarge,
            &self.enlarge_first,
        ];
        let mut all = self.measure.iter().chain(others);
        all.all(|calculation| painter.can_calculate(calculation))
    }

    pub fn find(&self, painter: &mut Painter, shot: &Shot) -> Found {
        let Shot { depth, size, .. } = shot;
        let halved = |times: usize| size_at(*size, times as u32);
        let distances: [_; LEVELS + 1] =
            from_fn(|level| painter.numbers("distances", halved(level), 1));
        // Those and the openness begin at half the size, while the sums begin at the whole one.
        let tiles: [_; LEVELS] =
            from_fn(|level| painter.numbers("tiles_of_distances", halved(level + 3), TILES));
        let openness: [_; LEVELS] =
            from_fn(|level| painter.numbers("openness", halved(level + 1), 1));
        let sums: [_; LEVELS] =
            from_fn(|level| painter.numbers("sums_of_openness", halved(level), 1));
        let mut works = vec![
            Work {
                calculation: &self.measure[usize::from(depth.is_multisampled)],
                inputs: vec![
                    depth.view,
                    &distances[1],
                    &tiles[0],
                    &distances[2],
                    &tiles[1],
                    &distances[0],
                ],
                groups: groups_for(halved(1), 1),
            },
            Work {
                calculation: &self.shrink,
                inputs: vec![
                    &distances[2],
                    &distances[3],
                    &tiles[2],
                    &distances[4],
                    &tiles[3],
                ],
                groups: groups_for(halved(3), 1),
            },
        ];
        for level in 0..LEVELS {
            works.push(Work {
                calculation: &self.look_around,
                inputs: vec![&tiles[level], &openness[level]],
                groups: groups_for(halved(level + 3), TILES),
            });
        }
        // From the smallest one on.
        for level in (0..LEVELS).rev() {
            let small = sums.get(level + 1).unwrap_or(&openness[level]);
            let mut inputs = vec![
                &distances[level + 1],
                small,
                &distances[level],
                &sums[level],
            ];
            let calculation = match level.checked_sub(1) {
                Some(own) => {
                    inputs.push(&openness[own]);
                    &self.enlarge
                }
                None => &self.enlarge_first,
            };
            works.push(Work {
                calculation,
                inputs,
                // Each invocation writes around a corner between four texels, also at the border.
                groups: groups_for(halved(level) / 2 + 1, 1),
            });
        }
        painter.calculate("occlusion", shot.camera, &works);
        let [openness, ..] = sums;
        let [distances, ..] = distances;
        Found {
            openness,
            distances,
        }
    }
}

/// Takes the light away from a picture with so many samples.
pub fn prepare_darken(bench: &Bench, samples: u32) -> Step {
    bench.prepare(Plan {
        name: "darken_corners",
        shader: "darken",
        entry: "darken",
        reads: &[Input::Numbers, Input::Numbers],
        samples,
        multiplies: true,
        ..default()
    })
}
