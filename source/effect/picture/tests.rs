//! What the graphics card makes out of small pictures and scenes.

use super::{
    reference::{self, Canvas},
    studio::Studio,
    treatment::Treatment,
};
use bevy::prelude::*;

fn light(written: f32) -> f32 {
    Color::srgb(written, 0.0, 0.0).to_linear().red
}

/// As the screen shows it, from 0 to 255.
fn shade(light: f32) -> f32 {
    255.0 * Color::linear_rgb(light, 0.0, 0.0).to_srgba().red
}

/// The materials write as the original's do.
fn written() -> Treatment {
    Treatment {
        holds_light: false,
        ..default()
    }
}

/// The picture that a camera makes out of these greys.
fn develop(studio: &mut Studio, greys: &[f32]) -> Vec<f32> {
    let picture: Vec<_> = greys.iter().map(|&grey| [grey, grey, grey, 1.0]).collect();
    let developed = studio.develop(&picture);
    assert!(developed.iter().all(|pixel| pixel[3] == 1.0));
    developed.iter().map(|pixel| pixel[1]).collect()
}

#[test]
#[ignore = "needs a graphics card"]
fn dark_colours_leave_as_light() {
    // Below the middle nothing shines.
    let greys: Vec<f32> = (0..128).map(|value| value as f32 / 255.0).collect();
    let lights: Vec<f32> = greys.iter().map(|&value| light(value)).collect();
    let mut studio = Studio::new([16, 8], written());
    for (holds_light, picture) in [(true, &lights), (false, &greys)] {
        studio.treat(Treatment {
            holds_light,
            ..default()
        });
        for (before, after) in greys.iter().zip(develop(&mut studio, picture)) {
            let after = shade(after);
            assert!(
                (255.0 * before - after).abs() < 0.3,
                "{before} became {after}"
            );
        }
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn noise_moves_a_colour_by_less_than_the_screen_can_show() {
    let mut studio = Studio::new([8, 8], written());
    // `sign(n) * (1 - sqrt(1 - |n|))` for n = -1, -0.498, 0.498 and 1.
    for (noise, step) in [(0, -1.0), (64, -0.2915), (191, 0.2915), (255, 1.0)] {
        studio.redecorate(|art, images| art.set_noise(images, noise));
        let moved = shade(develop(&mut studio, &[0.4; 64])[0]) - 102.0;
        assert!((moved - step).abs() < 0.05, "{noise} moved it by {moved}");
    }
}

/// Two lamps in front of a dim pattern. Only one of them is as wide as a pixel of the bloom.
fn lamps(place: UVec2) -> Vec3 {
    match place.to_array() {
        [20, 11] => Vec3::new(60.0, 12.0, 3.0),
        [50..54, 30..33] => Vec3::splat(6.0),
        [x, y] => Vec3::new(0.05, 0.1, 0.2) * (1 + (x / 5 + y / 3) % 3) as f32,
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn lamps_shine_as_on_the_processor() {
    const DIRT: [u8; 4] = [255, 51, 0, 0];
    let size = UVec2::new(96, 54);
    let picture = Canvas::new(size, lamps);
    let mut studio = Studio::new(size.to_array(), written());
    studio.redecorate(|art, images| art.set_dirt(images, DIRT));
    for is_fancy in [false, true] {
        studio.treat(Treatment {
            is_fancy,
            ..written()
        });
        let developed = studio.develop(&picture.to_pixels());
        let glow = reference::bloom(&picture, !is_fancy);
        let mut lit = 0;
        for (place, pixel) in developed.iter().enumerate() {
            let own = picture.pixels[place].to_array();
            let added = glow.pixels[place] * Vec3::new(2.0, 1.2, 1.0);
            for ((own, added), after) in own.into_iter().zip(added.to_array()).zip(pixel) {
                let expected = shade((light(own) + added).min(1.0));
                lit += usize::from(expected > 255.0 * own + 5.0);
                let after = shade(*after);
                let place = [place % 96, place / 96];
                assert!(
                    (expected - after).abs() < 1.0,
                    "{place:?}: {expected}, {after}"
                );
            }
        }
        assert!(lit > 1000, "only {lit} places are lit");
    }
}

const SIZE: UVec2 = UVec2::new(250, 141);
const FOV: f32 = 60.0_f32.to_radians();

fn projection() -> PerspectiveProjection {
    PerspectiveProjection {
        fov: FOV,
        near: 0.18,
        ..default()
    }
}

/// The width and height of the view at a distance of 1, from its middle on.
fn half_view() -> Vec2 {
    let height = (FOV / 2.0).tan();
    Vec2::new(height * SIZE.x as f32 / SIZE.y as f32, height)
}

/// A camera that looks along -Z, without anything that touches greys below the middle.
fn studio(treatment: Treatment) -> Studio {
    let mut studio = Studio::new(SIZE.to_array(), treatment);
    studio.aim(Transform::IDENTITY, projection());
    studio
}

/// How bright each pixel is written, from 0 to 1.
fn greys(picture: &[[f32; 4]]) -> Vec<f32> {
    picture
        .iter()
        .map(|pixel| shade(pixel[1]) / 255.0)
        .collect()
}

#[test]
#[ignore = "needs a graphics card"]
fn the_background_looks_as_it_is_written() {
    let mut studio = studio(written());
    studio.equip(Camera {
        // Below the middle nothing shines.
        clear_color: ClearColorConfig::Custom(Color::srgb(0.1, 0.4, 0.3)),
        ..default()
    });
    for holds_light in [false, true] {
        studio.treat(Treatment {
            holds_light,
            ..written()
        });
        for grey in greys(&studio.look()) {
            assert!((grey - 0.4).abs() < 0.002, "{holds_light}: {grey}");
        }
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn glass_is_mixed_with_written_colours() {
    let mut studio = studio(written());
    let wall = Rectangle::new(100.0, 100.0);
    let at = |distance: f32| Transform::from_xyz(0.0, 0.0, -distance);
    studio.place(wall, at(10.0), 0.2);
    studio.place_glass(wall, at(8.0), 0.8, 0.5);
    studio.place_glass(wall, at(6.0), 0.1, 0.25);
    // 0.2 and 0.8 give 0.5, and three parts of that and one of 0.1 give 0.4.
    for grey in greys(&studio.look()) {
        assert!((grey - 0.4).abs() < 0.002, "{grey}");
    }
}
