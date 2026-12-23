//! The mark that turns while something is on its way: the original's film "Buffering"
//! (`sharedassets0.assets` #620), in which an arc runs around once.

use super::{
    art::{Picture, StandIn},
    kit::{covering, sized},
};
use crate::ui::menu::unit;
use bevy::{prelude::*, ui::UiSystems};

/// `importers/import_online.py` puts all pictures of the film on one sheet.
const SHEET: &str = "waiting";
const PICTURES: u32 = 38;
const COLUMNS: u32 = 8;
/// The width and the height of a picture.
const SIZE: f32 = 100.0;
/// Pictures per second.
const RATE: f32 = 60.0;

/// How many seconds of the film have been shown.
#[derive(Component, Default)]
struct Film(f32);

/// A ring with a gap, for as long as the film has not been read.
#[derive(Component)]
struct Ring;

/// The mark in a box of this size.
pub fn waiting_mark(size: f32, color: Color) -> impl Bundle {
    let film = ImageNode { color, ..default() };
    (
        Pickable::IGNORE,
        sized(size, size),
        children![
            (Film::default(), Picture(SHEET), film, covering()),
            ring(size, color),
        ],
    )
}

/// As wide and as thick as the arc of the film.
fn ring(size: f32, color: Color) -> impl Bundle {
    (
        Ring,
        StandIn(SHEET),
        UiTransform::default(),
        Node {
            position_type: PositionType::Absolute,
            left: percent(5),
            top: percent(5),
            width: percent(90),
            height: percent(90),
            border: UiRect::all(unit(0.08 * size)),
            border_radius: BorderRadius::MAX,
            ..default()
        },
        BorderColor {
            top: color.with_alpha(0.1),
            ..BorderColor::all(color)
        },
    )
}

/// Where the picture of this moment is on the sheet.
fn place_on_sheet(seconds: f32) -> Rect {
    let number = (seconds * RATE) as u32 % PICTURES;
    let place = UVec2::new(number % COLUMNS, number / COLUMNS).as_vec2();
    Rect::from_corners(place * SIZE, (place + 1.0) * SIZE)
}

fn play(time: Res<Time>, mut films: Query<(&mut Film, &mut ImageNode)>) {
    for (mut film, mut node) in &mut films {
        let place = Some(place_on_sheet(film.0));
        film.0 += time.delta_secs();
        if node.rect != place {
            node.rect = place;
        }
    }
}

fn turn(time: Res<Time>, mut rings: Query<&mut UiTransform, With<Ring>>) {
    for mut ring in &mut rings {
        ring.rotation = Rot2::radians(5.0 * time.elapsed_secs_wrapped());
    }
}

pub fn install(app: &mut App) {
    app.add_systems(PostUpdate, (play, turn).before(UiSystems::Prepare));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{f32::consts::TAU, fs, path::Path};

    #[test]
    fn the_pictures_follow_each_other_and_begin_again() {
        let corner = |number: f32| place_on_sheet((number + 0.5) / RATE).min / SIZE;
        assert_eq!(corner(0.0), Vec2::ZERO);
        assert_eq!(corner(7.0), Vec2::new(7.0, 0.0));
        assert_eq!(corner(8.0), Vec2::new(0.0, 1.0));
        assert_eq!(corner(37.0), Vec2::new(5.0, 4.0));
        assert_eq!(corner(38.0), Vec2::ZERO);
    }

    /// The arc grows at the top, runs around clockwise and goes where it has come from.
    #[test]
    #[ignore = "reads the original's files"]
    fn the_arc_runs_around_once() {
        let sheet = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/online/waiting.rgba");
        let sheet = fs::read(sheet).unwrap();
        let width = (COLUMNS as f32 * SIZE) as usize;
        // How much there is to see in a picture, and at which part of the way around its middle is.
        let look = |number: u32| {
            let place = place_on_sheet((number as f32 + 0.5) / RATE);
            let mut middle = Vec2::ZERO;
            let mut seen = 0.0;
            for pixel in 0..(SIZE * SIZE) as usize {
                let (x, y) = (pixel % SIZE as usize, pixel / SIZE as usize);
                let at = (place.min.y as usize + y) * width + place.min.x as usize + x;
                let opacity = f32::from(sheet[4 * at + 3]) / 255.0;
                seen += opacity;
                middle += opacity * (Vec2::new(x as f32, y as f32) + 0.5 - 0.5 * SIZE);
            }
            (seen, (middle.x.atan2(-middle.y) / TAU).rem_euclid(1.0))
        };
        let looks: Vec<(f32, f32)> = (0..PICTURES).map(look).collect();
        let (begin, end) = looks.split_at(20);
        assert_eq!(begin[0].0, 0.0);
        assert!(begin.is_sorted_by(|before, after| before.0 < after.0));
        assert!(end.is_sorted_by(|before, after| before.0 > after.0));
        assert!(looks[1..].is_sorted_by(|before, after| before.1 < after.1));
        // It is longest at the bottom.
        let (seen, way) = begin[19];
        assert!(seen > 780.0 && (0.49..0.51).contains(&way), "{seen}, {way}");
        assert!(end[17].1 > 0.99);
    }
}
