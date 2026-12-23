//! Which part of the world each picture of the shadows shows.
//!
//! Unity cuts what a camera sees into slices, puts a sphere around each of them and lets the sun
//! take a picture of every sphere. Spheres look the same from everywhere, so the pictures keep
//! their size when the camera turns ("stable fit", `QualitySettings.shadowProjection`). The
//! formulas are those of the game's own engine (`UnityPlayer.dll` of Unity 2020.3; the numbers
//! behind them are the places of the functions in it). `sun.wesl` reads the pictures.

use bevy::{
    light::cascade::Cascade,
    math::{DMat3, DVec3, DVec4},
    prelude::*,
};
use std::f32::consts::PI;

/// Shadows end in a sphere, whose middle lies in front of the camera: this share of their
/// distance for a view of 0 degrees, and nothing for one of 180 (`0x5CD6C0`).
pub const SPHERE_AHEAD: f32 = 0.4;
/// Where slices end, as shares of what they cover together (quality level "Very Low").
const TWO_SLICES: [f32; 2] = [1.0 / 3.0, 1.0];
const FOUR_SLICES: [f32; 4] = [1.0 / 15.0, 0.2, 7.0 / 15.0, 1.0];

/// The filter must not look over the edge of a picture that lies beside another one, so there are
/// so many texels more (`0x5AE4F9`, like the next four).
pub const MARGIN: f32 = 10.0;
/// From the middle of a sphere to the sun's camera, in radii. The depth of a picture begins and
/// ends at the other two, and the first one lies this many metres nearer to the sun
/// (`shadowNearPlaneOffset` is 3). Whatever is nearer still is pressed onto it.
const CAMERA: f32 = 1.2;
const NEAREST: f32 = 0.1;
const FARTHEST: f32 = 2.3;
pub const IN_FRONT: f32 = 30.0;

/// Where a camera stands and what it sees.
#[derive(Debug, Clone, Copy)]
pub struct Sight {
    pub place: Vec3,
    pub ahead: Vec3,
    pub lens: Lens,
}

/// What a camera has in its picture.
#[derive(Debug, Clone, Copy)]
pub struct Lens {
    /// From the bottom to the top, in radians.
    pub fov: f32,
    /// How much wider than high the picture is.
    pub aspect: f32,
    pub near: f32,
}

/// The sphere around a slice of the view.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sphere {
    /// Metres in front of the camera.
    ahead: f32,
    radius: f32,
}

impl Lens {
    /// Where the middle of all shadows lies, as a share of their distance.
    fn middle(&self) -> f32 {
        SPHERE_AHEAD * (1.0 - self.fov / PI).clamp(0.0, 1.0)
    }

    /// How far a corner of the picture goes aside on each metre ahead.
    fn slope(&self) -> f32 {
        (self.fov / 2.0).tan() * self.aspect.hypot(1.0)
    }

    /// The slices end where the corners of the picture leave the sphere of all shadows. This is
    /// the share of their distance (`0x5AE22F`).
    fn covered(&self) -> f32 {
        let middle = self.middle();
        let corner = self.slope().powi(2) + 1.0;
        let radius = 1.0 - middle;
        let root = middle.powi(2) + corner * (radius.powi(2) - middle.powi(2));
        (middle + root.max(0.0).sqrt()) / corner
    }

    /// How far in front of the camera each slice ends.
    pub fn ends(&self, distance: f32, count: usize) -> Vec<f32> {
        let shares: &[f32] = match count {
            0 | 1 => &[1.0],
            2 => &TWO_SLICES,
            _ => &FOUR_SLICES,
        };
        let depth = (distance - self.near) * self.covered();
        let end = |share| self.near + depth * share;
        shares.iter().map(end).collect()
    }

    fn spheres(&self, distance: f32, count: usize) -> Vec<Sphere> {
        let mut start = self.near;
        let around = |end| {
            let sphere = self.around(start, end);
            start = end;
            sphere
        };
        self.ends(distance, count).into_iter().map(around).collect()
    }

    /// The smallest sphere with all corners of a slice (`0x5D4B7C`).
    fn around(&self, start: f32, end: f32) -> Sphere {
        let slope = self.slope();
        let ahead = end.min((start + end) / 2.0 * (1.0 + slope.powi(2)));
        let radius = (end - ahead).hypot(slope * end);
        Sphere { ahead, radius }
    }
}

/// A sun that takes pictures.
#[derive(Debug, Clone, Copy)]
pub struct Sun {
    pub turn: Quat,
    /// How far shadows reach.
    pub distance: f32,
    /// Number of the pictures, and how many texels each of them is wide.
    pub count: usize,
    pub size: usize,
    /// How many texels whatever stands across the light is made smaller.
    pub inset: f32,
}

