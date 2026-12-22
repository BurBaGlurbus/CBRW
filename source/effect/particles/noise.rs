//! The wind field of `NoiseModule`. Unity's manual calls it curl noise made out of Perlin
//! noise, so it swirls but neither gathers nor scatters what drifts in it.

use bevy::prelude::*;

/// The edges of a cube, as in Perlin's improved noise.
const EDGES: [Vec3; 12] = [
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
];

fn edge(cell: IVec3, channel: u32) -> Vec3 {
    let mut hash = channel.wrapping_mul(0x9E37_79B9);
    for part in cell.to_array() {
        hash = (hash ^ part as u32).wrapping_mul(0x85EB_CA6B);
        hash ^= hash >> 15;
    }
    EDGES[hash as usize % EDGES.len()]
}

/// How fast Perlin noise grows in every direction at a place. Each channel is another noise.
fn slope(place: Vec3, channel: u32) -> Vec3 {
    let cell = place.floor();
    let inside = place - cell;
    let fade = |t: Vec3| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let fade_slope = |t: Vec3| 30.0 * t * t * (t * (t - 2.0) + 1.0);
    let (after, growth) = (fade(inside), fade_slope(inside));
    let mut slope = Vec3::ZERO;
    for number in 0..8 {
        let corner = IVec3::new(number & 1, number >> 1 & 1, number >> 2);
        let far = corner.as_vec3();
        let edge = edge(cell.as_ivec3() + corner, channel);
        let height = edge.dot(inside - far);
        // Along each axis the near corner loses what the far one gains.
        let share = far * after + (1.0 - far) * (1.0 - after);
        let gain = (2.0 * far - 1.0) * growth;
        slope += edge * share.element_product();
        slope += height
            * Vec3::new(
                gain.x * share.y * share.z,
                share.x * gain.y * share.z,
                share.x * share.y * gain.z,
            );
    }
    slope
}

/// The wind at a place, about as strong as one metre per second.
pub fn wind(place: Vec3) -> Vec3 {
    let [x, y, z] = [0, 1, 2].map(|channel| slope(place, channel));
    Vec3::new(z.y - y.z, x.z - z.x, y.x - x.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> impl Iterator<Item = Vec3> {
        let mut dice = fastrand::Rng::with_seed(4);
        std::iter::repeat_with(move || Vec3::from_array([0; 3].map(|_| dice.f32() * 40.0 - 20.0)))
            .take(300)
    }

    #[test]
    fn it_neither_gathers_nor_scatters() {
        const STEP: f32 = 0.02;
        for place in places() {
            let flow: f32 = [Vec3::X, Vec3::Y, Vec3::Z]
                .iter()
                .map(|&axis| (wind(place + axis * STEP) - wind(place - axis * STEP)).dot(axis))
                .sum();
            assert!((flow / (2.0 * STEP)).abs() < 0.05, "{flow} at {place}");
        }
    }

    #[test]
    fn it_is_smooth_and_blows_about_as_strong_as_its_name_says() {
        let mut strength = 0.0;
        for place in places() {
            let near = wind(place) - wind(place + Vec3::splat(1e-3));
            assert!(near.length() < 0.05, "{near} at {place}");
            strength += wind(place).length() / 300.0;
        }
        assert!((0.5..2.0).contains(&strength), "{strength}");
    }
}
