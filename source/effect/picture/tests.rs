//! What the graphics card makes out of small pictures and scenes.

use super::{
    reference::{self, Canvas},
    studio::Studio,
    treatment::{Lens, Still, Treatment},
};
use crate::ui::fade::Wait;
use bevy::{
    core_pipeline::prepass::{DepthPrepass, MotionVectorPrepass},
    pbr::ScreenSpaceTransmission,
    prelude::*,
};
use fps_controller::settings::GameSettings;
use std::{fs, path::PathBuf};

/// Where this module is.
const HERE: &str = "source/effect/picture";
/// The picture has half floats, whose last digit is worth this much of the 255 steps of the screen
/// in its brighter half.
const LAST_DIGIT: f32 = 255.0 / 2048.0;

fn light(written: f32) -> f32 {
    Color::srgb(written, 0.0, 0.0).to_linear().red
}

fn written(light: f32) -> f32 {
    Color::linear_rgb(light, 0.0, 0.0).to_srgba().red
}

/// The picture that a camera makes out of these greys. From here on they go from 0 to 255.
fn develop(studio: &mut Studio, greys: &[f32]) -> Vec<f32> {
    let picture: Vec<_> = greys.iter().map(|&grey| [grey, grey, grey, 1.0]).collect();
    let developed = studio.develop(&picture);
    assert!(developed.iter().all(|pixel| pixel[3] == 1.0));
    developed.iter().map(|pixel| 255.0 * pixel[1]).collect()
}

/// All files of the game's source whose names end like this, with what is in them.
fn sources(ending: &str) -> Vec<(PathBuf, String)> {
    let mut folders = vec![PathBuf::from("source")];
    let mut found = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).expect("a folder of the source") {
            let path = entry.expect("a file of the source").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|own| own == ending) {
                let text = fs::read_to_string(&path).expect("text");
                found.push((path, text));
            }
        }
    }
    found
}

/// What stands in the functions of a shader that give a pixel its colour.
fn colouring(shader: &str) -> impl Iterator<Item = &str> {
    let functions = shader.split("@fragment").skip(1);
    functions.filter_map(|rest| {
        let (head, body) = rest.split_once('{')?;
        let mut depth = 1;
        let end = body.find(|letter| {
            depth += match letter {
                '{' => 1,
                '}' => -1,
                _ => 0,
            };
            depth == 0
        })?;
        // A shader of shadows returns nothing.
        head.contains("->").then(|| &body[..end])
    })
}

/// The picture holds colours as they are written, and Bevy's own shaders would put light into it.
#[test]
fn everything_in_the_world_ends_with_the_colours_of_the_original() {
    let mut count = 0;
    for (path, shader) in sources("wesl") {
        // The steps work with the whole picture, and the interface is no part of the world.
        if path.starts_with(HERE) || path.ends_with("ui/canvas.wesl") {
            continue;
        }
        for body in colouring(&shader) {
            let mut colours = body.split("return ").skip(1).peekable();
            let is_right = colours.peek().is_some() && colours.all(|it| it.starts_with("finish("));
            assert!(is_right, "{path:?} has to end with `light::finish`");
            count += 1;
        }
    }
    assert!(count >= 7, "only {count} shaders");

    let bare = ["Assets", "MeshMaterial3d"].map(|kind| format!("{kind}<StandardMaterial>"));
    for (path, text) in sources("rs") {
        let is_bare = bare.iter().any(|kind| text.contains(kind));
        // The scenes of the tests here have plain colours, which count as written.
        let is_known = path.starts_with(HERE);
        assert!(is_known || !is_bare, "{path:?} needs `light::LitMaterial`");
    }
}

/// The interface has one shader for written colours. Bevy would draw all this with others, which mix
/// light.
#[test]
fn nothing_of_the_interface_needs_another_shader() {
    let shapes = [
        ["Box", "Shadow"],
        ["Background", "Gradient"],
        ["Border", "Gradient"],
        ["Ui", "Material"],
        ["Material", "Node"],
        ["NodeImageMode::", "Sliced"],
        ["NodeImageMode::", "Tiled"],
        ["Rgba8Unorm", "Srgb"],
    ];
    // It has a picture of its own, without an interface.
    let known = ["source/light/preview.rs", "source/ui/canvas.rs"];
    for (path, text) in sources("rs") {
        for shape in shapes.map(|parts| parts.concat()) {
            let is_known = known.iter().any(|known| path.ends_with(known));
            assert!(
                is_known || !text.contains(&shape),
                "{path:?}: `ui::canvas` knows no {shape}"
            );
        }
    }
}

