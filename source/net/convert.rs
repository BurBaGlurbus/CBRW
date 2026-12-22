//! Turns packet values, which are Unity's, into this project's Bevy axes and back.
//!
//! Both engines have x to the right and y up. Unity looks along +z in a left-handed system,
//! Bevy along -z in a right-handed one, so the whole world is mirrored in z, exactly as
//! `importers/import_map.py` mirrors the maps. The same function converts both ways.

use bevy::math::{Mat3, Quat, Vec3};

/// A position, direction or velocity.
pub fn vector(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, -v.z)
}

/// Mirroring in z keeps the turn about z and reverses the turns about x and y.
pub fn rotation(q: Quat) -> Quat {
    Quat::from_xyzw(-q.x, -q.y, q.z, q.w)
}

/// `Quaternion.LookRotation`: turns something so that it looks along a direction with its head
/// up. Straight up or down there is no such thing as up any more, and Unity turns the shortest
/// way.
pub fn look_along(direction: Vec3) -> Quat {
    let direction = direction.normalize_or(Vec3::NEG_Z);
    let right = direction.cross(Vec3::Y);
    if right.length_squared() < 1e-6 {
        return Quat::from_rotation_arc(Vec3::NEG_Z, direction);
    }
    let right = right.normalize();
    Quat::from_mat3(&Mat3::from_cols(right, right.cross(direction), -direction))
}

/// `FpsLook` degrees to the camera angles in a packet. Unity turns right and looks down with
/// growing angles, `FpsLook` turns left and looks up. The game sends `eulerAngles.y`, which
/// Unity keeps in `0..360`, and the pitch around zero.
pub fn look_to_packet(yaw: f32, pitch: f32) -> (f32, f32) {
    let turned = (-yaw).rem_euclid(360.0);
    // A tiny negative angle rounds up to 360 itself.
    (if turned >= 360.0 { 0.0 } else { turned }, -pitch)
}

/// Camera angles in a packet to `FpsLook` degrees.
pub fn look_from_packet(yaw: f32, pitch: f32) -> (f32, f32) {
    (-yaw, -pitch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::EulerRot;

    /// Unity's view direction for `Quaternion.Euler(pitch, yaw, 0)`.
    fn unity_forward(yaw: f32, pitch: f32) -> Vec3 {
        let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
        Vec3::new(
            yaw.sin() * pitch.cos(),
            -pitch.sin(),
            yaw.cos() * pitch.cos(),
        )
    }

    fn bevy_forward(yaw: f32, pitch: f32) -> Vec3 {
        Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0) * Vec3::NEG_Z
    }

    #[test]
    fn a_player_looks_at_the_same_point_in_both_engines() {
        for yaw in [-400.0, -90.0, -30.0, 0.0, 45.0, 179.0, 300.0] {
            for pitch in [-89.0, -20.0, 0.0, 35.0, 89.0] {
                let (unity_yaw, unity_pitch) = look_to_packet(yaw, pitch);
                assert!((0.0..360.0).contains(&unity_yaw), "{unity_yaw}");
                let expected = bevy_forward(yaw, pitch);
                let sent = vector(unity_forward(unity_yaw, unity_pitch));
                assert!(sent.distance(expected) < 1e-4, "{yaw} {pitch}: {sent}");
                let (back_yaw, back_pitch) = look_from_packet(unity_yaw, unity_pitch);
                let returned = bevy_forward(back_yaw, back_pitch);
                assert!(returned.distance(expected) < 1e-4, "{yaw} {pitch}");
            }
        }
    }

    #[test]
    fn a_turned_object_points_the_same_way() {
        let unity = Quat::from_euler(EulerRot::YXZ, 0.7, -0.3, 1.1);
        for point in [Vec3::X, Vec3::Y, Vec3::Z] {
            let expected = vector(unity * point);
            let converted = rotation(unity) * vector(point);
            assert!(converted.distance(expected) < 1e-5);
        }
    }

    #[test]
    fn things_look_along_a_direction_with_their_head_up() {
        for direction in [Vec3::X, Vec3::new(0.3, -0.4, 2.0), Vec3::NEG_Z] {
            let turned = look_along(direction);
            let ahead = turned * Vec3::NEG_Z;
            assert!(ahead.distance(direction.normalize()) < 1e-5, "{ahead}");
            assert!((turned * Vec3::X).y.abs() < 1e-5);
            assert!((turned * Vec3::Y).y > 0.0);
        }
        // Unity: `LookRotation(up)` leaves the right side where it is.
        let up = look_along(Vec3::Y);
        assert!((up * Vec3::NEG_Z).distance(Vec3::Y) < 1e-5);
        assert!((up * Vec3::X).distance(Vec3::X) < 1e-5);
    }

    #[test]
    fn a_tiny_left_turn_stays_below_a_full_circle() {
        assert_eq!(look_to_packet(1e-9, 0.0).0, 0.0);
    }
}
