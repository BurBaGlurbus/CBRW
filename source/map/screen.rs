//! Films on screens that stand in a map, like the dancers in "Blueline" (level7). In the
//! original a `VideoPlayer` writes one picture after the other into a texture, and a `RawImage`
//! shows it without light, fog and smaller copies for the distance.
//!
//! `importers/map_screens.py` decodes the film and lays all its pictures on one sheet, which is
//! compressed for the graphics card. Another picture is only another corner of it.

use crate::light::{LitMaterial, lit};
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    light::{NotShadowCaster, NotShadowReceiver},
    math::Affine2,
    prelude::*,
    render::{
        render_resource::{Extent3d, TextureDimension, TextureFormat, WgpuFeatures},
        renderer::RenderDevice,
    },
};
use fps_controller::online::level::OfMap;
use serde::Deserialize;
use std::{fs, path::Path};

/// How the pictures of a film lie on their sheet: from the left to the right, then down.
#[derive(Component, Deserialize, Debug, Clone, Copy)]
struct Film {
    count: u32,
    columns: u32,
    rows: u32,
    /// The width and height of a picture in pixels.
    picture: UVec2,
    /// Pictures per second.
    rate: f32,
}

/// One entry of the section `screens` of a map.
#[derive(Deserialize)]
pub struct ScreenData {
    /// The file of the sheet, beside the map.
    file: String,
    film: Film,
    center: Vec3,
    rotation: Quat,
    /// In metres.
    size: Vec2,
}

/// A screen that is not switched on yet.
#[derive(Component)]
pub struct Screen {
    film: Film,
    size: Vec2,
    sheet: Option<Image>,
}

/// The seconds since a film has begun.
#[derive(Component, Default)]
struct Seconds(f32);

impl Film {
    fn sheet(&self) -> UVec2 {
        self.picture * UVec2::new(self.columns, self.rows)
    }

    /// Whether the sheet has room for all pictures, and its file has this many bytes.
    fn fits(&self, bytes: usize) -> bool {
        let pixels = self.sheet().as_u64vec2().element_product();
        self.count > 0 && self.count <= self.columns * self.rows && bytes as u64 == pixels
    }

    /// What shows after so many seconds. After its end a film begins again.
    fn number(&self, seconds: f32) -> u32 {
        (seconds * self.rate) as u32 % self.count
    }

    /// Where a picture is on the sheet. The outermost half pixel stays away, because a graphics
    /// card would mix it with the picture beside it.
    fn part(&self, number: u32) -> Affine2 {
        let place = UVec2::new(number % self.columns, number / self.columns) * self.picture;
        let sheet = self.sheet().as_vec2();
        let size = (self.picture.as_vec2() - 1.0) / sheet;
        let corner = (place.as_vec2() + 0.5) / sheet;
        Affine2::from_scale_angle_translation(size, 0.0, corner)
    }
}

