//! `--sound-preview` takes the camera to the sounds of a map, so that a recording of that
//! (`--map <number> --hidden --record-sound`) can be compared with their clips. In the dorm
//! (`--dorm`) the player goes to and fro instead, because the recording of the original has the
//! wind and steps.

use super::{HeardFrom, MapSound, Reach};
use crate::AppMode;
use bevy::prelude::*;
use fps_controller::{
    controller::{FpsCamera, FpsSettings},
    settings::InputBind,
};
use std::f32::consts::FRAC_PI_2;

/// Nothing but the ambience is heard so far above a map.
const ABOVE: Vec3 = Vec3::new(0.0, 5000.0, 0.0);
/// Seconds there, and at each other place.
const FIRST_STAY: f32 = 25.0;
const STAY: f32 = 3.0;
/// Shares of the greatest distance of a sound.
const DISTANCES: [f32; 4] = [0.2, 0.5, 0.9, 1.1];
/// So near to a film there is no wall before its music, which needs a while to become clear.
const BESIDE: Vec3 = Vec3::new(0.0, 0.0, 0.2);
const LONG_STAY: f32 = 8.0;
/// Seconds in the dorm: without a step, all of it, and one way.
const STILL: f32 = 12.0;
const STROLL: f32 = 24.0;
const WAY: f32 = 1.5;

/// Places for the camera, and how long it stays there.
fn stops<'a>(sounds: impl Iterator<Item = &'a MapSound>) -> Vec<(Transform, f32)> {
    let mut stops = vec![(Transform::from_translation(ABOVE), FIRST_STAY)];
    for sound in sounds.filter(|sound| sound.part.is_none()) {
        if sound.walls.is_some() {
            let beside = Transform::from_translation(sound.position + BESIDE);
            stops.push((beside, LONG_STAY));
        }
        let Reach::Curve { far, .. } = sound.tone.reach else {
            continue;
        };
        let behind =
            |share: f32| Transform::from_translation(sound.position + Vec3::Z * share * far);
        stops.extend(DISTANCES.map(|share| (behind(share), STAY)));
        // Now it is on the right.
        let beside = behind(DISTANCES[0]).with_rotation(Quat::from_rotation_y(FRAC_PI_2));
        stops.push((beside, STAY));
    }
    stops
}

/// Seconds since the sounds have begun, and what is left of the way, the next place last.
#[derive(Resource, Default)]
struct Walk {
    seconds: f32,
    stops: Option<Vec<(Transform, f32)>>,
}

/// The sounds begin when the curtain opens.
fn has_begun(voices: Query<(), With<HeardFrom>>, walk: Res<Walk>) -> bool {
    !voices.is_empty() || walk.seconds > 0.0
}

fn fly(
    time: Res<Time>,
    mut walk: ResMut<Walk>,
    sounds: Query<&MapSound>,
    mut cameras: Query<&mut FpsCamera>,
    mut exit: MessageWriter<AppExit>,
) {
    walk.seconds += time.delta_secs();
    let seconds = walk.seconds;
    let way = walk.stops.get_or_insert_with(|| {
        let mut stops = stops(sounds.iter());
        stops.reverse();
        stops
    });
    let Some((place, left)) = way.last_mut() else {
        exit.write(AppExit::Success);
        return;
    };
    for mut camera in &mut cameras {
        if camera.placed != Some(*place) {
            info!("At {} after {seconds:.2} s", place.translation);
            camera.placed = Some(*place);
        }
    }
    *left -= time.delta_secs();
    if *left <= 0.0 {
        way.pop();
    }
}

fn stroll(
    time: Res<Time>,
    settings: Res<FpsSettings>,
    mut walk: ResMut<Walk>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut exit: MessageWriter<AppExit>,
) {
    walk.seconds += time.delta_secs();
    if walk.seconds > STROLL {
        exit.write(AppExit::Success);
    } else if walk.seconds > STILL {
        let is_back = ((walk.seconds - STILL) / WAY) as u32 % 2 == 1;
        let ways = [
            (settings.keys.forward, !is_back),
            (settings.keys.backward, is_back),
        ];
        for (way, is_mine) in ways {
            match way {
                InputBind::Key(key) if is_mine => keys.press(key),
                InputBind::Key(key) => keys.release(key),
                InputBind::Mouse(_) => {}
            }
        }
    }
}

pub(super) fn install(app: &mut App) {
    if std::env::args_os().any(|arg| arg == "--sound-preview") {
        app.init_resource::<Walk>().add_systems(
            Update,
            (
                fly.run_if(in_state(AppMode::Map)),
                stroll.run_if(in_state(AppMode::Dorm)),
            )
                .run_if(has_begun),
        );
    }
}
