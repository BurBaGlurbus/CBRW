//! 1:1 Unity Built-in `Standard` & `Standard (Specular setup)` Gamma-space material for Crab Game maps.
//!
//! Runs exact `BRDF1_Unity_PBS` lighting in Unity's Gamma Color Space (`m_ActiveColorSpace = 0`)
//! with per-map `m_Shadows.m_Strength`, `Polyverse Skies` cubemap reflections (`m_ReflectionIntensity`),
//! baked `_OcclusionMap`, and `GamePP` (`sa0#1089`) `ambientOnly` SSAO (`intensity = 0.37`).

use bevy::asset::RenderAssetUsages;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, Face, RenderPipelineDescriptor, ShaderType,
    SpecializedMeshPipelineError, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;

#[derive(Clone, Copy, ShaderType)]
pub struct CrabStandardUniform {
    pub base_color: Vec4,
    pub emissive_alpha_cut: Vec4,
    pub spec_workflow: Vec4,
    pub surface: Vec4,
    pub ambient_refl: Vec4,
    pub sun_dir_shadow: Vec4,
    pub sun_color_gamma: Vec4,
    pub sky_tint_exp: Vec4,
    pub sky_rot_ssao: Vec4,
    pub fog_color_mode: Vec4,
    pub fog_params: Vec4,
    pub local_pos_range: [Vec4; 4],
    pub local_col_type: [Vec4; 4],
    pub local_dir_cos: [Vec4; 4],
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CrabStandardKey {
    pub double_sided: bool,
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
#[bind_group_data(CrabStandardKey)]
pub struct CrabStandardMaterial {
    #[texture(0)]
    #[sampler(1)]
    pub base_tex: Handle<Image>,
    #[texture(2)]
    #[sampler(3)]
    pub norm_tex: Handle<Image>,
    #[texture(4)]
    #[sampler(5)]
    pub occ_tex: Handle<Image>,
    #[texture(6, dimension = "cube")]
    #[sampler(7)]
    pub sky_cube: Handle<Image>,
    #[uniform(8)]
    pub uniform: CrabStandardUniform,
    pub alpha_mode: AlphaMode,
    pub double_sided: bool,
}

impl From<&CrabStandardMaterial> for CrabStandardKey {
    fn from(mat: &CrabStandardMaterial) -> Self {
        Self {
            double_sided: mat.double_sided,
        }
    }
}

impl Material for CrabStandardMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/map/standard.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = if key.bind_group_data.double_sided {
            None
        } else {
            Some(Face::Back)
        };
        Ok(())
    }
}

/// Cached 1x1 fallback textures (white sRGB albedo, flat normal, white linear AO) + 1x1 black cube.
#[derive(Resource, Default)]
pub struct StandardFallbackTextures {
    pub white_srgb: Option<Handle<Image>>,
    pub flat_normal: Option<Handle<Image>>,
    pub white_linear: Option<Handle<Image>>,
    pub dummy_cube: Option<Handle<Image>>,
}

impl StandardFallbackTextures {
    pub fn get_or_init(
        &mut self,
        images: &mut Assets<Image>,
    ) -> (Handle<Image>, Handle<Image>, Handle<Image>, Handle<Image>) {
        let white_srgb = self
            .white_srgb
            .get_or_insert_with(|| {
                images.add(Image::new(
                    Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    vec![255, 255, 255, 255],
                    TextureFormat::Rgba8UnormSrgb,
                    RenderAssetUsages::RENDER_WORLD,
                ))
            })
            .clone();
        let flat_normal = self
            .flat_normal
            .get_or_insert_with(|| {
                images.add(Image::new(
                    Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    vec![128, 128, 255, 255],
                    TextureFormat::Rgba8Unorm,
                    RenderAssetUsages::RENDER_WORLD,
                ))
            })
            .clone();
        let white_linear = self
            .white_linear
            .get_or_insert_with(|| {
                images.add(Image::new(
                    Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    vec![255, 255, 255, 255],
                    TextureFormat::Rgba8Unorm,
                    RenderAssetUsages::RENDER_WORLD,
                ))
            })
            .clone();
        let dummy_cube = self
            .dummy_cube
            .get_or_insert_with(|| {
                let mut img = Image::new(
                    Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 6,
                    },
                    TextureDimension::D2,
                    vec![128u8; 6 * 4],
                    TextureFormat::Rgba8UnormSrgb,
                    RenderAssetUsages::RENDER_WORLD,
                );
                img.texture_view_descriptor =
                    Some(bevy::render::render_resource::TextureViewDescriptor {
                        dimension: Some(bevy::render::render_resource::TextureViewDimension::Cube),
                        ..default()
                    });
                images.add(img)
            })
            .clone();
        (white_srgb, flat_normal, white_linear, dummy_cube)
    }
}
