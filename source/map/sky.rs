//! The sky of a map: a picture all around, which turns slowly, and a fog that stands on the
//! horizon (the shader "Skybox/Cubemap Extended", `sky.wesl`).

use super::{import::maps_dir, scene::MapAssets};
use bevy::{
    asset::{RenderAssetUsages, embedded_asset},
    camera::visibility::NoFrustumCulling,
    ecs::system::SystemParam,
    image::{CompressedImageFormatSupport, CompressedImageFormats, ImageSampler},
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::{MeshVertexBufferLayoutRef, PrimitiveTopology},
    pbr::{MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    render::render_resource::{
        AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
        TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    },
    shader::ShaderRef,
};
use fps_controller::online::level::OfMap;
use serde::Deserialize;
use std::fs;

/// `unity_ColorSpaceDouble` in the colour space of the original: grey leaves a picture as it is.
const DOUBLE: f32 = 2.0;
/// The mean colour of the game's picture around the horizon.
const WITHOUT_CLOUDS: Vec3 = Vec3::new(0.306, 0.644, 0.992);
const FACES: u32 = 6;

/// A material of the original as `importers/map_sky.py` writes it.
#[derive(Deserialize)]
pub struct SkyData {
    exposure: f32,
    tint: Vec3,
    /// Degrees per second.
    speed: f32,
    fog: FogData,
    /// The name and the size of a face, where one can see it.
    picture: Option<(String, u32)>,
}

#[derive(Deserialize)]
struct FogData {
    color: Vec3,
    height: f32,
    smoothness: f32,
    fill: f32,
    intensity: f32,
}

/// The numbers of `sky.wesl`.
#[derive(ShaderType, Debug, Clone, Copy, PartialEq)]
struct Look {
    tint: Vec3,
    speed: f32,
    fog_color: Vec3,
    fog_height: f32,
    fog_power: f32,
    fog_fill: f32,
    fog_intensity: f32,
    start: f32,
}

impl From<&SkyData> for Look {
    fn from(data: &SkyData) -> Self {
        Self {
            tint: data.tint * DOUBLE * data.exposure,
            speed: data.speed.to_radians(),
            fog_color: data.fog.color,
            fog_height: data.fog.height,
            fog_power: 1.0 - data.fog.smoothness,
            fog_fill: data.fog.fill,
            fog_intensity: data.fog.intensity,
            start: 0.0,
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct SkyMaterial {
    #[uniform(0)]
    look: Look,
    #[texture(1, dimension = "cube")]
    #[sampler(2)]
    picture: Option<Handle<Image>>,
}

impl SkyMaterial {
    /// For how many seconds the picture has been turning.
    pub fn age(&self, time: &Time) -> f32 {
        time.elapsed_secs_wrapped() - self.look.start
    }
}

impl Material for SkyMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://CBRW/map/sky.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/map/sky.wesl".into()
    }

    /// Where nothing has a depth, Bevy lets the picture follow the turning of the camera by
    /// itself, which is what the blur of motion needs.
    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(depth) = &mut descriptor.depth_stencil {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// A sky that only has to be put into the world.
pub struct Sky {
    look: Look,
    needs_picture: bool,
    picture: Option<Image>,
}

impl From<SkyData> for Sky {
    fn from(data: SkyData) -> Self {
        let look = Look::from(&data);
        let needs_picture = data.picture.is_some();
        let picture = data.picture.and_then(|(name, size)| {
            let file = maps_dir().join("textures").join(format!("{name}.bc7"));
            cube(fs::read(file).ok()?, size)
        });
        Self {
            look,
            needs_picture,
            picture,
        }
    }
}

/// A picture of six faces, compressed to one byte for each pixel. Nothing turns its numbers into
/// light on the way, because the original mixes neighbours as they are written.
fn cube(faces: Vec<u8>, size: u32) -> Option<Image> {
    if faces.len() != (FACES * size * size) as usize {
        return None;
    }
    let extent = Extent3d {
        width: size,
        height: size,
        depth_or_array_layers: FACES,
    };
    let mut image = Image::new(
        extent,
        TextureDimension::D2,
        faces,
        TextureFormat::Bc7RgbaUnorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    Some(image)
}

/// What only a sky needs of the world.
#[derive(SystemParam)]
pub struct Skies<'w> {
    materials: ResMut<'w, Assets<SkyMaterial>>,
    formats: Option<Res<'w, CompressedImageFormatSupport>>,
    time: Res<'w, Time>,
}

impl Skies<'_> {
    /// All graphics cards for desktop computers can.
    fn can_read_pictures(&self) -> bool {
        let formats = self.formats.as_ref();
        formats.is_some_and(|formats| formats.0.contains(CompressedImageFormats::BC))
    }
}

impl Sky {
    /// Every camera of the map has it behind everything else.
    pub fn spawn(self, commands: &mut Commands, assets: &mut MapAssets) {
        let mut look = self.look;
        // `_Time` of Unity's shaders begins with every scene.
        look.start = assets.skies.time.elapsed_secs_wrapped();
        let picture = self.picture.filter(|_| assets.skies.can_read_pictures());
        if self.needs_picture && picture.is_none() {
            warn!("The picture of the sky cannot be shown");
            look.tint *= WITHOUT_CLOUDS;
        }
        let picture = picture.map(|picture| assets.images.add(picture));
        let material = SkyMaterial { look, picture };
        commands.spawn((
            OfMap,
            Mesh3d(assets.meshes.add(whole_screen())),
            MeshMaterial3d(assets.skies.materials.add(material)),
            NoFrustumCulling,
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
}

/// One triangle whose corners are places on the screen, which reaches from -1 to 1.
fn whole_screen() -> Mesh {
    let corners = vec![[-1.0, -1.0, 0.0], [3.0, -1.0, 0.0], [-1.0, 3.0, 0.0]];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners)
}

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "sky.wesl");
    app.add_plugins(MaterialPlugin::<SkyMaterial>::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        light::LitMaterial,
        map::{
            grass::GrassMaterial,
            import::{ensure_catalog, is_map_imported, map_folder},
            shield::ShieldMaterial,
            water::WaterMaterial,
        },
    };
    use bevy::{ecs::system::RunSystemOnce, time::TimeUpdateStrategy};
    use std::time::Duration;

    /// "Skybox Cubemap Extended Day" with a smaller picture.
    const DAY: &str = r#"{"exposure": 1.0, "tint": [0.375, 0.5, 0.625], "speed": 0.2,
        "fog": {"height": 0.7, "smoothness": 0.25, "fill": 0.0, "intensity": 0.0,
        "color": [0.5, 0.5, 0.5]}, "picture": ["none", 4]}"#;

    fn day() -> SkyData {
        serde_json::from_str(DAY).unwrap()
    }

    /// Puts a sky into a world that is some seconds old.
    fn shown(sky: Sky, formats: CompressedImageFormats) -> (App, SkyMaterial) {
        let step = TimeUpdateStrategy::ManualDuration(Duration::from_millis(200));
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<LitMaterial>()
            .init_asset::<GrassMaterial>()
            .init_asset::<ShieldMaterial>()
            .init_asset::<SkyMaterial>()
            .init_asset::<WaterMaterial>()
            .insert_resource(CompressedImageFormatSupport(formats))
            .insert_resource(step);
        for _ in 0..4 {
            app.update();
        }
        let mut sky = Some(sky);
        let spawn = move |mut commands: Commands, mut assets: MapAssets| {
            sky.take().unwrap().spawn(&mut commands, &mut assets);
        };
        app.world_mut().run_system_once(spawn).unwrap();
        let mut skies = app
            .world_mut()
            .query_filtered::<&MeshMaterial3d<SkyMaterial>, With<OfMap>>();
        let handle = skies.single(app.world()).unwrap().0.clone();
        let materials = app.world().resource::<Assets<SkyMaterial>>();
        let material = materials.get(&handle).unwrap().clone();
        (app, material)
    }

    #[test]
    fn a_material_of_unity_becomes_numbers_for_the_shader() {
        let look = Look::from(&day());
        assert_eq!(look.tint, Vec3::new(0.75, 1.0, 1.25));
        assert_eq!(look.fog_color, Vec3::splat(0.5));
        assert_eq!(look.fog_power, 0.75);
        assert_eq!((look.fog_height, look.fog_intensity), (0.7, 0.0));
        // The clock of the shaders starts anew after an hour. The picture must not jump then.
        let turns = look.speed * 3600.0 / std::f32::consts::TAU;
        assert!((turns - 2.0).abs() < 1e-5, "{turns}");
    }

    #[test]
    fn a_picture_has_six_faces() {
        assert!(cube(vec![0; 95], 4).is_none());
        let picture = cube(vec![0; 96], 4).unwrap();
        assert_eq!(picture.texture_descriptor.size.depth_or_array_layers, 6);
        let view = picture.texture_view_descriptor.unwrap();
        assert_eq!(view.dimension, Some(TextureViewDimension::Cube));
    }

    #[test]
    fn it_turns_from_the_start_of_the_map_on() {
        let sky = Sky {
            picture: cube(vec![0; 96], 4),
            ..Sky::from(day())
        };
        let (mut app, material) = shown(sky, CompressedImageFormats::BC);
        assert!(material.picture.is_some());
        assert_eq!(material.look.tint, Vec3::new(0.75, 1.0, 1.25));
        assert_eq!(material.age(app.world().resource::<Time>()), 0.0);
        app.update();
        let age = material.age(app.world().resource::<Time>());
        assert!((age - 0.2).abs() < 1e-4, "{age}");
    }

    #[test]
    fn without_its_picture_it_is_plain_blue() {
        let sky = Sky {
            picture: cube(vec![0; 96], 4),
            ..Sky::from(day())
        };
        let (_, material) = shown(sky, CompressedImageFormats::NONE);
        assert!(material.picture.is_none());
        let [red, green, blue] = material.look.tint.to_array();
        assert!(red < green && green < blue, "{material:?}");

        // The fog of the lava maps hides everything, so they come without a picture.
        let lava = SkyData {
            picture: None,
            ..day()
        };
        let (_, material) = shown(Sky::from(lava), CompressedImageFormats::BC);
        assert_eq!(material.look.tint, Vec3::new(0.75, 1.0, 1.25));
    }

    #[test]
    #[ignore = "reads the original's files"]
    fn all_maps_but_the_win_screen_have_one() {
        #[derive(Deserialize)]
        struct Scene {
            sky: Option<SkyData>,
        }
        let maps = ensure_catalog().unwrap();
        for map in maps.iter().filter(|map| is_map_imported(map.id)) {
            let text = fs::read_to_string(map_folder(map.id).join("scene.json")).unwrap();
            let Scene { sky } = serde_json::from_str(&text).unwrap();
            let sky = Sky::from(sky.expect(&map.name));
            let is_hidden = sky.look.fog_intensity * sky.look.fog_fill == 1.0;
            assert_eq!(sky.picture.is_none(), is_hidden, "{}", map.name);
        }
    }
}
