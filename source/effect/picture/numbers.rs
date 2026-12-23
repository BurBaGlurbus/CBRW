//! What the shaders know about a camera and its picture.

use super::{
    bloom::Sizes,
    motion::tile_width,
    treatment::{Still, Treatment},
};
use bevy::{
    ecs::entity::EntityHashMap,
    prelude::*,
    render::{Extract, render_resource::ShaderType, sync_world::RenderEntity},
};

/// As in `numbers.wesl`.
#[derive(Component, Clone, Copy, Debug, Default, ShaderType)]
pub struct Numbers {
    last_clip_from_clip: Mat4,
    noise_start: UVec2,
    noise_layer: u32,
    tile_width: u32,
    occlusion: f32,
    thickness: f32,
    glow: f32,
    shutter_time: f32,
    steps: f32,
    exposure: f32,
    steepness: f32,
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
    Entity,
    RenderEntity,
    &'a Camera,
    &'a GlobalTransform,
    &'a Treatment,
    &'a Still,
    Option<&'a DistanceFog>,
);

pub fn extract(
    mut commands: Commands,
    eyes: Extract<Query<Eye>>,
    mut frame: Local<u32>,
    mut last: Local<EntityHashMap<Mat4>>,
) {
    *frame = frame.wrapping_add(1);
    last.retain(|&eye, _| eyes.contains(eye));
    for (eye, entity, camera, place, treatment, still, fog) in &eyes {
        let size = camera.physical_target_size().unwrap_or(UVec2::ONE);
        let projection = camera.clip_from_view();
        let clip_from_world = projection * place.to_matrix().inverse();
        let before = last.insert(eye, clip_from_world);
        let profile = treatment.profile;
        let numbers = Numbers {
            last_clip_from_clip: before.unwrap_or(clip_from_world) * clip_from_world.inverse(),
            noise_start: UVec2::new(fastrand::u32(0..64), fastrand::u32(0..64)),
            noise_layer: *frame,
            tile_width: tile_width(size),
            occlusion: profile.occlusion,
            thickness: profile.thickness,
            glow: profile.glow(),
            shutter_time: profile.shutter_time(),
            steps: profile.steps(),
            exposure: profile.exposure(),
            steepness: profile.steepness(),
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
