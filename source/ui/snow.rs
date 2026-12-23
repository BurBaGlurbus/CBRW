//! The snow of the Main Menu (`level0` #1684). It runs like the snow of the maps
//! (`map/air.rs`), but it falls into a room and lies on the floor until it has melted.

use super::menu::{MenuAssets, MenuEntity};
use crate::{
    AppMode,
    map::{
        air::AirData,
        paint::{Paints, Textures},
    },
};
use avian3d::prelude::{Collider, RigidBody};
use bevy::prelude::*;
use fps_controller::controller::build_solid_trimesh;
use serde::Deserialize;

/// What `importers/menu_snow.py` writes.
#[derive(Deserialize)]
pub(super) struct SnowData {
    air: AirData,
    /// The corners of everything that stops the snow, three for each triangle.
    room: Vec<Vec3>,
}

impl SnowData {
    fn walls(&self) -> Option<Collider> {
        let corners: Vec<u32> = (0..self.room.len() as u32).collect();
        let (triangles, _) = corners.as_chunks();
        build_solid_trimesh(self.room.clone(), triangles.to_vec())
    }
}

/// The physics stand still in the menu, but whoever asks for the walls finds them all the same.
fn begin(
    mut commands: Commands,
    menu: Res<MenuAssets>,
    meshes: Res<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut paints: Paints,
) {
    let snow = &menu.scene.snow;
    let mut textures = Textures::new(menu.dir.clone());
    let air = snow.air.clone().prepare(&mut textures);
    let images = textures.images.into_iter().map(|image| images.add(image));
    let images: Vec<Handle<Image>> = images.collect();
    air.spawn(MenuEntity, &mut commands, &meshes, &images, &mut paints);
    if let Some(walls) = snow.walls() {
        commands.spawn((MenuEntity, RigidBody::Static, walls));
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(OnEnter(AppMode::Menu), begin);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        effect::particles::{self, Cloud, data::System},
        ui::menu::ensure_menu_imported,
    };
    use avian3d::prelude::{Gravity, Physics, PhysicsPlugins, PhysicsTime};
    use bevy::time::TimeUpdateStrategy;
    use std::{fs, sync::Arc, time::Duration};

    const FRAME: Duration = Duration::from_millis(16);
    /// The largest flakes have a radius of 0.15 metres.
    const LYING: f32 = 0.16;

    /// The snow of the menu in its room, where the physics stand still, and the lowest and the
    /// highest corner of the room.
    fn begin() -> (App, Entity, [Vec3; 2]) {
        let file = ensure_menu_imported().unwrap().join("scene.json");
        let text = fs::read_to_string(file).unwrap();
        let mut menu: serde_json::Value = serde_json::from_str(&text).unwrap();
        let system = menu["snow"]["air"]["systems"][0]["system"].clone();
        let system: System = serde_json::from_value(system).unwrap();
        let snow: SnowData = serde_json::from_value(menu["snow"].take()).unwrap();
        let walls = snow.walls().unwrap();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            bevy::mesh::MeshPlugin,
            PhysicsPlugins::default(),
        ))
        .insert_resource(Gravity(Vec3::NEG_Y * 9.81))
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        particles::install(&mut app);
        app.finish();
        app.cleanup();
        let world = app.world_mut();
        world.resource_mut::<Time<Physics>>().pause();
        let place = system.standing();
        let snowing = world.spawn((Cloud::new(Arc::new(system)), place)).id();
        world.spawn((MenuEntity, RigidBody::Static, walls));
        let corners = |choose: fn(Vec3, Vec3) -> Vec3| snow.room.iter().copied().reduce(choose);
        let room = [corners(Vec3::min), corners(Vec3::max)].map(Option::unwrap);
        (app, snowing, room)
    }

    #[test]
    #[ignore = "reads the original's files"]
    fn the_snow_comes_to_rest_on_the_floor() {
        let (mut app, snowing, [low, high]) = begin();
        let floor = low.y;
        assert_eq!(floor, -4.0);
        // The cloud is larger than the room, and outside there is no floor.
        let inside = |app: &App| -> Vec<Vec3> {
            let snow = app.world().get::<Cloud>(snowing).unwrap();
            assert!((515..=535).contains(&snow.particles.len()));
            let places = snow.particles.iter().map(|flake| flake.place);
            let is_inside = |place: &Vec3| {
                let way = (place - low).min(high - place);
                way.x > 1.0 && way.z > 1.0
            };
            places.filter(is_inside).collect()
        };
        let lying = |flakes: &[Vec3]| -> Vec<Vec3> {
            let flakes = flakes.iter().copied();
            flakes.filter(|place| place.y < floor + LYING).collect()
        };
        // It has been falling for a long time when the menu opens, and goes on like that.
        for frames in [1, 600] {
            for _ in 0..frames {
                app.update();
            }
            let flakes = inside(&app);
            assert!(flakes.iter().all(|place| place.y > floor - 1e-3));
            // It falls for 3.4 of its 7 seconds, from 4.5 to 19.5 metres above the floor.
            let share = lying(&flakes).len() as f32 / flakes.len() as f32;
            assert!((0.4..0.63).contains(&share), "{share}");
        }
        // Nothing slides over the floor, although the field still blows there.
        let before = lying(&inside(&app));
        app.update();
        let after = inside(&app);
        let is_still = |place: &&Vec3| {
            let ways = after.iter().map(|now| now.xz().distance(place.xz()));
            ways.fold(f32::INFINITY, f32::min) < 1e-3
        };
        let still = before.iter().filter(is_still).count();
        // Some have melted, or were still on their last centimetre.
        assert!(
            still > 100 && still + 5 > before.len(),
            "{still} {}",
            before.len()
        );
    }
}
