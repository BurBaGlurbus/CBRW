//! What the graphics card makes out of small pictures and scenes.

use super::{
    MATERIALS_WRITE_LIGHT,
    reference::{self, Canvas},
    studio::Studio,
    treatment::{Lens, Still, Treatment},
};
use crate::ui::fade::Wait;
use bevy::{core_pipeline::prepass::DepthPrepass, pbr::ScreenSpaceTransmission, prelude::*};
use fps_controller::settings::GameSettings;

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

fn plain() -> Treatment {
    Treatment {
        has_occlusion: false,
        ..written()
    }
}

/// How bright each pixel is written, from 0 to 1.
fn greys(picture: &[[f32; 4]]) -> Vec<f32> {
    picture
        .iter()
        .map(|pixel| shade(pixel[1]) / 255.0)
        .collect()
}

const EYE: Vec3 = Vec3::new(0.0, 1.6, 0.0);

fn eye() -> Transform {
    Transform::from_translation(EYE).looking_at(Vec3::new(-1.5, 0.3, -4.0), Vec3::Y)
}

/// How far away the inner corner of a room is: the floor, and two walls which are 3 high.
fn distance_to_the_room(pixel: UVec2) -> f32 {
    let place = (pixel.as_vec2() + 0.5) / SIZE.as_vec2() * 2.0 - 1.0;
    let view = half_view() * place * Vec2::new(1.0, -1.0);
    let direction = eye().rotation * view.extend(-1.0);
    let floor = -EYE.y / direction.y;
    let walls = [-3.0 / direction.x, -5.0 / direction.z];
    let wall = walls.into_iter().filter(|&wall| wall > 0.0);
    let wall = wall.fold(f32::INFINITY, f32::min);
    if floor > 0.0 && floor < wall {
        floor
    } else if EYE.y + wall * direction.y < 3.0 {
        wall
    } else {
        f32::INFINITY
    }
}

fn build_the_room(studio: &mut Studio, grey: f32) {
    let turned = |x: f32, z: f32| Quat::from_euler(EulerRot::ZYX, z, 0.0, x);
    let quarter = std::f32::consts::FRAC_PI_2;
    let place = |x, y, z, turn| Transform::from_xyz(x, y, z).with_rotation(turn);
    let wall = Plane3d::default().mesh().size(40.0, 40.0);
    studio.place(wall, place(0.0, 0.0, 0.0, Quat::IDENTITY), grey);
    studio.place(wall, place(-3.0, -17.0, 0.0, turned(0.0, -quarter)), grey);
    studio.place(wall, place(0.0, -17.0, -5.0, turned(quarter, 0.0)), grey);
    studio.aim(eye(), projection());
}

/// Of the pixels that lie beside pixels at quite another distance.
fn is_at_an_edge(distances: &Canvas<f32>, place: usize) -> bool {
    let place = place as i32;
    let width = SIZE.x as i32;
    let own = IVec2::new(place % width, place / width);
    let steps = [IVec2::X, IVec2::Y, IVec2::NEG_X, IVec2::NEG_Y];
    let mut around = steps.map(|step| distances.at(own + step)).into_iter();
    around.any(|other| (other > 1.0) != (distances.at(own) > 1.0))
}

