//! Light around whatever is brighter than white (`BloomRenderer.Render` `0x804870`), with the
//! numbers of the profile "GamePP". Those that only the shader needs are in `bloom.wesl`.

use super::painter::{Bench, Input, Painter, Plan, Shot, Step};
use bevy::{prelude::*, render::render_resource::TextureView, shader::ShaderDefVal};

/// `Bloom.diffusion`: how far the light reaches.
const DIFFUSION: f32 = 7.5;
const MOST_SIZES: f32 = 16.0;

/// The sizes in which the bloom is made. The first is half as wide and high as the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    pub count: u32,
    /// How many pixels the places for growing again lie apart.
    pub reach: f32,
}

impl Sizes {
    pub fn of(picture: UVec2) -> Self {
        let longer = first(picture).max_element();
        let doublings = (longer as f32).log2() + DIFFUSION - 10.0;
        let whole = doublings.floor();
        Self {
            count: whole.clamp(1.0, MOST_SIZES) as u32,
            reach: 0.5 + doublings - whole,
        }
    }
}

fn first(picture: UVec2) -> UVec2 {
    (picture / 2).max(UVec2::ONE)
}

/// Shaders of the bloom have this switch for the setting "Fast".
pub fn switches(is_fast: bool) -> Vec<ShaderDefVal> {
    vec![ShaderDefVal::Bool("IS_FAST".into(), is_fast)]
}

pub struct Bloom {
    select_bright: Step,
    shrink: Step,
    grow: Step,
}

impl Bloom {
    pub fn new(bench: &Bench, is_fast: bool) -> Self {
        let plan = |name, entry, reads| Plan {
            name,
            shader: "bloom",
            entry,
            switches: switches(is_fast),
            reads,
            ..default()
        };
        const ONE: &[Input] = &[Input::Picture];
        const TWO: &[Input] = &[Input::Picture; 2];
        Self {
            select_bright: bench.prepare(plan("bloom_select_bright", "select_bright", ONE)),
            shrink: bench.prepare(plan("bloom_shrink", "shrink", ONE)),
            grow: bench.prepare(plan("bloom_grow", "grow", TWO)),
        }
    }

    pub fn steps(&self) -> [&Step; 3] {
        [&self.select_bright, &self.shrink, &self.grow]
    }

    /// Gives what has to be added to the picture, at half its size.
    pub fn draw(&self, painter: &mut Painter, shot: &Shot) -> TextureView {
        let &Shot { camera, size, .. } = shot;
        let sizes = Sizes::of(size);
        let small = painter.canvases("bloom_shrinking", first(size), sizes.count);
        let picture = shot.target.main_texture_view();
        painter.draw(&self.select_bright, camera, &[picture], &small[0]);
        for pair in small.windows(2) {
            painter.draw(&self.shrink, camera, &[&pair[0]], &pair[1]);
        }
        let (mut last, above) = match small.split_last() {
            Some((last, above)) if !above.is_empty() => (last.clone(), above),
            _ => return small[0].clone(),
        };
        let sums = painter.canvases("bloom_growing", first(size), sizes.count - 1);
        for (own, sum) in above.iter().zip(&sums).rev() {
            painter.draw(&self.grow, camera, &[&last, own], sum);
            last = sum.clone();
        }
        last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bloom_is_as_wide_on_every_screen() {
        // Worked out by hand: `log2(1280) + 7.5 - 10 = 7.822`.
        for (width, height, count, reach) in [
            (1920, 1080, 7, 0.907),
            (2560, 1440, 7, 1.322),
            (1280, 720, 6, 1.322),
            (3840, 2160, 8, 0.907),
            (16, 8, 1, 1.0),
        ] {
            let sizes = Sizes::of(UVec2::new(width, height));
            assert_eq!(sizes.count, count, "{width}");
            assert!((sizes.reach - reach).abs() < 1e-3, "{sizes:?}");
        }
    }
}