impl Sun {
    /// The pictures of what a camera sees, from the nearest to the farthest.
    pub fn pictures(&self, sight: &Sight) -> Vec<Cascade> {
        let spheres = sight.lens.spheres(self.distance, self.count);
        let picture = |sphere: Sphere| {
            let middle = sight.place.as_dvec3() + (sight.ahead * sphere.ahead).as_dvec3();
            self.picture(middle, sphere.radius)
        };
        spheres.into_iter().map(picture).collect()
    }

    fn picture(&self, middle: DVec3, radius: f32) -> Cascade {
        let size = self.size as f64;
        let margin = if self.count > 1 { MARGIN } else { 0.0 };
        let radius = f64::from(radius);
        let side = 2.0 * radius * (1.0 + f64::from(margin) / size);
        let texel = side / size;
        let DMat3 {
            x_axis: right,
            y_axis: up,
            z_axis: to_sun,
        } = DMat3::from_quat(self.turn.as_dquat().normalize());
        // It moves by whole texels. Otherwise the edges of shadows would flicker while the
        // camera walks.
        let rest = |axis: DVec3| axis * (axis.dot(middle) % texel);
        let camera = middle - rest(right) - rest(up) + to_sun * f64::from(CAMERA) * radius;
        let near = f64::from(NEAREST) * radius - f64::from(IN_FRONT);
        let far = f64::from(FARTHEST) * radius;
        let zoom = 2.0 / side;
        let depth = 1.0 / (far - near);
        // Bevy's depth is 1 at the near end and 0 at the far one.
        let rows = [
            (right * zoom).extend(-right.dot(camera) * zoom),
            (up * zoom).extend(-up.dot(camera) * zoom),
            (to_sun * depth).extend((far - to_sun.dot(camera)) * depth),
            DVec4::W,
        ];
        let [x, y, z, w] = rows.map(|row| row.as_vec4());
        let inset = f64::from(self.inset) * texel;
        Cascade {
            // Nobody asks for the length of these axes, so the first one tells `caster.wesl` how
            // many metres to make things smaller.
            world_from_cascade: Mat4::from_cols(
                (right * inset).as_vec3().extend(0.0),
                up.as_vec3().extend(0.0),
                to_sun.as_vec3().extend(0.0),
                camera.as_vec3().extend(1.0),
            ),
            clip_from_cascade: Mat4::from_cols(
                Vec4::X * zoom as f32,
                Vec4::Y * zoom as f32,
                Vec4::Z * depth as f32,
                Vec4::new(0.0, 0.0, (far * depth) as f32, 1.0),
            ),
            clip_from_world: Mat4::from_cols(x, y, z, w).transpose(),
            texel_size: texel as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The player's camera with the settings of a new game.
    const LENS: Lens = Lens {
        fov: 85.0 * PI / 180.0,
        aspect: 16.0 / 9.0,
        near: 0.18,
    };
    const DISTANCE: f32 = 80.0;

    fn sun(count: usize) -> Sun {
        Sun {
            turn: Transform::default()
                .looking_to(Vec3::new(0.3, -0.8, 0.5), Vec3::Y)
                .rotation,
            distance: DISTANCE,
            count,
            size: 2048,
            inset: 1.46,
        }
    }

    fn sight() -> Sight {
        Sight {
            place: Vec3::new(12.0, 3.0, -40.0),
            ahead: Vec3::new(0.6, 0.0, 0.8),
            lens: LENS,
        }
    }

    #[track_caller]
    fn assert_near(value: f32, wanted: f32, error: f32) {
        assert!((value - wanted).abs() < error, "{value} is not {wanted}");
    }

    #[test]
    fn slices_end_where_the_corners_leave_the_shadows() {
        assert_near(LENS.middle(), 0.21111, 1e-5);
        let covered = LENS.covered();
        assert_near(covered, 0.40864, 1e-4);
        let corner = Vec2::new(1.0, LENS.slope()) * covered;
        let radius = 1.0 - LENS.middle();
        assert_near(corner.distance(Vec2::X * LENS.middle()), radius, 1e-5);

        let [first, last] = LENS.ends(DISTANCE, 2)[..] else {
            panic!("two slices");
        };
        assert_near(first, 11.053, 2e-3);
        assert_near(last, 32.798, 2e-3);
        assert_eq!(LENS.ends(DISTANCE, 1), [last]);
        let four = LENS.ends(DISTANCE, 4);
        assert_eq!(four.len(), 4);
        assert!(four.is_sorted());
        assert_eq!(four[3], last);
        // Nothing is left to be seen from the middle of a view of 180 degrees.
        let wide = Lens { fov: PI, ..LENS };
        assert_eq!(wide.middle(), 0.0);
    }

    #[test]
    fn spheres_hold_all_corners_of_their_slices() {
        let narrow = Lens { fov: 0.35, ..LENS };
        for lens in [LENS, narrow] {
            let slope = lens.slope();
            let mut start = lens.near;
            for (end, sphere) in lens
                .ends(DISTANCE, 4)
                .into_iter()
                .zip(lens.spheres(DISTANCE, 4))
            {
                let away = |depth: f32| (depth - sphere.ahead).hypot(slope * depth);
                assert_near(away(end), sphere.radius, 1e-3);
                assert!(away(start) < sphere.radius + 1e-3);
                start = end;
            }
        }
        // The nearest corners of a narrow view touch the sphere, too.
        let first = narrow.around(narrow.near, 5.0);
        let away = (narrow.near - first.ahead).hypot(narrow.slope() * narrow.near);
        assert_near(away, first.radius, 1e-3);
        assert!(first.ahead < 5.0);
        // 85 degrees are so wide that the spheres stand around the far ends.
        let [near, far] = LENS.spheres(DISTANCE, 2)[..] else {
            panic!("two spheres");
        };
        assert_near(near.radius, 20.66, 0.01);
        assert_near(far.radius, 61.3, 0.01);
        assert_eq!(far.ahead, LENS.ends(DISTANCE, 2)[1]);
    }

    #[test]
    fn a_picture_shows_its_sphere() {
        let sight = sight();
        for count in [1, 2, 4] {
            let sun = sun(count);
            let size = sun.size as f32;
            let spheres = LENS.spheres(DISTANCE, count);
            let pictures = sun.pictures(&sight);
            assert_eq!(pictures.len(), count);
            for (sphere, picture) in spheres.iter().zip(&pictures) {
                let middle = sight.place + sight.ahead * sphere.ahead;
                let [right, up, to_sun] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| sun.turn * axis);
                let look = |place| picture.clip_from_world.project_point3(place);
                let texel = picture.texel_size;

                // The middle is off by less than a texel, and depth 1 is on the side of the sun.
                let seen = look(middle);
                let off = seen.truncate() * size / 2.0;
                assert!(off.abs().max_element() < 1.001, "{off}");
                let depth = 2.2 * sphere.radius + IN_FRONT;
                assert_near(seen.z * depth, 1.1 * sphere.radius, 0.01);
                let nearest = middle + to_sun * (1.1 * sphere.radius + IN_FRONT);
                assert_near(look(nearest).z, 1.0, 1e-4);
                assert_near(look(middle - to_sun * 1.1 * sphere.radius).z, 0.0, 1e-4);

                // Its edge lies the margin away from the sphere.
                let margin = if count > 1 { MARGIN / 2.0 } else { 0.0 };
                for axis in [right, up] {
                    let edge = look(middle + axis * sphere.radius) - seen;
                    let texels = (1.0 - edge.truncate().length()) * size / 2.0;
                    assert_near(texels, margin, 0.05);
                }
                let side = 2.0 * sphere.radius * (1.0 + 2.0 * margin / size);
                assert_near(size * texel, side, 1e-3);
            }
        }
    }

    #[test]
    fn pictures_move_by_whole_texels() {
        let sun = sun(2);
        let look = |place: Vec3| {
            let sight = Sight { place, ..sight() };
            let picture = &sun.pictures(&sight)[0];
            // Where the zero of the world lies between the texels.
            let zero = picture
                .clip_from_world
                .project_point3(Vec3::ZERO)
                .truncate();
            zero * sun.size as f32 / 2.0
        };
        let start = look(Vec3::ZERO);
        for step in 1..20 {
            let place = Vec3::new(0.0137, 0.004, -0.0091) * step as f32;
            let moved = look(place) - start;
            assert!(moved.distance(moved.round()) < 2e-3, "{moved}");
        }
    }

    #[test]
    fn a_picture_says_how_much_smaller_things_get() {
        let picture = &sun(2).pictures(&sight())[1];
        let axes = Mat3::from_mat4(picture.world_from_cascade);
        assert_near(axes.x_axis.length(), 1.46 * picture.texel_size, 1e-5);
        assert_near(axes.y_axis.length(), 1.0, 1e-5);
        let to_sun = sun(2).turn * Vec3::Z;
        assert!(axes.z_axis.distance(to_sun) < 1e-5);
        let camera = picture.world_from_cascade.w_axis.truncate();
        let view = Mat4::from_rotation_translation(sun(2).turn, camera).inverse();
        let both = picture.clip_from_cascade * view;
        let place = Vec3::new(3.0, 2.0, 1.0);
        let seen = picture.clip_from_world.project_point3(place);
        assert!(both.project_point3(place).distance(seen) < 1e-4);
    }
}
