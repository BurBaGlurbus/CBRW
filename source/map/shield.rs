//! Walls of light: around the hill of King of the Hill and the stage of Bustling Buttons, and
//! the shock wave of the crab (the shader "AdultLink/HoloShield").

use crate::shadow::move_casters;
use bevy::{
    asset::{AssetEventSystems, RenderAssetUsages, embedded_asset, uuid_handle},
    mesh::MeshVertexBufferLayoutRef,
    pbr::{MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    render::{
        render_resource::{
            AsBindGroup, Face, RenderPipelineDescriptor, SpecializedMeshPipelineError,
        },
        storage::ShaderBuffer,
    },
    shader::ShaderRef,
};
use fps_controller::controller::FpsCamera;

/// Where the player's eye is.
const EYE: Handle<ShaderBuffer> = uuid_handle!("b1f3b0d2-6a0e-4f57-8c53-2c9c1f6e7d15");

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct ShieldMaterial {
    /// Both colours are as the original writes them, some of them brighter than white.
    #[uniform(0)]
    pub color: Vec4,
    /// Comes on top where one looks along the surface.
    #[uniform(0)]
    pub rim: Vec4,
    /// Runs along. Only its brightness counts.
    #[texture(1)]
    #[sampler(2)]
    pub pattern: Option<Handle<Image>>,
    /// [`EYE`], which its shadow asks for.
    #[storage(3, read_only, visibility(fragment))]
    eye: Handle<ShaderBuffer>,
}

impl ShieldMaterial {
    pub fn new(color: Vec4, rim: Vec4, pattern: Option<Handle<Image>>) -> Self {
        Self {
            color,
            rim,
            pattern,
            eye: EYE,
        }
    }
}

impl Material for ShieldMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/map/shield.wesl".into()
    }

    /// Only its shadow uses this.
    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://CBRW/map/shield_shadow.wesl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn enable_prepass() -> bool {
        false
    }

    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // What looks away from the sun casts no shadow.
        descriptor.primitive.cull_mode = Some(Face::Back);
        move_casters(descriptor, layout, key.mesh_key)
    }
}

/// Tells the shadows where the player's eye is.
fn follow_eye(
    cameras: Query<(&GlobalTransform, Has<FpsCamera>), With<Camera3d>>,
    buffers: Option<ResMut<Assets<ShaderBuffer>>>,
    mut last: Local<Option<Vec3>>,
) {
    let camera = cameras.iter().max_by_key(|(_, is_player)| *is_player);
    let eye = camera.map_or(Vec3::ZERO, |(place, _)| place.translation());
    if *last == Some(eye) {
        return;
    }
    if let Some(mut buffers) = buffers {
        let buffer = ShaderBuffer::new(
            vec![eye.extend(1.0).to_array()],
            RenderAssetUsages::default(),
        );
        // It can only fail for a handle whose asset is gone.
        let _ = buffers.insert(&EYE, buffer);
        *last = Some(eye);
    }
}

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "shield.wesl");
    embedded_asset!(app, "source", "shield_shadow.wesl");
    app.add_plugins(MaterialPlugin::<ShieldMaterial>::default())
        .add_systems(Startup, follow_eye)
        .add_systems(
            PostUpdate,
            follow_eye
                .after(TransformSystems::Propagate)
                .before(AssetEventSystems),
        );
}
