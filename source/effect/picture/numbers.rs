//! What the shaders know about a camera and its picture.

use super::{
    bloom::Sizes,
    treatment::{Still, Treatment},
};
use bevy::{
    prelude::*,
    render::{Extract, render_resource::ShaderType, sync_world::RenderEntity},
};

/// As in `numbers.wesl`.
#[derive(Component, Clone, Copy, Debug, Default, ShaderType)]
pub struct Numbers {
    noise_start: UVec2,
    noise_layer: u32,
    bloom_reach: f32,
    near: f32,
    far: f32,
    half_width: f32,
    fog_density: f32,
    contrast: f32,
}

/// As much darker as written colours get by a factor, light gets by this power of it. That comes
/// close enough to the curve between them.
const CONTRAST_OF_LIGHT: f32 = 2.2;

/// `ComputeFog` of the original's post-processing only knows the fog of the scene.
fn density_of(fog: Option<&DistanceFog>) -> f32 {
    match fog {
        Some(DistanceFog {
            falloff: FogFalloff::ExponentialSquared { density },
            color,
            ..
        }) if color.alpha() > 0.0 => *density,
        _ => 0.0,
    }
}

type Eye<'a> = (
    RenderEntity,
    &'a Camera,
    &'a Treatment,
    &'a Still,
    Option<&'a DistanceFog>,
);

pub fn extract(mut commands: Commands, eyes: Extract<Query<Eye>>, mut frame: Local<u32>) {
    *frame = frame.wrapping_add(1);
    for (entity, camera, treatment, still, fog) in &eyes {
        let size = camera.physical_target_size().unwrap_or(UVec2::ONE);
        let projection = camera.clip_from_view();
        let numbers = Numbers {
            noise_start: UVec2::new(fastrand::u32(0..64), fastrand::u32(0..64)),
            noise_layer: *frame,
            bloom_reach: Sizes::of(size).reach,
            // Out of the matrix of a camera whose picture has no far plane.
            near: projection.w_axis.z,
            far: treatment.far,
            half_width: projection.x_axis.x.recip(),
            fog_density: density_of(fog),
            contrast: if treatment.holds_light {
                CONTRAST_OF_LIGHT
            } else {
                1.0
            },
        };
        let mut entity = commands.entity(entity);
        entity.insert((*treatment, still.clone(), numbers));
    }
}
