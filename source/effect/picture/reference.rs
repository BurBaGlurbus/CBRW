//! The same formulas as in the shaders, on the processor, for tests.

use super::{bloom::Sizes, studio::Pixel};
use bevy::prelude::*;

/// A picture whose rows are given from the top.
#[derive(Clone)]
pub struct Canvas<T = Vec3> {
    pub size: UVec2,
    pub pixels: Vec<T>,
}

impl<T: Copy> Canvas<T> {
    pub fn new(size: UVec2, color: impl Fn(UVec2) -> T) -> Self {
        let rows = (0..size.y).flat_map(|y| (0..size.x).map(move |x| UVec2::new(x, y)));
        Self {
            size,
            pixels: rows.map(color).collect(),
        }
    }

    /// Outside of the picture, the pixels at its edge go on.
    pub fn at(&self, place: IVec2) -> T {
        let place = place
            .clamp(IVec2::ZERO, self.size.as_ivec2() - 1)
            .as_uvec2();
        self.pixels[(place.y * self.size.x + place.x) as usize]
    }

    fn map(&self, change: impl Fn(T) -> T) -> Self {
        Self {
            size: self.size,
            pixels: self.pixels.iter().copied().map(change).collect(),
        }
    }
}

impl Canvas {
    pub fn to_pixels(&self) -> Vec<Pixel> {
        let opaque = |color: &Vec3| color.extend(1.0).to_array();
        self.pixels.iter().map(opaque).collect()
    }

    /// Between the pixels, whose middles lie at halves.
    pub fn mixed(&self, place: Vec2) -> Vec3 {
        let corner = (place - 0.5).floor();
        let share = place - 0.5 - corner;
        let corner = corner.as_ivec2();
        let row = |y| {
            let left = self.at(corner + IVec2::new(0, y));
            left.lerp(self.at(corner + IVec2::new(1, y)), share.x)
        };
        row(0).lerp(row(1), share.y)
    }

    /// The sum of the places around each pixel's own, each with its weight. The places are given
    /// in pixels of this picture.
    fn filtered(&self, size: UVec2, taps: &[(Vec2, f32)]) -> Self {
        let scale = self.size.as_vec2() / size.as_vec2();
        Self::new(size, |pixel| {
            let middle = (pixel.as_vec2() + 0.5) * scale;
            let parts = taps.iter();
            parts
                .map(|&(offset, weight)| weight * self.mixed(middle + offset))
                .sum()
        })
    }
}

/// All pairs out of two lists of numbers.
fn grid(steps: &'static [(f32, f32)]) -> impl Iterator<Item = (Vec2, f32)> {
    steps.iter().flat_map(|&(x, left)| {
        let row = steps.iter();
        row.map(move |&(y, right)| (Vec2::new(x, y), left * right))
    })
}

fn box_of(reach: f32) -> Vec<(Vec2, f32)> {
    let corners = grid(&[(-1.0, 0.5), (1.0, 0.5)]);
    corners
        .map(|(place, share)| (reach * place, share))
        .collect()
}

/// `DownsampleBox13Tap` and `DownsampleBox4Tap`.
fn shrinking(is_fast: bool) -> Vec<(Vec2, f32)> {
    if is_fast {
        return box_of(1.0);
    }
    let inner = grid(&[(-0.5, 0.5), (0.5, 0.5)]);
    let outer = grid(&[(-1.0, 0.25), (0.0, 0.5), (1.0, 0.25)]);
    let halves = |(place, share)| (place, 0.5 * share);
    inner.map(halves).chain(outer.map(halves)).collect()
}

/// `UpsampleTent` and `UpsampleBox`.
fn growing(is_fast: bool, reach: f32) -> Vec<(Vec2, f32)> {
    if is_fast {
        return box_of(0.5 * reach);
    }
    let tent = grid(&[(-1.0, 0.25), (0.0, 0.5), (1.0, 0.25)]);
    tent.map(|(place, share)| (reach * place, share)).collect()
}

/// `QuadraticThreshold` with threshold 1 and soft knee 0.5.
fn bright(color: Vec3) -> Vec3 {
    let brightness = color.max_element();
    let soft = (brightness - 0.5).clamp(0.0, 1.0);
    color * (0.5 * soft * soft).max(brightness - 1.0) / brightness.max(1e-4)
}

/// What the bloom adds in linear light, before the dirt.
pub fn bloom(picture: &Canvas, is_fast: bool) -> Canvas {
    let sizes = Sizes::of(picture.size);
    let shrink = shrinking(is_fast);
    let grow = growing(is_fast, sizes.reach);
    let half = |canvas: &Canvas| canvas.filtered((canvas.size / 2).max(UVec2::ONE), &shrink);
    let mut small = vec![half(picture).map(bright)];
    while small.len() < sizes.count as usize {
        small.push(half(&small[small.len() - 1]));
    }
    let mut sum = small.pop().unwrap();
    while let Some(own) = small.pop() {
        let mut larger = sum.filtered(own.size, &grow);
        for (pixel, own) in larger.pixels.iter_mut().zip(&own.pixels) {
            *pixel += *own;
        }
        sum = larger;
    }
    let intensity = 2.0_f32.powf(0.1) - 1.0;
    sum.filtered(picture.size, &grow)
        .map(|color| intensity * color)
}
