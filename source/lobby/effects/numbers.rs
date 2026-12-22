//! The damage of this player's own hits: a number jumps up from where each of them struck
//! (`CombatUtility.DamageNumbers` `0x11BE1F0`). It is the damage that this player has reported,
//! whatever the host makes of it.

use super::sounds::OfScene;
use crate::{
    lobby::is_online,
    ui::{
        caption::{Caption, Face, Opacity},
        writing::{Writing, WritingSystems},
    },
};
use bevy::prelude::*;
use fps_controller::{
    controller::{FpsCamera, MovementEvents},
    net::items::SNOWBALL,
    online::combat::{CombatCue, OWN_HAND},
};

/// Letters of 36 units in an object with the scale 0.6246, on a canvas with the scale 0.01816.
const SIZE: f32 = 0.408;
/// `DamageNumbers.Start` `0xD38700`: metres from the hit to the place where the number goes: up,
/// to the shooter, and at most to each side.
const UP: f32 = 1.5;
const CLOSER: f32 = 0.4;
const ASIDE: f32 = 0.5;
/// `DamageNumbers.Update` `0xD3A330`: times a second that it makes the rest of its way.
const HASTE: f32 = 12.0;
/// Seconds until it begins to fade, and until it is gone after that (`StartFade` `0xD389B0`).
const SHOWN: f32 = 0.5;
const FADING: f32 = 0.75;

#[derive(Component)]
struct Number {
    goal: Vec3,
    age: f32,
}

fn goal(place: Vec3, shooter: Vec3, aside: f32) -> Vec3 {
    let way = (shooter - place).normalize_or_zero();
    place + Vec3::Y * UP + way * CLOSER + way.cross(Vec3::Y) * aside
}

fn show(
    mut commands: Commands,
    mut cues: MessageReader<CombatCue>,
    cameras: Query<&Transform, With<FpsCamera>>,
) {
    for cue in cues.read() {
        let CombatCue::Hurt {
            item,
            place,
            damage,
        } = *cue
        else {
            continue;
        };
        // The shooter is the weapon in the hand, and for a snowball the ball itself. So the
        // number of a snowball goes straight up.
        let shooter = match cameras.iter().next() {
            Some(camera) if item != SNOWBALL => camera.transform_point(OWN_HAND),
            _ => place,
        };
        let aside = ASIDE * (2.0 * fastrand::f32() - 1.0);
        let caption = Caption::new(damage.to_string(), SIZE, Color::WHITE);
        commands.spawn((
            Number {
                goal: goal(place, shooter, aside),
                age: 0.0,
            },
            Writing::new(caption.face(Face::Digits)),
            Transform::from_translation(place),
            OfScene,
        ));
    }
}

type Numbers<'a> = (Entity, &'a mut Number, &'a mut Transform, &'a mut Opacity);

fn rise(
    mut commands: Commands,
    time: Res<Time>,
    cameras: Query<&Transform, (With<FpsCamera>, Without<Number>)>,
    mut numbers: Query<Numbers>,
) {
    let seconds = time.delta_secs();
    for (entity, mut number, mut transform, mut opacity) in &mut numbers {
        number.age += seconds;
        let faded = (number.age - SHOWN).max(0.0) / FADING;
        if faded >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        opacity.set_if_neq(Opacity(1.0 - faded));
        let share = (HASTE * seconds).min(1.0);
        transform.translation = transform.translation.lerp(number.goal, share);
        // It turns to the camera on all axes (`LookAtPlayer.Update` `0x10D6490`).
        if let Some(camera) = cameras.iter().next() {
            let away = transform.translation - camera.translation;
            transform.look_to(away, Vec3::Y);
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(
        PostUpdate,
        (show, rise)
            .chain()
            .after(MovementEvents)
            .before(WritingSystems)
            .run_if(is_online),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_go_up_and_to_the_shooter() {
        let place = Vec3::new(3.0, 1.0, 5.0);
        let shooter = place + Vec3::X * 8.0;
        assert_eq!(goal(place, shooter, 0.0), Vec3::new(3.4, 2.5, 5.0));
        assert_eq!(goal(place, shooter, 0.5), Vec3::new(3.4, 2.5, 5.5));
        assert_eq!(goal(place, place, 0.5), Vec3::new(3.0, 2.5, 5.0));
    }

    #[test]
    fn a_number_is_there_for_more_than_a_second() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .add_message::<CombatCue>()
            .add_systems(Update, (show, rise).chain());
        app.world_mut().write_message(CombatCue::Hurt {
            item: SNOWBALL,
            place: Vec3::ZERO,
            damage: 21,
        });
        let mut look = |seconds: f32| {
            for _ in 0..(seconds * 100.0).round() as u32 {
                let mut time = app.world_mut().resource_mut::<Time>();
                time.advance_by(std::time::Duration::from_millis(10));
                app.update();
            }
            let world = app.world_mut();
            let mut numbers = world.query_filtered::<(&Transform, &Opacity), With<Number>>();
            let number = numbers.iter(world).next();
            number.map(|(place, opacity)| (place.translation.y, opacity.0))
        };
        let (height, opacity) = look(0.4).unwrap();
        assert!((1.45..1.5).contains(&height) && opacity == 1.0);
        let (_, opacity) = look(0.48).unwrap();
        assert!((0.45..0.55).contains(&opacity), "{opacity}");
        assert!(look(0.35).is_some());
        assert!(look(0.05).is_none());
    }
}