impl ScreenData {
    /// Reads the film. Without it the wall behind the screen stays as it is.
    pub fn read(self, folder: &Path) -> Option<(Screen, Transform)> {
        let bytes = fs::read(folder.join(&self.file)).ok()?;
        if !self.film.fits(bytes.len()) {
            return None;
        }
        let UVec2 { x, y } = self.film.sheet();
        let mut sheet = Image::new(
            Extent3d {
                width: x,
                height: y,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            bytes,
            // Colours stay as they are written.
            TextureFormat::Bc7RgbaUnorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        sheet.sampler = ImageSampler::linear();
        let screen = Screen {
            film: self.film,
            size: self.size,
            sheet: Some(sheet),
        };
        let place = Transform::from_translation(self.center).with_rotation(self.rotation);
        Some((screen, place))
    }
}

/// Switches on the screens of the map that has just come into the world.
fn switch_on(
    mut commands: Commands,
    device: Option<Res<RenderDevice>>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<LitMaterial>>,
    mut screens: Query<(Entity, &mut Screen), Added<Screen>>,
) {
    let knows_blocks = |device: Res<RenderDevice>| {
        let features = device.features();
        features.contains(WgpuFeatures::TEXTURE_COMPRESSION_BC)
    };
    let is_able = device.is_some_and(knows_blocks);
    for (entity, mut screen) in &mut screens {
        let Some(sheet) = screen.sheet.take().filter(|_| is_able) else {
            continue;
        };
        // Neither light nor fog reaches it.
        let material = lit(StandardMaterial {
            base_color_texture: Some(images.add(sheet)),
            uv_transform: screen.film.part(0),
            unlit: true,
            cull_mode: None,
            ..default()
        });
        commands.entity(entity).insert((
            screen.film,
            Seconds::default(),
            Mesh3d(meshes.add(Rectangle::from_size(screen.size))),
            MeshMaterial3d(materials.add(material)),
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
}

fn play(
    time: Res<Time>,
    mut films: Query<(&Film, &mut Seconds, &MeshMaterial3d<LitMaterial>)>,
    mut materials: ResMut<Assets<LitMaterial>>,
) {
    for (film, mut seconds, material) in &mut films {
        let before = film.number(seconds.0);
        seconds.0 = (seconds.0 + time.delta_secs()) % (film.count as f32 / film.rate);
        let now = film.number(seconds.0);
        if now == before {
            continue;
        }
        if let Some(mut material) = materials.get_mut(&material.0) {
            material.base.uv_transform = film.part(now);
        }
    }
}

/// Puts the screens of a map into the world.
pub fn spawn(commands: &mut Commands, screens: Vec<(Screen, Transform)>) {
    for screen in screens {
        commands.spawn((OfMap, screen, Visibility::default()));
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, (switch_on, play).chain());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::import::maps_dir;

    /// Five pictures of 8 x 4 pixels in two rows.
    const FILM: Film = Film {
        count: 5,
        columns: 3,
        rows: 2,
        picture: UVec2::new(8, 4),
        rate: 10.0,
    };

    #[test]
    fn a_film_begins_again_after_its_last_picture() {
        let numbers = [0.0, 0.05, 0.15, 0.45, 0.55, 1.05].map(|seconds| FILM.number(seconds));
        assert_eq!(numbers, [0, 0, 1, 4, 0, 0]);
    }

    #[test]
    fn every_picture_has_a_part_of_the_sheet_of_its_own() {
        // In pixels of the sheet, which is 24 x 8.
        let corners = |number| {
            let part = FILM.part(number);
            let pixel = |corner| part.transform_point2(corner) * Vec2::new(24.0, 8.0);
            [pixel(Vec2::ZERO), pixel(Vec2::ONE)]
        };
        let near = |[start, end]: [Vec2; 2], x: f32, y: f32| {
            start.abs_diff_eq(Vec2::new(x + 0.5, y + 0.5), 1e-4)
                && end.abs_diff_eq(Vec2::new(x + 7.5, y + 3.5), 1e-4)
        };
        assert!(near(corners(0), 0.0, 0.0));
        assert!(near(corners(2), 16.0, 0.0));
        assert!(near(corners(4), 8.0, 4.0));
    }

    #[test]
    fn a_sheet_that_is_too_small_is_not_used() {
        assert!(FILM.fits(24 * 8));
        assert!(!FILM.fits(24 * 8 - 16));
        assert!(!Film { count: 7, ..FILM }.fits(24 * 8));
        assert!(!Film { count: 0, ..FILM }.fits(24 * 8));
    }

    #[test]
    fn nothing_shows_without_a_graphics_card() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<LitMaterial>>();
        install(&mut app);
        let screen = Screen {
            film: FILM,
            size: Vec2::ONE,
            sheet: Some(Image::default()),
        };
        let screen = app.world_mut().spawn(screen).id();
        app.update();
        app.update();
        assert!(!app.world().entity(screen).contains::<Mesh3d>());
    }

    /// `KarlsonVibe`: 259 pictures, 60 of them in a second, on a screen of 117 x 68 units.
    #[test]
    #[ignore = "reads the original's files"]
    fn the_dancers_of_level7_are_there() {
        #[derive(Deserialize)]
        struct Scene {
            screens: Vec<ScreenData>,
        }
        let folder = maps_dir().join("level7");
        let scene = fs::read_to_string(folder.join("scene.json")).expect("the map");
        let mut scene: Scene = serde_json::from_str(&scene).expect("its screens");
        let screen = scene.screens.pop().expect("a screen");
        assert!(scene.screens.is_empty());
        assert_eq!((screen.film.count, screen.film.rate), (259, 60.0));
        assert_eq!(screen.film.picture, UVec2::new(640, 360));
        assert!(screen.size.abs_diff_eq(Vec2::new(4.294, 2.495), 1e-3));
        let (screen, place) = screen.read(&folder).expect("the film");
        assert!(screen.sheet.is_some());
        // Its front looks at the wall behind it, so everybody sees the dancers mirrored.
        let front = place.rotation * Vec3::Z;
        assert!(front.abs_diff_eq(Vec3::NEG_Z, 1e-2), "{place:?}");
    }
}