#[test]
#[ignore = "needs a graphics card"]
fn corners_are_as_dark_as_on_the_processor() {
    const GREY: f32 = 0.4;
    let distances = Canvas::new(SIZE, |pixel| {
        let distance = distance_to_the_room(pixel);
        if distance.is_finite() {
            distance / Treatment::default().far
        } else {
            1e5
        }
    });
    let openness = reference::openness(&distances, half_view().x);
    let darkest = openness.pixels.iter().copied().fold(1.0, f32::min);
    assert!(darkest < 0.75, "nothing is darker than {darkest}");
    let mut studio = Studio::new(SIZE.to_array(), written());
    build_the_room(&mut studio, GREY);
    // The first of several samples does not lie in the middle of the pixel.
    for (msaa, has_prepass, tolerance, most) in [
        (Msaa::Off, false, 0.5, 50),
        (Msaa::Sample2, false, 1.5, 400),
        (Msaa::Sample4, false, 1.5, 400),
        (Msaa::Sample8, false, 1.5, 400),
        (Msaa::Sample4, true, 1.5, 400),
        (Msaa::Off, true, 0.5, 50),
    ] {
        studio.equip(msaa);
        if has_prepass {
            studio.equip((DepthPrepass, ScreenSpaceTransmission::default()));
        }
        let seen = greys(&studio.look());
        let mut wrong = 0;
        for (place, grey) in seen.iter().enumerate() {
            if msaa != Msaa::Off && is_at_an_edge(&distances, place) {
                continue;
            }
            let is_sky = distances.pixels[place] > 1.0;
            let expected = if is_sky {
                0.0
            } else {
                GREY * openness.pixels[place]
            };
            wrong += usize::from((255.0 * (grey - expected)).abs() > tolerance);
        }
        println!(
            "{msaa:?}, {has_prepass}: {wrong} of {} are wrong",
            seen.len()
        );
        assert!(wrong < most, "{msaa:?}, {has_prepass}: {wrong} are wrong");
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn water_is_not_darkened() {
    const WATER: f32 = 0.3;
    let mut studio = Studio::new(SIZE.to_array(), written());
    build_the_room(&mut studio, 0.4);
    // It meets both walls, where the corners would take light away from it.
    let level = Transform::from_xyz(17.0, 0.5, 15.0);
    studio.place_water(Plane3d::default().mesh().size(40.0, 40.0), level, WATER);
    for msaa in [Msaa::Off, Msaa::Sample4] {
        studio.equip((msaa, DepthPrepass, ScreenSpaceTransmission::default()));
        let seen = greys(&studio.look());
        let below = &seen[seen.len() - SIZE.x as usize * 40..];
        for grey in below {
            assert!((grey - WATER).abs() < 0.002, "{msaa:?}: {grey}");
        }
    }
}

/// Something grey whose straight upper edge goes through the middle of the picture, `turn` away
/// from level.
fn place_edge(studio: &mut Studio, grey: f32, turn: f32) {
    let turn = Quat::from_rotation_z(turn.to_radians());
    let middle = turn * Vec3::new(0.0, -50.0, 0.0) + Vec3::new(0.0, 0.004, -10.0);
    let place = Transform::from_translation(middle).with_rotation(turn);
    studio.place(Rectangle::new(100.0, 100.0), place, grey);
}

/// How much of each pixel lies behind that edge.
fn cover(turn: f32) -> Canvas<f32> {
    const PARTS: u32 = 16;
    let up = Vec2::from_angle(turn.to_radians()).perp();
    Canvas::new(SIZE, |pixel| {
        let parts = Canvas::new(UVec2::splat(PARTS), |part| {
            let place = pixel.as_vec2() + (part.as_vec2() + 0.5) / PARTS as f32;
            let view = (place / SIZE.as_vec2() * 2.0 - 1.0) * half_view() * Vec2::new(10.0, -10.0);
            f32::from((view - Vec2::new(0.0, 0.004)).dot(up) < 0.0)
        });
        parts.pixels.iter().sum::<f32>() / (PARTS * PARTS) as f32
    })
}

/// How wrong the pixels are that the edge goes through, on average.
fn error_of(seen: &[f32], cover: &Canvas<f32>, grey: f32) -> f32 {
    let pairs = seen.iter().zip(&cover.pixels);
    let edge = pairs.filter(|&(_, &cover)| cover > 0.0 && cover < 1.0);
    let errors: Vec<f32> = edge
        .map(|(seen, cover)| (seen / grey - cover).abs())
        .collect();
    errors.iter().sum::<f32>() / errors.len() as f32
}

const TURNS: [f32; 4] = [4.0, 21.0, 50.0, 85.0];

#[test]
#[ignore = "needs a graphics card"]
fn edges_get_smoother_with_more_samples() {
    const GREY: f32 = 0.4;
    for turn in TURNS {
        let cover = cover(turn);
        let mut studio = studio(plain());
        place_edge(&mut studio, GREY, turn);
        let errors = [Msaa::Off, Msaa::Sample2, Msaa::Sample4, Msaa::Sample8].map(|msaa| {
            studio.equip(msaa);
            error_of(&greys(&studio.look()), &cover, GREY)
        });
        println!("{turn} degrees: {errors:?}");
        assert!(errors[0] > 0.15 && errors[3] < 0.06, "{turn}: {errors:?}");
        let gets_better = errors.windows(2).all(|pair| pair[1] < 0.8 * pair[0]);
        assert!(gets_better, "{turn}: {errors:?}");
    }
}

#[test]
#[ignore = "needs a graphics card, and the original's tables"]
fn lines_are_smooth_without_samples() {
    const GREY: f32 = 0.4;
    for turn in TURNS {
        let cover = cover(turn);
        let mut studio = studio(plain());
        studio.redecorate(|art, images| art.set_tables(images));
        place_edge(&mut studio, GREY, turn);
        let rough = error_of(&greys(&studio.look()), &cover, GREY);
        studio.treat(Treatment {
            is_smoothed: true,
            ..plain()
        });
        let smooth = error_of(&greys(&studio.look()), &cover, GREY);
        println!("{turn} degrees: {rough} before, {smooth} after");
        assert!(
            smooth < 0.4 * rough,
            "{turn}: {rough} before, {smooth} after"
        );
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn the_background_looks_as_it_is_written() {
    let mut studio = studio(plain());
    studio.equip(Camera {
        // Below the middle nothing shines.
        clear_color: ClearColorConfig::Custom(Color::srgb(0.1, 0.4, 0.3)),
        ..default()
    });
    for holds_light in [false, true] {
        studio.treat(Treatment {
            holds_light,
            ..plain()
        });
        for grey in greys(&studio.look()) {
            assert!((grey - 0.4).abs() < 0.002, "{holds_light}: {grey}");
        }
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn glass_is_mixed_with_written_colours() {
    let mut studio = studio(plain());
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

/// Prints it. The times only mean something while nobody else uses the graphics card, and once it
/// runs at its full speed (`nvidia-smi`).
#[test]
#[ignore = "needs a graphics card, and time"]
fn how_long_every_step_takes() {
    for (name, treatment, msaa) in [
        ("the game", written(), Msaa::Sample2),
        (
            "the menu",
            Treatment {
                is_smoothed: true,
                ..written()
            },
            Msaa::Sample2,
        ),
    ] {
        let mut studio = Studio::new([2560, 1440], treatment);
        build_the_room(&mut studio, 0.4);
        studio.equip(msaa);
        println!("{name}:");
        for (part, milliseconds) in studio.time(1500) {
            println!("  {part}: {milliseconds:.3} ms");
        }
    }
}

/// Wants other shaders for everything in the picture.
#[test]
#[ignore = "needs a graphics card"]
fn nothing_vanishes_when_a_setting_changes() {
    let mut studio = studio(plain());
    studio.equip(Lens::Eyes);
    let settings = GameSettings {
        ambient_occlusion: false,
        anti_aliasing: 0,
        ..default()
    };
    studio.set(settings.clone());
    studio.place(
        Rectangle::new(100.0, 100.0),
        Transform::from_xyz(0.0, 0.0, -10.0),
        if MATERIALS_WRITE_LIGHT {
            light(0.4)
        } else {
            0.4
        },
    );
    for anti_aliasing in [2, 0, 1] {
        let pictures = studio.watch(12, |studio| {
            studio.set(GameSettings {
                anti_aliasing,
                ..settings.clone()
            });
        });
        for (number, picture) in pictures.iter().enumerate() {
            let greys = greys(picture);
            let darkest = greys.iter().copied().fold(1.0, f32::min);
            assert!(
                darkest > 0.395,
                "{anti_aliasing}: {darkest} in picture {number}"
            );
        }
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn a_kept_picture_is_shown_until_the_shaders_are_there() {
    let mut studio = Studio::new([8, 8], written());
    let [old, new] = [0.2, 0.4].map(|grey| [grey; 64]);
    studio.equip(Still::Keeps);
    assert!((shade(develop(&mut studio, &old)[0]) - 51.0).abs() < 0.3);
    studio.equip(Still::Shows(UVec2::splat(8), Wait::default()));
    assert!((shade(develop(&mut studio, &new)[0]) - 51.0).abs() < 0.3);
    studio.equip(Still::Off);
    assert!((shade(develop(&mut studio, &new)[0]) - 102.0).abs() < 0.3);
}
