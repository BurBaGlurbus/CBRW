//! Walls of light: around the hill of King of the Hill and the stage of Bustling Buttons, and
//! the shock wave of the crab (the shader "AdultLink/HoloShield").

use bevy::{
    asset::embedded_asset, prelude::*, render::render_resource::AsBindGroup, shader::ShaderRef,
};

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
}

impl Material for ShieldMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/map/shield.wesl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn enable_prepass() -> bool {
        false
    }
}

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "shield.wesl");
    app.add_plugins(MaterialPlugin::<ShieldMaterial>::default());
}
