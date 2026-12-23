//! Signs between the letters of a text that no font has. The original finds most of them in the sheet
//! "EmojiOne" of TextMesh Pro. Here a picture tells for every point how far the edge of a sign is, as
//! those of the fonts do, and so the signs are drawn like letters.

use bevy::prelude::*;
use std::f32::consts::PI;

/// The descriptions of the modes are lists. This stands in front of each line and comes from a font
/// that has no picture. Its step, height above the line and radius, in font sizes.
const BULLET: char = '•';
const BULLET_ADVANCE: f32 = 0.34;
const BULLET_HEIGHT: f32 = 0.3;
const BULLET_RADIUS: f32 = 0.105;
/// Stands for the star that the original writes behind the names of items: `<sprite=4>` of that
/// sheet. It is as high as the capital letters of Roboto and takes a square.
pub const STAR: char = '\u{e004}';
/// Its step, its height above the line and the distances of its points and of the corners between
/// them from its middle, in font sizes.
const STAR_ADVANCE: f32 = 0.927;
const STAR_HEIGHT: f32 = 0.341;
const STAR_POINTS: f32 = 0.3015;
const STAR_CORNERS: f32 = 0.1519;
/// Two more signs of that sheet, a disc for the page that shows and a ring for every other one:
/// `<sprite=3>` and `<sprite=7>`. The original only writes them in Liberation Sans.
pub const PAGE_HERE: char = '\u{e003}';
pub const OTHER_PAGE: char = '\u{e007}';
/// Their step, their height above the line, their radius and that of the hole, in font sizes.
const PAGE_ADVANCE: f32 = 0.906;
const PAGE_HEIGHT: f32 = 0.366;
const PAGE_RADIUS: f32 = 0.428;
const PAGE_HOLE: f32 = 0.3015;

/// So many points of the picture are one font size.
pub(super) const POINTS: f32 = 40.0;
/// So many points are between the edge of a sign and the end of what the picture can tell.
pub(super) const REACH: f32 = 6.0;
/// Each sign has a square of so many points.
const CELL: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sign {
    Bullet,
    Star,
    PageHere,
    OtherPage,
}

impl Sign {
    /// In the order of their squares in the picture.
    const ALL: [Self; 4] = [Self::Bullet, Self::Star, Self::PageHere, Self::OtherPage];

    pub fn of(letter: char) -> Option<Self> {
        match letter {
            BULLET => Some(Self::Bullet),
            STAR => Some(Self::Star),
            PAGE_HERE => Some(Self::PageHere),
            OTHER_PAGE => Some(Self::OtherPage),
            _ => None,
        }
    }

    /// Its step from one letter to the next, in font sizes.
    pub fn advance(self) -> f32 {
        match self {
            Self::Bullet => BULLET_ADVANCE,
            Self::Star => STAR_ADVANCE,
            Self::PageHere | Self::OtherPage => PAGE_ADVANCE,
        }
    }

    /// How high its middle stands above the line, in font sizes.
    pub fn height(self) -> f32 {
        match self {
            Self::Bullet => BULLET_HEIGHT,
            Self::Star => STAR_HEIGHT,
            Self::PageHere | Self::OtherPage => PAGE_HEIGHT,
        }
    }

    /// Its square in the picture, in points.
    pub fn source(self) -> Rect {
        let corner = Vec2::new((CELL * self as usize) as f32, 0.0);
        Rect::from_corners(corner, corner + CELL as f32)
    }

    /// How far within the edge a place is, seen from the middle, in font sizes.
    fn depth(self, place: Vec2) -> f32 {
        let distance = place.length();
        match self {
            Self::Bullet => BULLET_RADIUS - distance,
            Self::Star => depth_in_star(place),
            Self::PageHere => PAGE_RADIUS - distance,
            Self::OtherPage => (PAGE_RADIUS - distance).min(distance - PAGE_HOLE),
        }
    }
}

/// The star stands upright.
fn depth_in_star(place: Vec2) -> f32 {
    /// Between the ways from the middle to a point and to the next corner.
    const STEP: f32 = PI / 5.0;
    // Everywhere is like the way from a point to one of its corners.
    let point = Vec2::new(STAR_POINTS, 0.0);
    let edge = STAR_CORNERS * Vec2::from_angle(STEP) - point;
    let turn = Vec2::new(-place.y, place.x).to_angle();
    let turn = (turn + STEP).rem_euclid(2.0 * STEP) - STEP;
    let place = place.length() * Vec2::from_angle(turn.abs());
    edge.perp_dot(place - point) / edge.length()
}

/// The picture of all signs: its width and height, and the distances of its points, which are 0.5 at
/// the edge of a sign.
pub(super) fn picture() -> ([usize; 2], Vec<u8>) {
    let size = [CELL * Sign::ALL.len(), CELL];
    let points = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| [x, y]));
    let distances = points.map(|[x, y]| {
        let sign = Sign::ALL[x / CELL];
        let place = Vec2::new((x % CELL) as f32, y as f32) + 0.5 - 0.5 * CELL as f32;
        let distance = 0.5 + 0.5 * sign.depth(place / POINTS) * POINTS / REACH;
        (255.0 * distance).round().clamp(0.0, 255.0) as u8
    });
    (size, distances.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Is there anything of a sign at this place, seen from its middle, in font sizes?
    fn is_painted(sign: Sign, place: Vec2) -> bool {
        let ([width, _], distances) = picture();
        let point = (sign.source().center() + POINTS * place).as_uvec2();
        distances[point.y as usize * width + point.x as usize] > 127
    }

    #[test]
    fn a_star_stands_on_two_feet() {
        let is_painted = |x, y| is_painted(Sign::Star, Vec2::new(x, y));
        // Its middle, the point at the top, and the room beside that and between its feet.
        assert!(is_painted(0.0, 0.0) && is_painted(0.0, -0.225));
        assert!(!is_painted(-0.2, -0.225) && !is_painted(0.0, 0.225));
        assert!(is_painted(-0.15, 0.19) && is_painted(0.15, 0.19));
    }

    #[test]
    fn pages_are_a_disc_and_a_ring() {
        for (sign, is_filled) in [(Sign::PageHere, true), (Sign::OtherPage, false)] {
            let is_painted = |right: f32| is_painted(sign, Vec2::new(right, 0.0));
            assert_eq!(is_painted(0.0), is_filled);
            assert!(is_painted(0.5 * (PAGE_HOLE + PAGE_RADIUS)));
            assert!(!is_painted(PAGE_RADIUS + 0.03));
        }
    }

    /// Nothing shows at the edge of a square, even if a font size is only 8 pixels and an edge as soft
    /// as one of them.
    #[test]
    fn every_sign_has_room_in_its_square() {
        const NOTHING: f32 = 0.5 - 0.5 * POINTS / (std::f32::consts::SQRT_2 * REACH * 8.0);
        let ([width, height], distances) = picture();
        assert_eq!(distances.len(), width * height);
        for (place, distance) in distances.iter().enumerate() {
            let [x, y] = [place % width % CELL, place / width];
            let is_at_the_edge = [x, y].iter().any(|&at| at == 0 || at == CELL - 1);
            let is_empty = f32::from(*distance) / 255.0 < NOTHING;
            assert!(!is_at_the_edge || is_empty, "{x}, {y}: {distance}");
        }
    }
}
