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

    /// With the rows from the bottom instead.
    fn turned_over(&self) -> Self {
        let rows = self.pixels.chunks(self.size.x as usize).rev();
        Self {
            size: self.size,
            pixels: rows.flatten().copied().collect(),
        }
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

/// What the occlusion leaves of the light. The distances are parts of the far plane.
pub fn openness(distances: &Canvas<f32>, half_width: f32) -> Canvas<f32> {
    // The original's pictures begin with the lowest row.
    openness_from_below(&distances.turned_over(), half_width).turned_over()
}

fn openness_from_below(distances: &Canvas<f32>, half_width: f32) -> Canvas<f32> {
    let half = |canvas: &Canvas<f32>| {
        let size = canvas.size.map(|length| length.div_ceil(2));
        Canvas::new(size, |texel| canvas.at(2 * texel.as_ivec2()))
    };
    let mut sizes = vec![distances.clone()];
    while sizes.len() < 5 {
        sizes.push(half(&sizes[sizes.len() - 1]));
    }
    let mut sum = look_around(&sizes[4], half_width, 0.0);
    for level in (0..4).rev() {
        sum = enlarge(&sizes[level + 1], &sum, &sizes[level]);
        if level > 0 {
            // Outside, the first step finds the sky, and the second nothing at all.
            let outside = if level > 2 { 0.0 } else { 1e5 };
            let own = look_around(&sizes[level], half_width, outside);
            for (sum, own) in sum.pixels.iter_mut().zip(&own.pixels) {
                *sum *= own;
            }
        }
    }
    sum
}

/// The mean of all places within the ball around each pixel. They are 4 pixels apart.
fn look_around(distances: &Canvas<f32>, half_width: f32, outside: f32) -> Canvas<f32> {
    const RINGS: [[i32; 2]; 7] = [[0, 2], [0, 4], [1, 1], [2, 2], [3, 3], [1, 3], [2, 4]];
    let last = distances.size.map(|length| length.div_ceil(4)).as_ivec2() - 1;
    let count = (last.x + 1) as f32 / (20.0 * half_width);
    Canvas::new(distances.size, |pixel| {
        let (texel, place) = ((pixel / 4).as_ivec2(), (pixel % 4).as_ivec2());
        let distance = |step: IVec2| {
            let pixel = 4 * (texel + step).clamp(IVec2::ZERO, last) + place;
            let is_inside = pixel.cmplt(distances.size.as_ivec2()).all();
            if is_inside {
                distances.at(pixel)
            } else {
                outside
            }
        };
        let mut sum = 0.0;
        let mut weights = 0.0;
        for [x, y] in RINGS {
            let depth = (1.0 - (x * x + y * y) as f32 / 25.0).sqrt();
            let pairs = [[x, y], [-x, y], [y, x], [-y, x]].map(|step| {
                let step = IVec2::from_array(step);
                let own = distance(IVec2::ZERO);
                between(distance(step) / own, distance(-step) / own, count / depth)
            });
            let places = if x == 0 || x == y { 4.0 } else { 8.0 };
            sum += places * depth * pairs.iter().sum::<f32>() / 4.0;
            weights += places * depth;
        }
        1.0 + 0.37 * (sum / weights - 1.0)
    })
}

/// `TestSamplePair` of the original's shader.
fn between(one: f32, other: f32, flatness: f32) -> f32 {
    let [one, other] = [one, other].map(|distance| distance * flatness - (flatness - 0.5));
    let [far_one, far_other] = [one, other].map(|behind| (-behind / 1.85).clamp(0.0, 1.0));
    let sum = one.max(far_other).min(1.0) + other.max(far_one).min(1.0);
    (sum - far_one * far_other).clamp(0.0, 1.0)
}

fn enlarge(small: &Canvas<f32>, open: &Canvas<f32>, distances: &Canvas<f32>) -> Canvas<f32> {
    const STEPS: [i32; 5] = [-2, -1, 0, 1, 2];
    let least = 1920.0 / small.size.x as f32;
    let near = |texel| 1.0 / small.at(texel);
    let row = |texel: IVec2| {
        let places = STEPS.map(|step| texel + step * IVec2::X);
        soften(places.map(|place| open.at(place)), places.map(near), least)
    };
    let soft = |texel: IVec2| {
        let places = STEPS.map(|step| texel + step * IVec2::Y);
        soften(places.map(row), places.map(near), least)
    };
    Canvas::new(distances.size, |pixel| {
        let own = (pixel / 2).as_ivec2();
        let beside = 2 * (pixel % 2).as_ivec2() - 1;
        let around = [
            (IVec2::ZERO, 9.0),
            (beside * IVec2::X, 3.0),
            (beside * IVec2::Y, 3.0),
            (beside, 1.0),
        ];
        let distance = distances.at(pixel.as_ivec2());
        let mut sum = 1.0;
        let mut weights = 1.0;
        for (step, share) in around {
            let weight = share / ((distance - small.at(own + step)).abs() + 1e-12);
            sum += weight * soft(own + step);
            weights += weight;
        }
        sum / weights
    })
}

/// `SmartBlur` of the original's shader.
fn soften(values: [f32; 5], near: [f32; 5], least: f32) -> f32 {
    let tolerance = 1.0 - 10.0_f32.powf(-4.6) * least;
    let rise = |place: usize| near[place + 1] - near[place];
    let goes_on = [0, 1, 2].map(|place| {
        let [one, other] = [rise(place), rise(place + 1)];
        let product = one * other + least;
        let lengths = (one * one + least) * (other * other + least);
        product * product > lengths * tolerance * tolerance
    });
    let [mut first, mut before, own, mut after, mut last] = values;
    if !goes_on[0] && !goes_on[1] {
        before = own;
    }
    if !goes_on[0] {
        first = before;
    }
    if !goes_on[1] && !goes_on[2] {
        after = own;
    }
    if !goes_on[2] {
        last = after;
    }
    ((first + last) / 2.0 + before + own + after) / 4.0
}