/// The picture of another camera would hold light, and be filled with it.
#[test]
fn every_camera_of_the_world_has_a_treatment() {
    let known = [HERE, "source/light/preview.rs"];
    let plain = format!("{}3d::default()", "Camera");
    for (path, text) in sources("rs") {
        let is_known = known.iter().any(|known| path.starts_with(known));
        let is_plain = text.contains(&plain);
        assert!(is_known || !is_plain, "{path:?} needs `picture::camera`");
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn colours_leave_as_they_are_written() {
    let mut studio = Studio::new([16, 16], Treatment::default());
    // Below the middle nothing shines.
    for (shines, count) in [(true, 128), (false, 256)] {
        studio.treat(Treatment {
            shines,
            ..default()
        });
        let greys: Vec<f32> = (0..256).map(|at| (at % count) as f32 / 255.0).collect();
        for (before, after) in greys.iter().zip(develop(&mut studio, &greys)) {
            assert!(
                (255.0 * before - after).abs() <= LAST_DIGIT,
                "{before} became {after}"
            );
        }
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn noise_moves_a_colour_by_less_than_the_screen_can_show() {
    const COUNT: u32 = 1024;
    let mut studio = Studio::new([32, 32], Treatment::default());
    // Everything between two colours of the screen. The noise says how many become the brighter
    // one.
    let between = (0..COUNT).map(|at| (102.0 + (at as f32 + 0.5) / COUNT as f32) / 255.0);
    let between: Vec<f32> = between.collect();
    // `sign(n) * (1 - sqrt(1 - |n|))` for n = -1, -0.498, 0.498 and 1.
    for (noise, step) in [(0, -1.0), (64, -0.2915), (191, 0.2915), (255, 1.0)] {
        studio.redecorate(|art, images| art.set_noise(images, noise));
        let seen = develop(&mut studio, &between);
        let is_whole = |shade: &f32| (shade - shade.round()).abs() < 0.1;
        assert!(seen.iter().all(is_whole), "{seen:?}");
        let mean = seen.iter().sum::<f32>() / COUNT as f32;
        let moved = mean - 102.5;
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
    let mut studio = Studio::new(size.to_array(), Treatment::default());
    studio.redecorate(|art, images| art.set_dirt(images, DIRT));
    for is_fancy in [false, true] {
        studio.treat(Treatment {
            is_fancy,
            ..default()
        });
        let developed = studio.develop(&picture.to_pixels());
        let glow = reference::bloom(&picture, !is_fancy);
        let mut lit = 0;
        for (place, pixel) in developed.iter().enumerate() {
            let own = picture.pixels[place].to_array();
            let added = glow.pixels[place] * Vec3::new(2.0, 1.2, 1.0);
            for ((own, added), after) in own.into_iter().zip(added.to_array()).zip(pixel) {
                let expected = 255.0 * written((light(own) + added).min(1.0));
                lit += usize::from(expected > 255.0 * own + 5.0);
                let after = 255.0 * after;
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
        ..default()
    }
}

/// How bright each pixel is, from 0 to 1.
fn greys(picture: &[[f32; 4]]) -> Vec<f32> {
    picture.iter().map(|pixel| pixel[1]).collect()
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
    let mut studio = Studio::new(SIZE.to_array(), Treatment::default());
    build_the_room(&mut studio, GREY);
    // Half of one is what the 255 steps of the screen take. The first of several samples does not
    // lie in the middle of the pixel.
    for (msaa, has_prepass, tolerance, most) in [
        (Msaa::Off, false, 1.0, 50),
        (Msaa::Sample2, false, 2.0, 400),
        (Msaa::Sample4, false, 2.0, 400),
        (Msaa::Sample8, false, 2.0, 400),
        (Msaa::Sample4, true, 2.0, 400),
        (Msaa::Off, true, 1.0, 50),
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

/// The recording has 1440 rows, and a band below its upper edge is darker than the same walls further
/// down: the most, 2 to 5 %, some 50 rows below the edge. Nothing like it is at the lower edge.
#[test]
fn the_upper_edge_is_darker_as_in_the_recording() {
    let half_width = (85.0_f32.to_radians() / 2.0).tan() * 16.0 / 9.0;
    // A wall is as open in each column, so a narrow piece of the 2560 is enough.
    let wall = Canvas::new(UVec2::new(64, 1440), |_| 0.005);
    let openness = reference::openness(&wall, half_width * 64.0 / 2560.0);
    let share = |rows: std::ops::Range<i32>| {
        let sum: f32 = rows.clone().map(|y| openness.at(IVec2::new(32, y))).sum();
        sum / rows.len() as f32
    };
    let bands: Vec<f32> = (0..15)
        .map(|band| share(20 * band..20 * (band + 1)))
        .collect();
    let darkest = bands.iter().copied().fold(1.0, f32::min);
    assert!((0.94..0.98).contains(&darkest), "{bands:?}");
    let place = bands.iter().position(|&band| band == darkest);
    assert!(
        place.is_some_and(|place| (1..=3).contains(&place)),
        "{bands:?}"
    );
    let others = [bands[14], share(720..1080), share(1300..1440)];
    for other in others {
        assert!((other - 1.0).abs() < 0.003, "{others:?}");
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn water_is_not_darkened() {
    const WATER: f32 = 0.2;
    let mut studio = Studio::new(SIZE.to_array(), Treatment::default());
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
    for grey in greys(&studio.look()) {
        assert!((grey - 0.4).abs() < 0.002, "{grey}");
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

/// Dark on the left and grey on the right, with the edge at so many pixels from the left.
fn two_sides(edge: u32) -> Canvas {
    Canvas::new(SIZE, |pixel| {
        Vec3::splat(if pixel.x < edge { 0.1 } else { 0.4 })
    })
}

/// How far around its middle an edge in this row is spread, in pixels, and where the middle is.
/// `value` says how the numbers add up.
fn spread(row: &[f32], value: impl Fn(f32) -> f32) -> (f32, f32) {
    let steps: Vec<f32> = row
        .windows(2)
        .map(|pair| value(pair[1]) - value(pair[0]))
        .collect();
    let total: f32 = steps.iter().sum();
    let at = |place: usize| place as f32 + 1.0;
    let mean = |of: &dyn Fn(f32) -> f32| {
        let parts = steps.iter().enumerate();
        parts.map(|(place, step)| step * of(at(place))).sum::<f32>() / total
    };
    let middle = mean(&|place| place);
    let square = mean(&|place| (place - middle) * (place - middle));
    (square.max(0.0).sqrt(), middle)
}

fn middle_row(picture: &[f32]) -> &[f32] {
    let width = SIZE.x as usize;
    let start = SIZE.y as usize / 2 * width;
    &picture[start..start + width]
}

#[test]
#[ignore = "needs a graphics card"]
fn only_the_figure_in_the_menu_is_sharp() {
    let edge = SIZE.x / 2;
    let half_row = |distance: f32, fov: f32| {
        let mut studio = studio(Treatment {
            is_focused: true,
            ..plain()
        });
        let projection = PerspectiveProjection {
            fov: fov.to_radians(),
            ..projection()
        };
        studio.aim(Transform::IDENTITY, projection);
        let place = |x, z: f32| Transform::from_xyz(x, 0.0, -z);
        studio.place(
            Rectangle::new(4000.0, 4000.0),
            place(0.0, 1.01 * distance),
            0.1,
        );
        studio.place(Rectangle::new(2000.0, 4000.0), place(1000.0, distance), 0.4);
        let seen = greys(&studio.look());
        middle_row(&seen).to_vec()
    };
    let (sharp, _) = spread(&half_row(12.8, 60.0), light);
    assert!(sharp < 0.6, "{sharp}");
    // `0.046^2 / (0.5 * (12.8 - 0.046) * 0.024 * 141 / 1080 * 2)` of the height, times
    // `1 - 12.8 / 500`: a radius of 7.3 pixels. In a disc of that size, the way to one side is
    // half of the radius on average; the few places that the shader looks at lie further outside.
    // The angle of the picture does not count: the win screen has 5.5 degrees at first.
    for fov in [5.5, 60.0] {
        let row = half_row(500.0, fov);
        let (blurred, middle) = spread(&row, light);
        println!("{fov}: an edge is spread by {blurred} pixels around {middle}");
        assert!((3.0..6.5).contains(&blurred), "{blurred}");
        assert!((middle - edge as f32).abs() < 0.7, "{middle}");
        assert!((row[edge as usize - 20] - 0.1).abs() < 0.003);
        assert!((row[edge as usize + 20] - 0.4).abs() < 0.003);
    }
}

/// Turned by so much, the camera sees everything 12 pixels further on the side.
fn turned() -> Transform {
    let pixel = 2.0 * half_view().x / SIZE.x as f32;
    Transform::from_rotation(Quat::from_rotation_y((12.0 * pixel).atan()))
}

#[test]
#[ignore = "needs a graphics card"]
fn the_sky_is_smeared_when_the_camera_turns() {
    let edge = SIZE.x / 2;
    let smeared = Treatment {
        is_smeared: true,
        ..plain()
    };
    let mut studio = studio(smeared);
    studio.equip(MotionVectorPrepass);
    studio.hang(&two_sides(edge).to_pixels());
    for msaa in [Msaa::Off, Msaa::Sample4] {
        studio.equip(msaa);
        let still = greys(&studio.look());
        let (sharp, _) = spread(middle_row(&still), |grey| grey);
        assert!(sharp < 0.1, "{sharp}");
        let seen = greys(&studio.look_after(|studio| studio.aim(turned(), projection())));
        let row = middle_row(&seen);
        let (wide, middle) = spread(row, |grey| grey);
        println!("{msaa:?}: an edge is spread by {wide} pixels around {middle}");
        // The smear reaches over three quarters of 12 pixels.
        assert!((1.5..3.5).contains(&wide), "{wide}");
        assert!((middle - edge as f32).abs() < 1.0, "{middle}");
        let far = [edge - 8, edge + 8].map(|place| row[place as usize]);
        assert!(
            (far[0] - 0.1).abs() < 0.003 && (far[1] - 0.4).abs() < 0.003,
            "{far:?}"
        );
        studio.aim(Transform::IDENTITY, projection());
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn only_what_moves_is_smeared() {
    let mut studio = studio(Treatment {
        is_smeared: true,
        ..plain()
    });
    studio.equip(MotionVectorPrepass);
    let pixel = 2.0 * half_view().x / SIZE.x as f32 * 10.0;
    // Two boxes on the left and on the right, whose right edges can be told apart.
    let at = |x: f32| Transform::from_xyz(x * pixel, 0.0, -10.0);
    let shape = Rectangle::new(40.0 * pixel, 100.0);
    studio.place(shape, at(-60.0), 0.4);
    let moving = studio.place(shape, at(48.0), 0.4);
    let seen = greys(&studio.look_after(|studio| studio.put(moving, at(60.0))));
    let row = middle_row(&seen);
    let middle = SIZE.x as usize / 2;
    let (still, _) = spread(&row[middle - 60..middle - 20], |grey| grey);
    let (moved, _) = spread(&row[middle + 60..middle + 100], |grey| grey);
    println!("the edges are spread by {still} and {moved} pixels");
    assert!(still < 0.6, "{still}");
    assert!((1.5..3.5).contains(&moved), "{moved}");
}

/// Prints it. The times are a little too long while something else uses the graphics card.
#[test]
#[ignore = "needs a graphics card, and time"]
fn how_long_every_step_takes() {
    for (name, treatment, msaa) in [
        ("the game", Treatment::default(), Msaa::Sample2),
        (
            "the menu, with motion blur",
            Treatment {
                is_smoothed: true,
                is_focused: true,
                is_smeared: true,
                ..default()
            },
            Msaa::Sample2,
        ),
    ] {
        let mut studio = Studio::new([2560, 1440], treatment);
        build_the_room(&mut studio, 0.4);
        studio.equip(msaa);
        if treatment.is_smeared {
            studio.equip(MotionVectorPrepass);
        }
        println!("{name}:");
        for (part, milliseconds) in studio.time(600) {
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
        0.4,
    );
    for (anti_aliasing, motion_blur) in [(2, false), (0, true), (1, true), (1, false)] {
        let pictures = studio.watch(12, |studio| {
            studio.set(GameSettings {
                anti_aliasing,
                motion_blur,
                ..settings.clone()
            });
        });
        for (number, picture) in pictures.iter().enumerate() {
            let greys = greys(picture);
            let darkest = greys.iter().copied().fold(1.0, f32::min);
            assert!(
                darkest > 0.395,
                "{anti_aliasing}, {motion_blur}: {darkest} in picture {number}"
            );
        }
    }
}

#[test]
#[ignore = "needs a graphics card"]
fn a_kept_picture_is_shown_until_the_shaders_are_there() {
    let mut studio = Studio::new([8, 8], Treatment::default());
    let [old, new] = [0.2, 0.4].map(|grey| [grey; 64]);
    studio.equip(Still::Keeps);
    assert!((develop(&mut studio, &old)[0] - 51.0).abs() < 0.1);
    studio.equip(Still::Shows(UVec2::splat(8), Wait::default()));
    assert!((develop(&mut studio, &new)[0] - 51.0).abs() < 0.1);
    studio.equip(Still::Off);
    assert!((develop(&mut studio, &new)[0] - 102.0).abs() < 0.1);
}
