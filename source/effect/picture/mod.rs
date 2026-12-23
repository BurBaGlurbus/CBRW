//! What happens to the finished picture of a camera, as in the original, which uses Unity's
//! "Post Processing Stack v2".
//!
//! The original computes with colours as they are written on the screen, and so does everything here:
//! all shaders of the world end with `finish` of `source/light/finish.wesl`, which puts such a
//! colour into the picture, and all steps go on with them. The interface is mixed with them, too
//! (`crate::ui::canvas`), and only then the picture is turned into light for the screen. A material
//! or a camera of Bevy's own does not fit to that, which the tests watch over.

mod art;
mod bloom;
mod edges;
mod focus;
mod hand;
mod motion;
mod numbers;
mod occlusion;
mod painter;
mod profile;
#[cfg(test)]
mod reference;
mod steps;
#[cfg(test)]
pub mod studio;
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
    hand::install(app);
    let Some(drawing) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    drawing
        .init_gpu_resource::<Samplers>()
        .add_systems(RenderStartup, steps::prepare)
        .add_systems(ExtractSchedule, numbers::extract)
        .add_systems(
            Render,
            steps::keep_written_colours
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
                (steps::develop, hand::draw, steps::keep)
                    .chain()
                    .after(tonemapping)
                    .in_set(Core3dSystems::PostProcess),
            ),
        );
}
