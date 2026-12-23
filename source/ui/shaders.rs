//! Tells whether the graphics card can draw everything that is in the picture.
//!
//! It needs a pipeline for each kind of surface under each kind of light: shaders and all that
//! goes with them. Bevy prepares them beside the game, and until then it leaves out what needs
//! them. In the original a frame waits for what it is the first to need, so nothing is ever
//! missing there. To get the same picture here, a new scene stays behind the curtain
//! ([`super::fade`]) until it is complete.

use bevy::{
    prelude::*,
    render::{Render, RenderApp, RenderSystems, render_resource::PipelineCache},
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// How many pipelines were still missing in the last picture.
#[derive(Resource, Clone, Default)]
pub struct Missing(Arc<AtomicUsize>);

impl Missing {
    pub fn count(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    pub fn set(&self, number: usize) {
        self.0.store(number, Ordering::Relaxed);
    }
}

fn count(pipelines: Res<PipelineCache>, missing: Res<Missing>) {
    missing.set(pipelines.waiting_pipelines().count());
}

pub fn install(app: &mut App) {
    let missing = Missing::default();
    app.insert_resource(missing.clone());
    if let Some(drawing) = app.get_sub_app_mut(RenderApp) {
        drawing
            .insert_resource(missing)
            .add_systems(Render, count.in_set(RenderSystems::Cleanup));
    }
}
