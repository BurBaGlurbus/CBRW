//! Water, lava and milk (the shader "Stylized/Water").

use crate::light::LAMPS;
use bevy::{
    asset::embedded_asset,
    core_pipeline::prepass::DepthPrepass,
    pbr::ScreenSpaceTransmission,
    prelude::*,
    render::{
        render_resource::{AsBindGroup, ShaderType},
        storage::ShaderBuffer,
    },
    shader::ShaderRef,
};
use serde::Deserialize;

const SHADER: &str = "embedded://CBRW/map/water.wesl";

/// The numbers of a liquid. Its colours are as the original writes them, some of them brighter
/// than white.
#[derive(Deserialize, ShaderType, Debug, Clone, PartialEq)]
pub struct Liquid {
    /// The colour of what is so deep that nobody sees the ground.
    pub deep: Vec3,
    /// What is below fades with every metre of water in front of it.
    pub depth_density: f32,
    /// The colour far away from the eye.
    pub far: Vec3,
    pub distance_density: f32,
    /// What is below has this colour.
    pub shallow: Vec3,
    /// How bright the foam is.
    pub foam: f32,
    /// The colour around whatever stands in it, up to about this depth.
    pub edge: Vec3,
    pub edge_depth: f32,
    /// Two waves: how much further they are with each metre to the right and to the back, and with
    /// each second, and how high they go.
    pub waves: [Vec4; 2],
    /// Metres until the foam repeats, and how fast and from where it runs, as a share of that.
    pub foam_size: f32,
    pub foam_speed: f32,
    pub foam_shift: f32,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct WaterMaterial {
    #[uniform(0)]
    pub liquid: Liquid,
    #[texture(1)]
    #[sampler(2)]
    pub foam: Option<Handle<Image>>,
    /// [`LAMPS`]
    #[storage(3, read_only, visibility(vertex))]
    pub lamps: Handle<ShaderBuffer>,
}

impl WaterMaterial {
    pub fn new(liquid: Liquid, foam: Option<Handle<Image>>) -> Self {
        Self {
            liquid,
            foam,
            lamps: LAMPS,
        }
    }
}

impl Liquid {
    /// What `water.wesl` makes of a colour that lies `depth` metres below the water, and so many
    /// metres from the eye. `foam` is the colour of its texture there.
    pub fn shown(&self, below: Vec3, depth: f32, distance: f32, foam: Vec3) -> Vec3 {
        let clear = (-depth * self.depth_density).exp();
        let near = (-distance * self.distance_density).exp();
        let water = self.deep.lerp(below * self.shallow, clear);
        let edge = (-depth / self.edge_depth).exp().round();
        self.far.lerp(water, near) + foam * near * self.foam + self.edge * edge
    }
}

impl Material for WaterMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    /// It is drawn after everything solid, and gets a picture of that.
    fn reads_view_transmission_texture(&self) -> bool {
        true
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

/// For water, cameras have to know how far away everything solid is, and to keep a picture of it.
/// Most maps have water, and a camera that changes needs other shaders for everything it sees. So
/// all of them do it always.
fn look_through(
    mut commands: Commands,
    cameras: Query<Entity, (With<Camera3d>, Without<ScreenSpaceTransmission>)>,
) {
    for camera in &cameras {
        commands
            .entity(camera)
            .insert((DepthPrepass, ScreenSpaceTransmission::default()));
    }
}

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "water.wesl");
    app.add_plugins(MaterialPlugin::<WaterMaterial>::default())
        .add_systems(Update, look_through);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the importer writes the sea of most maps.
    const SEA: &str = r#"{"depth_density":0.061,"distance_density":0.003,"foam":0.2,
        "edge_depth":0.3,"foam_size":20.0,"foam_speed":0.05,"foam_shift":0.32,
        "deep":[0.0,0.2,0.566],"far":[0.0,0.0144,0.1415],"shallow":[0.0,0.346,0.731],
        "edge":[1.0,1.0,1.0],"waves":[[1.0,-1.0,0.25,0.04],[0.1,-0.4,1.0,0.05]]}"#;

    #[test]
    fn water_hides_what_is_deep_and_gets_dark_far_away() {
        let sea: Liquid = serde_json::from_str(SEA).unwrap();
        let near = |found: Vec3, expected: [f32; 3]| {
            let error = (found - Vec3::from(expected)).abs().max_element();
            assert!(error < 1e-3, "{found} instead of {expected:?}");
        };
        // A white ground gets the colour of shallow water, and there is foam around what stands
        // in it.
        near(
            sea.shown(Vec3::ONE, 0.0, 0.0, Vec3::ZERO),
            [1.0, 1.346, 1.731],
        );
        // Half of it is left where e^(-0.061 * depth) is 0.5.
        let half = 2_f32.ln() / 0.061;
        near(
            sea.shown(Vec3::ONE, half, 0.0, Vec3::ZERO),
            [0.0, 0.273, 0.6485],
        );
        // The same for the distance, which takes the foam away too.
        let half = 2_f32.ln() / 0.003;
        near(
            sea.shown(Vec3::ONE, 1e5, half, Vec3::ONE),
            [0.1, 0.2072, 0.45375],
        );
    }
}
