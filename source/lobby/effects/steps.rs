//! The steps of the other players. Nobody sends them: a foot makes one whenever it touches
//! something new (`FootstepOnTouch.OnTriggerEnter` `0x1703C70`).

use super::sounds::{STEP, Speaker};
use crate::{
    effect::MovementBank,
    lobby::{figures::Doll, is_online},
    sound::placed::Spot,
};
use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::{
    controller::{FpsCamera, Ladder, MAP_BIT, OBJECTS, WHAT_IS_GROUND, Water},
    online::{Online, others::OtherPlayerModel},
};

/// The radius of the ball on a toe that feels the ground, in metres. [SA2 #699, #700]
const SOLE: f32 = 0.166;
/// Nobody makes steps farther from the camera than so many metres, in a crowd even less.
const FAR: f32 = 20.0;
const FAR_IN_A_CROWD: f32 = 10.0;
const CROWD: usize = 20;
/// `FootStep.Start` `0x14E02A0`: without ground at most so many metres below it is silent. The
/// ground can have the tag "Grass" and then sounds different, but no map has such ground.
const NEAR_THE_GROUND: f32 = 5.0;

/// What each foot touches.
#[derive(Component, Default)]
struct Touches([Vec<Entity>; 2]);

fn feel(mut commands: Commands, dolls: Query<Entity, Added<Doll>>) {
    for doll in &dolls {
        commands.entity(doll).insert(Touches::default());
    }
}

type Walker<'a> = (&'a OtherPlayerModel, &'a ChildOf, &'a Doll, &'a mut Touches);

/// Areas without a surface.
type Airy = Or<(With<Sensor>, With<Water>, With<Ladder>)>;

fn step(
    mut commands: Commands,
    (online, bank): (Res<Online>, Option<Res<MovementBank>>),
    mut speaker: Speaker,
    space: SpatialQuery,
    airy: Query<(), Airy>,
    cameras: Query<&GlobalTransform, With<FpsCamera>>,
    mut walkers: Query<Walker>,
) {
    let (Some(round), Some(bank)) = (online.round(), bank) else {
        return;
    };
    let Some(camera) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let far = hearing(round.alive());
    let sole = Collider::sphere(SOLE);
    let ground = SpatialQueryFilter::from_mask(MAP_BIT | OBJECTS.memberships.0);
    for (id, above, doll, mut touches) in &mut walkers {
        let is_alive = round.player(id.0).is_some_and(|player| player.alive);
        let Some(feet) = doll.feet.filter(|_| is_alive) else {
            continue;
        };
        let own_body = SpatialQueryFilter::from_excluded_entities([above.parent()]);
        let filter = own_body.with_mask(WHAT_IS_GROUND);
        for (foot, before) in feet.into_iter().zip(&mut touches.0) {
            let mut now = space.shape_intersections(&sole, foot, Quat::IDENTITY, &filter);
            now.retain(|&thing| !airy.contains(thing));
            let steps = feel_new(before, now);
            if foot.distance(camera) > far {
                continue;
            }
            for _ in 0..steps {
                debug!("step of {} at {foot}", id.0);
                bank.puff(&mut commands, foot);
                let below = space.cast_ray(foot, Dir3::NEG_Y, NEAR_THE_GROUND, true, &ground);
                if let (Some(_), Some(clip)) = (below, fastrand::choice(bank.steps())) {
                    speaker.play_clip(clip, STEP, Spot::At(foot));
                }
            }
        }
    }
}

/// Metres from the camera to the farthest steps, with so many living players.
fn hearing(alive: usize) -> f32 {
    if alive < CROWD { FAR } else { FAR_IN_A_CROWD }
}

/// How many things a foot touches that it did not touch before.
fn feel_new(before: &mut Vec<Entity>, now: Vec<Entity>) -> usize {
    let new = now.iter().filter(|thing| !before.contains(thing)).count();
    *before = now;
    new
}

pub fn install(app: &mut App) {
    app.add_systems(FixedUpdate, (feel, step).chain().run_if(is_online));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foot_steps_when_it_touches_something_new() {
        let mut world = World::new();
        let [floor, stair] = [(); 2].map(|()| world.spawn_empty().id());
        let mut foot = Vec::new();
        let mut steps = |things: &[Entity]| feel_new(&mut foot, things.to_vec());
        assert_eq!(steps(&[floor]), 1);
        assert_eq!(steps(&[floor]), 0);
        assert_eq!(steps(&[stair, floor]), 1);
        assert_eq!(steps(&[]), 0);
        assert_eq!(steps(&[floor, stair]), 2);
    }

    #[test]
    fn a_crowd_is_heard_less_far() {
        assert_eq!([19, 20].map(hearing), [20.0, 10.0]);
    }
}
