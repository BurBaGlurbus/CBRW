//! The wind field of `NoiseModule`: curl noise made out of Perlin noise, so it swirls but neither
//! gathers nor scatters what drifts in it.
//!
//! The formulas are read from the game's `UnityPlayer.dll` (the noise `0xDEF010` and the job that
//! asks for it, `0xDEB4F0`). [`slopes`] gives the numbers that the original's function gives.

use bevy::prelude::*;

/// Ken Perlin's published order of the numbers from 0 to 255 ("Improving Noise", 2002).
#[rustfmt::skip]
const ORDER: [u8; 256] = [
    151, 160, 137, 91, 90, 15, 131, 13, 201, 95, 96, 53, 194, 233, 7, 225,
    140, 36, 103, 30, 69, 142, 8, 99, 37, 240, 21, 10, 23, 190, 6, 148,
    247, 120, 234, 75, 0, 26, 197, 62, 94, 252, 219, 203, 117, 35, 11, 32,
    57, 177, 33, 88, 237, 149, 56, 87, 174, 20, 125, 136, 171, 168, 68, 175,
    74, 165, 71, 134, 139, 48, 27, 166, 77, 146, 158, 231, 83, 111, 229, 122,
    60, 211, 133, 230, 220, 105, 92, 41, 55, 46, 245, 40, 244, 102, 143, 54,
    65, 25, 63, 161, 1, 216, 80, 73, 209, 76, 132, 187, 208, 89, 18, 169,
    200, 196, 135, 130, 116, 188, 159, 86, 164, 100, 109, 198, 173, 186, 3, 64,
    52, 217, 226, 250, 124, 123, 5, 202, 38, 147, 118, 126, 255, 82, 85, 212,
    207, 206, 59, 227, 47, 16, 58, 17, 182, 189, 28, 42, 223, 183, 170, 213,
    119, 248, 152, 2, 44, 154, 163, 70, 221, 153, 101, 155, 167, 43, 172, 9,
    129, 22, 39, 253, 19, 98, 108, 110, 79, 113, 224, 232, 178, 185, 112, 104,
    218, 246, 97, 228, 251, 34, 242, 193, 238, 210, 144, 12, 191, 179, 162, 241,
    81, 51, 145, 235, 249, 14, 239, 107, 49, 192, 214, 31, 181, 199, 106, 157,
    184, 84, 204, 176, 115, 121, 50, 45, 127, 4, 150, 254, 138, 236, 205, 93,
    222, 114, 67, 29, 24, 72, 243, 141, 128, 195, 78, 66, 215, 61, 156, 180,
];

/// The edges of a cube. Four of them come twice.
const EDGES: [Vec3; 16] = [
    Vec3::new(1.0, 1.0, 0.0),
    Vec3::new(-1.0, 1.0, 0.0),
    Vec3::new(1.0, -1.0, 0.0),
    Vec3::new(-1.0, -1.0, 0.0),
    Vec3::new(1.0, 0.0, 1.0),
    Vec3::new(-1.0, 0.0, 1.0),
    Vec3::new(1.0, 0.0, -1.0),
    Vec3::new(-1.0, 0.0, -1.0),
    Vec3::new(0.0, 1.0, 1.0),
    Vec3::new(0.0, -1.0, 1.0),
    Vec3::new(0.0, 1.0, -1.0),
    Vec3::new(0.0, -1.0, -1.0),
    Vec3::new(1.0, 1.0, 0.0),
    Vec3::new(-1.0, 1.0, 0.0),
    Vec3::new(0.0, -1.0, 1.0),
    Vec3::new(0.0, -1.0, -1.0),
];

/// The three noises of the field are one, asked at places so far apart.
const APART: f32 = 100.0;

fn edge(cell: IVec3) -> Vec3 {
    let hash = cell.to_array().into_iter().fold(0, |hash, part| {
        ORDER[(hash + part).rem_euclid(ORDER.len() as i32) as usize].into()
    });
    EDGES[hash as usize % EDGES.len()]
}

