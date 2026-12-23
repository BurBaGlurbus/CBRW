//! Light as the original computes it: Unity's shader "Standard", for colours as they are written.
//!
//! The game's colour space is "gamma" (`m_ActiveColorSpace`): colours, textures and lights are
//! multiplied, added and mixed as they are written, not as the light that they stand for. That is
//! why its shade is only a little darker than its sun, and why no lamp makes Bevy's own materials
//! look like it. [`LitMaterial`] is a surface of the original, [`sun`] and [`ambient`] are its
//! light, and a [`Lamp`] is one that is not important enough to be computed at every pixel.

mod formula;
pub mod preview;

pub use formula::finish;

use crate::shadow::move_casters;
use bevy::{
    asset::{AssetEventSystems, RenderAssetUsages, embedded_asset, uuid_handle},
    camera::visibility::VisibilitySystems,
    mesh::MeshVertexBufferLayoutRef,
    pbr::{
        ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline,
        MeshPipelineKey,
    },
    prelude::*,
    render::{
        render_resource::{
            AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
        },
        storage::ShaderBuffer,
    },
    shader::ShaderRef,
};

/// The sun (in lux) and the ambient light (in nits) that make a white surface as white as the
/// picture can be, with Bevy's usual exposure. `standard.wesl` divides by them again, so they only
/// matter for Bevy's own materials.
const SUN: f32 = 3135.6;
const AMBIENT: f32 = 998.0;

/// The original draws up to four lamps for each thing, here so many shine on everything.
const MOST_LAMPS: usize = 32;
const ROWS: usize = 2;
/// Unity's vertex lights fall to 1 / 26 at the end of their range.
const FADING: f32 = 25.0;
/// What a shader has to know at the corners of a mesh, where it cannot ask Bevy: [`table`].
pub const LAMPS: Handle<ShaderBuffer> = uuid_handle!("0b6f6a5e-52c1-4a0f-8d1b-5f1c3f1f7a40");
/// The table of whatever no lamp touches. It has none.
const NO_LAMPS: Handle<ShaderBuffer> = uuid_handle!("e921c939-821f-4eea-96b5-df723c2e6021");
const THIN: Handle<Shader> = uuid_handle!("7a1c55c2-3f0e-4d3b-9b39-64f1a0c8d2e7");

/// A surface of the original. What Bevy's material has no name for is in [`Shine`]; of the other
/// one the shader reads
///
/// - `base_color` and its texture, which holds colours as they are written and must not turn them
///   into light (`Rgba8Unorm`),
/// - `emissive`, whose numbers are a colour as it is written,
/// - `perceptual_roughness`, which is what the smoothness leaves of one, and `metallic`. A texture
///   for both has the metal in its red and the smoothness in its alpha, as in Unity,
/// - `normal_map_texture`, `occlusion_texture` and `depth_map`, where high places are bright,
/// - `uv_transform`, `unlit` and `alpha_mode`, which is [`AlphaMode::Premultiplied`] for
///   everything that lets light through.
pub type LitMaterial = ExtendedMaterial<StandardMaterial, Shine>;

/// The same for the item in this player's hand, which has a camera of its own in the original.
pub type HandMaterial = ExtendedMaterial<StandardMaterial, Shine<true>>;

/// How a surface mixes with what is behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mix {
    #[default]
    Solid,
    /// Keeps its reflections where it lets everything else through (`_ALPHAPREMULTIPLY_ON`).
    Glass,
    Blend,
    /// Lets through what the square of its opacity leaves.
    Veil,
    Add,
}

