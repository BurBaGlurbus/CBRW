//! `--from x,y,z,yaw,pitch,fov` lets `--map-preview` and `--dorm-preview` take their picture from
//! another place than the start, to compare it with a picture of the original. The angles are in
//! degrees. Yaw turns to the left and starts at -z, a positive pitch looks up, and the field of view
//! is from top to bottom.

use bevy::prelude::*;
use fps_controller::controller::{FpsCamera, MovementEvents};

const OPTION: &str = "--from";

#[derive(Resource, Debug, PartialEq)]
struct Viewpoint {
    place: Transform,
    fov: f32,
}

impl Viewpoint {
    fn read(text: &str) -> Option<Self> {
        let numbers: Option<Vec<f32>> = text.split(',').map(|part| part.parse().ok()).collect();
        let [x, y, z, yaw, pitch, fov] = numbers?.try_into().ok()?;
        Some(Self {
            place: place([x, y, z], yaw, pitch),
            fov: fov.to_radians(),
        })
    }
}

/// Where a camera stands and how it looks, with the angles of `--from`.
pub fn place(at: [f32; 3], yaw: f32, pitch: f32) -> Transform {
    let turn = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
    Transform::from_translation(at.into()).with_rotation(turn)
}

fn stand_there(
    viewpoint: Res<Viewpoint>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<FpsCamera>>,
) {
    for (mut place, mut projection) in &mut cameras {
        *place = viewpoint.place;
        if let Projection::Perspective(lens) = &mut *projection {
            lens.fov = viewpoint.fov;
        }
    }
}

/// Tells whether there is such a place.
pub fn install(app: &mut App) -> bool {
    let mut options = std::env::args().skip_while(|option| option != OPTION);
    let Some(text) = options.nth(1) else {
        return false;
    };
    let Some(viewpoint) = Viewpoint::read(&text) else {
        warn!("{OPTION} needs x,y,z,yaw,pitch,fov");
        return false;
    };
    app.insert_resource(viewpoint).add_systems(
        PostUpdate,
        stand_there
            .after(MovementEvents)
            .before(TransformSystems::Propagate),
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_viewpoint_is_six_numbers() {
        let viewpoint = Viewpoint::read("1,2.5,-3,90,-30,60").unwrap();
        assert_eq!(viewpoint.place.translation, Vec3::new(1.0, 2.5, -3.0));
        // To the left and down.
        let ahead = Vec3::new(-0.75_f32.sqrt(), -0.5, 0.0);
        assert!(viewpoint.place.forward().abs_diff_eq(ahead, 1e-6));
        assert_eq!(viewpoint.fov, 60.0_f32.to_radians());
        assert_eq!(Viewpoint::read("1,2,3"), None);
        assert_eq!(Viewpoint::read("a,2,3,4,5,6"), None);
    }
}
