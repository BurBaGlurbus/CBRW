//! What happens to the finished picture of a camera, as in the original, which uses Unity's
//! "Post Processing Stack v2".
//!
//! The original computes with colours as they are written on the screen. So do all steps here. The
//! last one turns the picture into light, because Bevy draws the interface on it in light.

mod art;
mod bloom;
mod edges;
mod focus;
mod motion;
mod numbers;
mod occlusion;
mod painter;
mod profile;
#[cfg(test)]
mod reference;
mod steps;
#[cfg(test)]
mod studio;
#[cfg(test)]
mod tests;
mod treatment;

use art::Art;
use bevy::{
    asset::embedded_asset,
    core_pipeline::{
        Core3d, Core3dSystems, core_3d::main_opaque_pass_3d, tonemapping::tonemapping,
    },
    pbr::main_transmissive_pass_3d,
    prelude::*,
    render::{
        ExtractSchedule, GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems,
        extract_component::UniformComponentPlugin, extract_resource::ExtractResourcePlugin,
        view::prepare_view_targets,
    },
    shader::Shader,
};
use fps_controller::settings::GameSettings;
use numbers::Numbers;
use painter::{Samplers, file};
pub use treatment::{Lens, camera};

/// Whether the shaders of the materials still end with light. As soon as all of them write their
/// colours as the original does, this becomes `false`, and nothing else has to change here: the
/// step that turns the light into written colours is then left out.
pub const MATERIALS_WRITE_LIGHT: bool = true;

/// Shaders that others import. Bevy only finds them while somebody holds them.
#[derive(Resource)]
struct Imported {
    _shaders: Vec<Handle<Shader>>,
}

pub fn install(app: &mut App) {
    install_steps(app);
    art::install(app);
}

fn install_steps(app: &mut App) {
    embedded_asset!(app, "source", "bloom.wesl");
    embedded_asset!(app, "source", "colours.wesl");
    embedded_asset!(app, "source", "darken.wesl");
    embedded_asset!(app, "source", "distance.wesl");
    embedded_asset!(app, "source", "edges.wesl");
    embedded_asset!(app, "source", "enlarge.wesl");
    embedded_asset!(app, "source", "finish.wesl");
    embedded_asset!(app, "source", "focus.wesl");
    embedded_asset!(app, "source", "motion.wesl");
    embedded_asset!(app, "source", "numbers.wesl");
    embedded_asset!(app, "source", "occlusion.wesl");
    let files = app.world().resource::<AssetServer>();
    let _shaders = ["bloom", "colours", "numbers"].map(|name| files.load(file(name)));
    app.insert_resource(Imported {
        _shaders: _shaders.into(),
    });
    let follow = treatment::follow.run_if(resource_exists::<GameSettings>);
    app.add_systems(Startup, (art::prepare, treatment::find_samples))
        .add_systems(PostUpdate, follow)
        .add_plugins((
            UniformComponentPlugin::<Numbers>::default(),
            ExtractResourcePlugin::<Art>::default(),
        ));
    let Some(drawing) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    drawing
        .init_gpu_resource::<Samplers>()
        .add_systems(RenderStartup, steps::prepare)
        .add_systems(ExtractSchedule, numbers::extract)
        .add_systems(
            Render,
            steps::fill_with_written_colours
                .in_set(RenderSystems::PrepareViews)
                .before(prepare_view_targets),
        )
        .add_systems(
            Core3d,
            (
                // Water shows what lies below it with its occlusion, and has none itself. So it
                // comes later, and everything translucent after that.
                steps::darken_corners
                    .after(main_opaque_pass_3d)
                    .before(main_transmissive_pass_3d)
                    .in_set(Core3dSystems::MainPass),
                steps::develop
                    .after(tonemapping)
                    .in_set(Core3dSystems::PostProcess),
            ),
        );
}
