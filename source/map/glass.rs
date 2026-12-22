//! Glass, ladders and whatever else lets light through while lamps shine on it.

use bevy::{
    mesh::MeshVertexBufferLayoutRef,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
    },
    shader::ShaderDefVal,
};

/// Bevy's material with its own normals. Ambient occlusion needs a picture of all normals
/// first, and Bevy 0.20.1 then lights every surface with the normal from this picture. It
/// only knows what is not translucent, so glass would shine like the wall behind it, and
/// wherever there is only sky behind it, like nothing at all.
pub type GlassMaterial = ExtendedMaterial<StandardMaterial, OwnNormals>;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct OwnNormals {}

impl MaterialExtension for OwnNormals {
    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(fragment) = &mut descriptor.fragment {
            let foreign = ShaderDefVal::from("LOAD_PREPASS_NORMALS");
            fragment.shader_defs.retain(|part| *part != foreign);
        }
        Ok(())
    }
}

pub fn install(app: &mut App) {
    app.add_plugins(MaterialPlugin::<GlassMaterial>::default());
}
