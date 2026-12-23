//! What the shaders know about a camera and its picture.

use super::{bloom::Sizes, treatment::Treatment};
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
}

type Eye<'a> = (RenderEntity, &'a Camera, &'a Treatment);

pub fn extract(mut commands: Commands, eyes: Extract<Query<Eye>>, mut frame: Local<u32>) {
    *frame = frame.wrapping_add(1);
    for (entity, camera, treatment) in &eyes {
        let size = camera.physical_target_size().unwrap_or(UVec2::ONE);
        let numbers = Numbers {
            noise_start: UVec2::new(fastrand::u32(0..64), fastrand::u32(0..64)),
            noise_layer: *frame,
            bloom_reach: Sizes::of(size).reach,
        };
        let mut entity = commands.entity(entity);
        entity.insert((*treatment, numbers));
    }
}
