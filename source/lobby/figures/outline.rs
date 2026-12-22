//! Coloured lines around players with a role and around things that can be used. The original
//! (the package "Quick Outline") marks the whole area of a mesh in the stencil buffer, then
//! draws the mesh a little larger wherever there is no mark, so that no line ever runs across
//! the thing itself. The main pass of Bevy has no stencil buffer. Here the alpha of the
//! picture holds the marks, which is 1 after all other meshes: everything that has a line
//! sets it to 0, then the lines are drawn as strongly as it says, then it becomes 1 again.

use bevy::{
    asset::embedded_asset,
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::{MeshVertexBufferLayoutRef, VertexAttributeValues},
    pbr::{MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    render::render_resource::{
        AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, ColorWrites,
        CompareFunction, RenderPipelineDescriptor, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};
use std::collections::HashMap;

/// `GameModeTag.OutlineTagger` `0x14FF020` and its relatives.
const ROLE: Color = Color::srgb(1.0, 0.0, 0.0);
/// `PlayerCustomization.crownColor`.
const CROWN: Color = Color::srgb(1.0, 0.7894, 0.0);
/// All outlines of the game have the width 7, in thousandths of the distance.
const WIDTH: f32 = 0.007;
/// The depth of lines that are seen through walls: in front of the world, which reaches this
/// only a few centimetres before the eyes, and behind the item in the own hand.
const BEFORE_THE_WORLD: f32 = 0.9;
/// Lines come after everything else that is blended, one step after the other (the queues
/// "Transparent+100" and "Transparent+110"). Much farther than any map is wide.
const LATER: f32 = 1e6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Mark,
    Draw,
    Clean,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
#[bind_group_data(Step)]
pub struct OutlineMaterial {
    #[uniform(0)]
    color: LinearRgba,
    #[uniform(0)]
    width: f32,
    /// Instead of the depth of the mesh, or 0.
    #[uniform(0)]
    depth: f32,
    step: Step,
}

impl From<&OutlineMaterial> for Step {
    fn from(material: &OutlineMaterial) -> Self {
        material.step
    }
}

impl Material for OutlineMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://CBRW/lobby/figures/outline.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/lobby/figures/outline.wesl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn depth_bias(&self) -> f32 {
        match self.step {
            Step::Mark => LATER,
            Step::Draw => 2.0 * LATER,
            Step::Clean => 3.0 * LATER,
        }
    }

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
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let is_line = key.bind_group_data == Step::Draw;
        descriptor.primitive.cull_mode = None;
        if let Some(depth) = descriptor.depth_stencil.as_mut().filter(|_| !is_line) {
            depth.depth_compare = Some(CompareFunction::Always);
        }
        let targets = descriptor
            .fragment
            .iter_mut()
            .flat_map(|part| &mut part.targets);
        for target in targets.flatten() {
            (target.blend, target.write_mask) = if is_line {
                let color = BlendComponent {
                    src_factor: BlendFactor::DstAlpha,
                    dst_factor: BlendFactor::OneMinusDstAlpha,
                    operation: BlendOperation::Add,
                };
                let alpha = BlendComponent::REPLACE;
                (Some(BlendState { color, alpha }), ColorWrites::COLOR)
            } else {
                (None, ColorWrites::ALPHA)
            };
        }
        Ok(())
    }
}

/// One kind of outline.
#[derive(Debug, Clone, PartialEq)]
pub struct Line([Handle<OutlineMaterial>; 3]);

impl Line {
    /// What each of the three meshes of an outline needs besides its place.
    pub fn looks(&self) -> impl Iterator<Item = (Step, impl Bundle + Clone)> {
        let steps = [Step::Mark, Step::Draw, Step::Clean];
        steps.into_iter().zip(&self.0).map(|(step, material)| {
            let material = MeshMaterial3d(material.clone());
            (step, (material, NotShadowCaster, NotShadowReceiver))
        })
    }
}

/// The outlines that there are.
#[derive(Resource)]
pub struct Lines {
    pub role: Line,
    pub crown: Line,
    /// Around the thing that the interaction key would use. Walls do not hide it.
    pub thing: Line,
}

impl FromWorld for Lines {
    fn from_world(world: &mut World) -> Self {
        let mut materials = world.resource_mut::<Assets<OutlineMaterial>>();
        let mut line = |color: Color, depth: f32| {
            let mut add = |step, alpha, width| {
                materials.add(OutlineMaterial {
                    color: color.with_alpha(alpha).into(),
                    width,
                    depth,
                    step,
                })
            };
            Line([
                add(Step::Mark, 0.0, 0.0),
                add(Step::Draw, 1.0, WIDTH),
                add(Step::Clean, 1.0, 0.0),
            ])
        };
        Self {
            role: line(ROLE, 0.0),
            crown: line(CROWN, 0.0),
            thing: line(Color::WHITE, BEFORE_THE_WORLD),
        }
    }
}

/// The mesh with one normal for all corners that meet in a point, so that its edges stay
/// closed when it grows (`Outline.SmoothNormals`). Only meshes without bones have it.
pub fn closed(mesh: &Mesh) -> Option<Mesh> {
    let vectors = |attribute| match mesh.attribute(attribute)? {
        VertexAttributeValues::Float32x3(vectors) => Some(vectors),
        _ => None,
    };
    let places = vectors(Mesh::ATTRIBUTE_POSITION)?;
    let normals = vectors(Mesh::ATTRIBUTE_NORMAL)?;
    // Adding 0 makes one number of the two zeros.
    let point = |place: &[f32; 3]| place.map(|value| (value + 0.0).to_bits());
    let mut sums: HashMap<[u32; 3], Vec3> = HashMap::new();
    for (place, normal) in places.iter().zip(normals) {
        *sums.entry(point(place)).or_default() += Vec3::from_array(*normal);
    }
    let normals: Vec<_> = places
        .iter()
        .map(|place| sums[&point(place)].normalize_or_zero().to_array())
        .collect();
    let closed = Mesh::new(mesh.primitive_topology(), mesh.asset_usage)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, places.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    Some(match mesh.indices() {
        Some(corners) => closed.with_inserted_indices(corners.clone()),
        None => closed,
    })
}

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "outline.wesl");
    app.add_plugins(MaterialPlugin::<OutlineMaterial>::default())
        .init_resource::<Lines>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grown_box_has_no_gaps() {
        let mesh = Cuboid::new(1.0, 2.0, 3.0).mesh().build();
        let closed = closed(&mesh).unwrap();
        let vectors = |attribute| {
            let values = closed.attribute(attribute).unwrap();
            values.as_float3().unwrap().to_vec()
        };
        let places = vectors(Mesh::ATTRIBUTE_POSITION);
        assert_eq!(places.len(), 24);
        for (place, normal) in places.iter().zip(vectors(Mesh::ATTRIBUTE_NORMAL)) {
            let outwards = Vec3::from_array(*place).signum().normalize();
            assert!(outwards.distance(Vec3::from_array(normal)) < 1e-6);
        }
    }
}