/// What Unity's "Standard" knows of a surface beyond Bevy's [`StandardMaterial`]. Like that one it
/// goes into one table with all the others, so that things with the same mesh are drawn at once.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[data(50, Numbers, binding_array(101))]
#[bindless(index_table(range(50..52), binding(100)))]
pub struct Shine<const IN_HAND: bool = false> {
    /// `_SpecColor` of the shader's "Specular setup", which has no metal.
    pub specular: Option<Vec3>,
    /// Suns leave no bright spot on it (`_SPECULARHIGHLIGHTS_OFF`).
    pub is_dull: bool,
    pub mix: Mix,
    /// `_BumpScale`
    pub relief: f32,
    /// `_OcclusionStrength`
    pub occlusion: f32,
    /// `_Parallax`: how far the texture seems to go into the surface, in widths of itself.
    pub height: f32,
    #[storage(51, read_only, visibility(vertex), binding_array(102))]
    pub lamps: Handle<ShaderBuffer>,
}

impl<const IN_HAND: bool> Default for Shine<IN_HAND> {
    fn default() -> Self {
        Self {
            specular: None,
            is_dull: false,
            mix: Mix::Solid,
            relief: 1.0,
            occlusion: 1.0,
            height: 0.0,
            lamps: LAMPS,
        }
    }
}

impl<const IN_HAND: bool> Shine<IN_HAND> {
    pub fn hide_from_lamps(&mut self) {
        self.lamps = NO_LAMPS;
    }
}

/// `Shine` of `shine.wesl`.
#[derive(ShaderType, Clone)]
struct Numbers {
    specular: Vec4,
    has_specular: u32,
    is_dull: u32,
    mix: u32,
    relief: f32,
    occlusion: f32,
    height: f32,
}

impl<const IN_HAND: bool> From<&Shine<IN_HAND>> for Numbers {
    fn from(shine: &Shine<IN_HAND>) -> Self {
        Self {
            specular: shine.specular.unwrap_or_default().extend(1.0),
            has_specular: shine.specular.is_some().into(),
            is_dull: shine.is_dull.into(),
            mix: shine.mix as u32,
            relief: shine.relief,
            occlusion: shine.occlusion,
            height: shine.height,
        }
    }
}

impl<const IN_HAND: bool> MaterialExtension for Shine<IN_HAND> {
    fn vertex_shader() -> ShaderRef {
        "embedded://CBRW/light/standard.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/light/standard.wesl".into()
    }

    /// The hand would leave a hole where Bevy believes it to be.
    fn enable_prepass() -> bool {
        !IN_HAND
    }

    fn enable_shadows() -> bool {
        !IN_HAND
    }

    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if IN_HAND {
            descriptor.vertex.shader_defs.push("IN_HAND".into());
        }
        move_casters(descriptor, layout, key.mesh_key)?;
        make_holes(descriptor, key.mesh_key);
        Ok(())
    }
}

/// The shadow of a sun has holes behind whatever lets light through.
fn make_holes(descriptor: &mut RenderPipelineDescriptor, key: MeshPipelineKey) {
    let thin = MeshPipelineKey::UNCLIPPED_DEPTH_ORTHO | MeshPipelineKey::MAY_DISCARD;
    if let Some(fragment) = &mut descriptor.fragment
        && key.contains(thin)
        // Some cards need Bevy's own shader for the depth. Glass is as good as solid there.
        && !fragment
            .shader_defs
            .contains(&"UNCLIPPED_DEPTH_ORTHO_EMULATION".into())
    {
        fragment.shader = THIN;
    }
}

/// A surface with nothing that Bevy's material has no name for.
pub fn lit(base: StandardMaterial) -> LitMaterial {
    LitMaterial {
        base,
        extension: Shine::default(),
    }
}

/// The same surface for the item in the hand.
pub fn in_hand(material: &LitMaterial) -> HandMaterial {
    let shine = material.extension.clone();
    HandMaterial {
        base: material.base.clone(),
        extension: Shine {
            specular: shine.specular,
            is_dull: shine.is_dull,
            mix: shine.mix,
            relief: shine.relief,
            occlusion: shine.occlusion,
            height: shine.height,
            lamps: shine.lamps,
        },
    }
}

