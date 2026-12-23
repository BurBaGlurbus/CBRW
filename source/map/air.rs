//! What always drifts through the air of a map: snow, wind, and the dust beside the train.
//!
//! `importers/map_air.py` writes the particle systems, and `effect/particles` runs them. Snow and
//! wind stay in the world, but come from boxes of 75 to 170 metres that follow the camera. The
//! snow of the Main Menu (`ui/snow.rs`) stands still.

use super::paint::{Look, Paint, Paints, Surface, Textures};
use crate::effect::particles::{
    Cloud, Flow, Stage,
    data::{Effect, System},
};
use bevy::prelude::*;
use fps_controller::settings::ManagedGraphicsCamera;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize, Clone)]
struct SourceData {
    /// Where it is, seen from the camera, if it follows that.
    follows: Option<Vec3>,
    system: System,
}

/// The section `air` of a map.
#[derive(Deserialize, Clone, Default)]
pub struct AirData {
    materials: Vec<Paint>,
    systems: Vec<SourceData>,
}

/// The same with materials that only have to be put into the world.
pub struct Air {
    looks: Vec<Look>,
    systems: Vec<SourceData>,
}

/// Follows the camera (`FollowPlayerCamera.Update` `0x17F8DA0`). It is this far from it, along
/// the axes of the world.
#[derive(Component, Debug)]
struct Follower(Vec3);

impl AirData {
    pub fn prepare(self, textures: &mut Textures) -> Air {
        let looks = self.materials.iter();
        Air {
            looks: looks.map(|paint| Look::new(paint, textures)).collect(),
            systems: self.systems,
        }
    }
}

impl Air {
    /// Starts everything, marked as a part of the scene that it goes away with.
    pub fn spawn(
        self,
        scene: impl Bundle + Copy,
        commands: &mut Commands,
        meshes: &Assets<Mesh>,
        images: &[Handle<Image>],
        paints: &mut Paints,
    ) {
        let looks = self.looks.into_iter();
        let surfaces: Vec<Surface> = looks
            .map(|look| Surface {
                cover: look.cover(),
                coat: look.add(images, paints),
            })
            .collect();
        for source in self.systems {
            let effect = Effect {
                turn: Quat::IDENTITY,
                seconds: None,
                systems: vec![Arc::new(source.system)],
                trails: Vec::new(),
            };
            let mut root = commands.spawn(scene);
            if let Some(offset) = source.follows {
                root.insert(Follower(offset));
            }
            let root = root.id();
            let mut stage = Stage {
                commands,
                meshes,
                surfaces: &surfaces,
                coat: None,
            };
            stage.begin(&effect, root);
        }
    }
}

fn follow(
    eyes: Query<(&Camera, &GlobalTransform), With<ManagedGraphicsCamera>>,
    followers: Query<(&Follower, &Children)>,
    mut clouds: Query<&mut Cloud>,
) {
    let Some((_, eye)) = eyes.iter().find(|(camera, _)| camera.is_active) else {
        return;
    };
    for (Follower(offset), children) in &followers {
        for &child in children {
            if let Ok(mut cloud) = clouds.get_mut(child) {
                cloud.move_to(eye.translation() + offset);
            }
        }
    }
}

pub fn install(app: &mut App) {
    let when = follow.after(TransformSystems::Propagate).before(Flow);
    app.add_systems(PostUpdate, when);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::particles::data::{
        Value,
        tests::{plain, staying},
    };

    fn camera(app: &mut App, place: Vec3, is_active: bool) -> Entity {
        let camera = Camera {
            is_active,
            ..default()
        };
        let settings = ManagedGraphicsCamera { apply_fov: false };
        let place = GlobalTransform::from_translation(place);
        app.world_mut().spawn((camera, place, settings)).id()
    }

    /// New snow falls around whoever looks, and what is there already stays behind.
    #[test]
    fn the_emitter_follows_the_camera_that_is_on() {
        let mut app = App::new();
        app.add_systems(Update, follow);
        camera(&mut app, Vec3::X * 900.0, false);
        let eye = camera(&mut app, Vec3::new(5.0, 2.0, 1.0), true);
        let mut snow = plain();
        snow.rate = Value::always(100.0);
        snow.bursts.clear();
        snow.loops = true;
        let snow = Cloud::new(Arc::new(staying(
            snow,
            Transform::from_xyz(-40.0, 0.0, 0.0),
        )));
        let root = app.world_mut().spawn(Follower(Vec3::Y * 10.0)).id();
        let snow = app.world_mut().spawn((snow, ChildOf(root))).id();

        let places = |app: &mut App| -> Vec<Vec3> {
            app.update();
            let mut snow = app.world_mut().get_mut::<Cloud>(snow).unwrap();
            snow.run(0.1, Vec3::ZERO, &|_, _, _| None);
            snow.particles.iter().map(|flake| flake.place).collect()
        };
        let first = places(&mut app);
        assert!((9..=10).contains(&first.len()), "{first:?}");
        assert!(
            first
                .iter()
                .all(|&place| place == Vec3::new(5.0, 12.0, 1.0))
        );

        let mut place = app.world_mut().get_mut::<GlobalTransform>(eye).unwrap();
        *place = GlobalTransform::from_xyz(0.0, 0.0, -80.0);
        let second = places(&mut app);
        let (old, new) = second.split_at(first.len());
        assert_eq!(old, first);
        assert!(
            !new.is_empty()
                && new
                    .iter()
                    .all(|&place| place == Vec3::new(0.0, 10.0, -80.0))
        );
    }
}
