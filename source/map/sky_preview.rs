//! `--map-preview <map> --sky-preview` writes pictures of nothing but the sky, and what each of
//! them shows. `importers/check_sky.py` compares them with the game's own files.

use super::{explorer::ActiveMap, sky::SkyMaterial};
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use fps_controller::{controller::FpsCamera, settings::GameSettings};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// Where the camera looks: turned to the left and upwards, in degrees. All faces, edges between
/// them and corners come into the picture.
const VIEWS: [[f32; 2]; 10] = [
    [0.0, 0.0],
    [90.0, 0.0],
    [180.0, 0.0],
    [270.0, 0.0],
    [45.0, 35.0],
    [135.0, -35.0],
    [225.0, 60.0],
    [315.0, 15.0],
    [20.0, 90.0],
    [200.0, -90.0],
];
/// The camera stands so far from the middle of the map and looks away from it.
const AWAY: f32 = 10_000.0;
/// After so many seconds the shaders are ready.
const START: f32 = 8.0;
/// For so many seconds the camera stands still before a picture.
const REST: f32 = 0.1;

pub fn preview(
    mut commands: Commands,
    mut settings: ResMut<GameSettings>,
    mut cameras: Query<(&mut FpsCamera, &GlobalTransform, &Projection)>,
    skies: Query<&MeshMaterial3d<SkyMaterial>>,
    (materials, map, time): (Res<Assets<SkyMaterial>>, Res<ActiveMap>, Res<Time>),
    (mut shown, mut seconds): (Local<Vec<Value>>, Local<f32>),
    mut exit: MessageWriter<AppExit>,
) {
    let Ok((mut camera, place, Projection::Perspective(lens))) = cameras.single_mut() else {
        return;
    };
    let mut skies = skies.iter().filter_map(|sky| materials.get(&sky.0));
    let Some(sky) = skies.next() else {
        return;
    };
    let file = |number: usize| format!("target/sky-{}-{number}.png", map.id);
    *seconds += time.delta_secs();
    // Another thread writes the pictures.
    let number = shown.len();
    if number > 0 && !Path::new(&file(number - 1)).exists() {
        return;
    }
    let Some(&[left, up]) = VIEWS.get(number) else {
        let facts = Value::from(std::mem::take(&mut *shown)).to_string();
        let is_noted = fs::write(format!("target/sky-{}.json", map.id), facts);
        exit.write(is_noted.map_or(AppExit::error(), |()| AppExit::Success));
        return;
    };
    if camera.placed.is_none() {
        // What changes the colours of a finished picture would only disturb.
        (settings.bloom, settings.anti_aliasing) = (0, 0);
        (settings.motion_blur, settings.ambient_occlusion) = (false, false);
    }
    let turn = Quat::from_euler(EulerRot::YXZ, left.to_radians(), up.to_radians(), 0.0);
    let wanted = Transform::from_translation(turn * Vec3::NEG_Z * AWAY).with_rotation(turn);
    if camera.placed != Some(wanted) {
        camera.placed = Some(wanted);
        *seconds = seconds.min(START);
        let _ = fs::remove_file(file(number));
    } else if *seconds > START + REST {
        let picture = Screenshot::primary_window();
        commands.spawn(picture).observe(save_to_disk(file(number)));
        shown.push(json!({
            "rotation": place.rotation().to_array(),
            "field_of_view": lens.fov,
            "seconds": sky.age(&time),
        }));
    }
}