/// The brightest directional light of a scene: its colour, its intensity and how much of it its
/// shadows take away (`m_Shadows.m_Strength`).
pub fn sun(color: Vec3, intensity: f32, shadow: f32) -> DirectionalLight {
    let [red, green, blue] = (color * intensity).to_array();
    DirectionalLight {
        // Nobody else asks for the opacity of a light.
        color: Color::srgba(red, green, blue, shadow),
        illuminance: SUN,
        // `shadow` switches them on, if the player wants them.
        shadow_maps_enabled: false,
        ..default()
    }
}

/// `RenderSettings.ambientLight`. Its intensity does not count for a flat colour.
pub fn ambient(color: Vec3) -> GlobalAmbientLight {
    let [red, green, blue] = color.to_array();
    GlobalAmbientLight {
        // Its opacity says whether there is something to reflect, see `ambient_in_haze`.
        color: Color::srgba(red, green, blue, 0.0),
        brightness: AMBIENT,
        ..default()
    }
}

/// The same for the scene of the main menu. It is the only one with a picture of its surroundings
/// (`m_GeneratedSkyboxReflection`), a white haze, and all surfaces reflect that.
pub fn ambient_in_haze(color: Vec3) -> GlobalAmbientLight {
    let mut light = ambient(color);
    light.color.set_alpha(1.0);
    light
}

/// The fog of a scene (`RenderSettings`), which all cameras see and which goes with its entity.
/// It gets thicker with the square of the distance.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Fog {
    /// As it is written.
    pub color: Vec3,
    pub density: f32,
}

/// Cameras have a fog without colour where there is none, so that nothing needs another shader
/// when one comes up.
fn show_fog(fogs: Query<&Fog>, mut cameras: Query<&mut DistanceFog>) {
    let fog = fogs.iter().next();
    let color = fog.map_or(Color::NONE, |fog| {
        Color::srgb_from_array(fog.color.to_array())
    });
    let density = fog.map_or(0.0, |fog| fog.density);
    for mut shown in &mut cameras {
        shown.color = color;
        shown.falloff = FogFalloff::ExponentialSquared { density };
    }
}

/// A light that the original does not find important enough to compute it at every pixel: all but
/// the sun (`pixelLightCount` is 0). It shines on the corners of meshes and has no shadows. Unity
/// tells the shader its place, its colour and its range (`UnityPlayer.dll` `0x609DB0`), so a spot
/// light shines to all sides like any other. Its cone only decides which things it shines on at all
/// (`0x60FFF0`), see [`Shine::hide_from_lamps`].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[require(Transform, Visibility)]
pub struct Lamp {
    /// As it is written, times the intensity.
    pub color: Vec3,
    pub range: f32,
}

impl Lamp {
    /// Its rows for the shader: where it is and how fast it fades, and its colour.
    fn rows(&self, place: &GlobalTransform) -> [Vec4; ROWS] {
        let fading = FADING / (self.range * self.range).max(1e-6);
        [place.translation().extend(fading), self.color.extend(0.0)]
    }
}

/// The table of lamps as `standard.wesl` reads it: their number and the density of the fog, and
/// the rows of each.
fn table(lamps: impl Iterator<Item = [Vec4; ROWS]>, density: f32) -> Vec<[f32; 4]> {
    let mut table = vec![[0.0; 4]; 1 + ROWS * MOST_LAMPS];
    let mut count = 0;
    for (rows, lamp) in table[1..].as_chunks_mut::<ROWS>().0.iter_mut().zip(lamps) {
        *rows = lamp.map(|row| row.to_array());
        count += 1;
    }
    table[0] = [count as f32, density, 0.0, 0.0];
    table
}

/// Tells the shaders where the lamps are and how dense the fog is.
fn gather_lamps(
    lamps: Query<(&Lamp, &GlobalTransform, &InheritedVisibility)>,
    fogs: Query<&Fog>,
    buffers: Option<ResMut<Assets<ShaderBuffer>>>,
    mut last: Local<Vec<[f32; 4]>>,
) {
    let shining = lamps.iter().filter(|(.., is_seen)| is_seen.get());
    let density = fogs.iter().next().map_or(0.0, |fog| fog.density);
    let table = table(shining.map(|(lamp, place, _)| lamp.rows(place)), density);
    if *last == table {
        return;
    }
    if let Some(mut buffers) = buffers {
        lay(&mut buffers, &LAMPS, &table);
        *last = table;
    }
}