/// How fast the noise grows along the first and the second axis.
fn slopes(place: Vec3) -> Vec2 {
    let cell = place.floor();
    let inside = place - cell;
    let fade = |t: Vec3| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let fade_slope = |t: Vec3| 30.0 * t * t * (t * (t - 2.0) + 1.0);
    let (after, growth) = (fade(inside), fade_slope(inside));
    let mut slopes = Vec2::ZERO;
    for number in 0..8 {
        let corner = IVec3::new(number & 1, number >> 1 & 1, number >> 2);
        let far = corner.as_vec3();
        let edge = edge(cell.as_ivec3() + corner);
        let height = edge.dot(inside - far);
        // Along each axis the near corner loses what the far one gains.
        let share = far * after + (1.0 - far) * (1.0 - after);
        let gain = (2.0 * far - 1.0) * growth;
        slopes += edge.truncate() * share.element_product();
        slopes += height * share.z * Vec2::new(gain.x * share.y, share.x * gain.y);
    }
    slopes
}

/// The wind at a place, about as strong as one metre per second. `frequency` is the number of
/// swirls per metre. The field moves on by `scrolled` metres, which is no straight way, because
/// each of the three noises moves along another axis.
///
/// The original multiplies the slopes by the frequency and, where the module says `Damping`,
/// divides by it again. All systems of the game say so.
pub fn wind(place: Vec3, frequency: f32, scrolled: f32) -> Vec3 {
    // The original's world is mirrored in z.
    let (x, y, z) = (place.x, place.y, -place.z);
    let ask = |a, b, c| slopes(Vec3::new(a, b, c + scrolled) * frequency);
    let [first, second, third] = [ask(z, y, x), ask(x + APART, z, y), ask(y, x + APART, z)];
    Vec3::new(third.x - second.y, first.x - third.y, -(second.x - first.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> impl Iterator<Item = Vec3> {
        let mut dice = fastrand::Rng::with_seed(4);
        std::iter::repeat_with(move || Vec3::from_array([0; 3].map(|_| dice.f32() * 40.0 - 20.0)))
            .take(300)
    }

    /// Asked of the function `0xDEF010` in the game's own `UnityPlayer.dll`.
    #[test]
    fn the_noise_is_the_originals() {
        for (place, expected) in [
            (Vec3::new(0.25, 0.5, 0.75), [-0.4893856, 0.15926576]),
            (Vec3::new(6.15, -2.28, 39.45), [-0.08968892, -0.7053124]),
            (Vec3::new(-3.17, 25.02, 0.33), [1.3383743, 0.02849547]),
            (Vec3::new(-2.1375, -90.15, 29.97), [-0.45475253, 0.92777574]),
        ] {
            let found = slopes(place);
            let distance = found.distance(Vec2::from(expected));
            assert!(distance < 2e-5, "{found} instead of {expected:?}");
        }
    }

    #[test]
    fn it_neither_gathers_nor_scatters() {
        const STEP: f32 = 0.02;
        for place in places() {
            let flow: f32 = [Vec3::X, Vec3::Y, Vec3::Z]
                .iter()
                .map(|&axis| {
                    let [after, before] =
                        [STEP, -STEP].map(|step| wind(place + axis * step, 1.0, 0.0));
                    (after - before).dot(axis)
                })
                .sum();
            assert!((flow / (2.0 * STEP)).abs() < 0.05, "{flow} at {place}");
        }
    }

    #[test]
    fn it_is_smooth_and_blows_about_as_strong_as_its_name_says() {
        for frequency in [0.1, 1.0] {
            let mut strength = 0.0;
            for place in places() {
                let place = place / frequency;
                let near = place + Vec3::splat(1e-3 / frequency);
                let change = wind(place, frequency, 0.0) - wind(near, frequency, 0.0);
                assert!(change.length() < 0.05, "{change} at {place}");
                strength += wind(place, frequency, 0.0).length() / 300.0;
            }
            assert!((0.5..2.0).contains(&strength), "{strength}");
        }
    }

    #[test]
    fn a_field_that_scrolls_changes_with_the_time() {
        let place = Vec3::new(3.0, 1.0, -8.0);
        let [now, soon, later] = [0.0, 0.01, 4.0].map(|scrolled| wind(place, 0.5, scrolled));
        assert!(now.distance(soon) < 0.05 && now.distance(later) > 0.1);
    }
}