fn lay_empty_table(buffers: Option<ResMut<Assets<ShaderBuffer>>>) {
    if let Some(mut buffers) = buffers {
        lay(&mut buffers, &NO_LAMPS, &table(std::iter::empty(), 0.0));
    }
}

fn lay(buffers: &mut Assets<ShaderBuffer>, place: &Handle<ShaderBuffer>, table: &[[f32; 4]]) {
    let table = ShaderBuffer::new(table.to_vec(), RenderAssetUsages::default());
    // It can only fail for a handle whose asset is gone.
    let _ = buffers.insert(place, table);
}

/// Modules that other shaders import have to be there before them, and to stay.
#[derive(Resource)]
struct Library(#[expect(dead_code, reason = "keeps them loaded")] [Handle<Shader>; 4]);

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "finish.wesl");
    embedded_asset!(app, "source", "fog.wesl");
    embedded_asset!(app, "source", "holes.wesl");
    embedded_asset!(app, "source", "shine.wesl");
    embedded_asset!(app, "source", "standard.wesl");
    let server = app.world().resource::<AssetServer>();
    let library = [
        server.load("embedded://CBRW/light/finish.wesl"),
        server.load("embedded://CBRW/light/fog.wesl"),
        server.load("embedded://CBRW/light/holes.wesl"),
        server.load("embedded://CBRW/light/shine.wesl"),
    ];
    let thin = Shader::from_wesl(include_str!("thin.wesl"), "embedded://CBRW/light/thin.wesl");
    // It can only fail for a handle whose asset is gone.
    let _ = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .insert(&THIN, thin);
    app.insert_resource(Library(library))
        .add_plugins((
            MaterialPlugin::<LitMaterial>::default(),
            MaterialPlugin::<HandMaterial>::default(),
        ))
        .add_systems(Startup, (gather_lamps, lay_empty_table))
        .add_systems(
            PostUpdate,
            (
                show_fog,
                gather_lamps
                    .after(TransformSystems::Propagate)
                    .after(VisibilitySystems::VisibilityPropagate)
                    .before(AssetEventSystems),
            ),
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_knows_the_units() {
        let shader = include_str!("standard.wesl");
        for (name, value) in [("SUN", SUN), ("AMBIENT", AMBIENT)] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(shader.contains(&line), "{line}");
        }
        let shader = include_str!("shine.wesl");
        for (name, mix) in [
            ("GLASS", Mix::Glass),
            ("VEIL", Mix::Veil),
            ("ADDED", Mix::Add),
        ] {
            let line = format!("const {name}: u32 = {}u;", mix as u32);
            assert!(shader.contains(&line), "{line}");
        }
    }

    #[test]
    fn a_table_holds_as_many_lamps_as_fit() {
        let lamp = Lamp {
            color: Vec3::new(0.5, 0.25, 1.0),
            range: 5.0,
        };
        let place = GlobalTransform::from_translation(Vec3::X);
        let rows = lamp.rows(&place);
        let expected = [
            Vec4::new(1.0, 0.0, 0.0, 1.0),
            Vec4::new(0.5, 0.25, 1.0, 0.0),
        ];
        assert_eq!(rows, expected);
        for (given, kept) in [(0, 0), (3, 3), (MOST_LAMPS + 5, MOST_LAMPS)] {
            let table = table(std::iter::repeat_n(rows, given), 0.5);
            assert_eq!(table.len(), 1 + ROWS * MOST_LAMPS);
            assert_eq!(table[0][..2], [kept as f32, 0.5]);
            assert_eq!(
                table[ROWS * MOST_LAMPS][2],
                if kept == MOST_LAMPS { 1.0 } else { 0.0 }
            );
        }
    }
}
