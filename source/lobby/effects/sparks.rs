//! Starts the particle effects of the original where something happens.

use super::sounds::OfScene;
use crate::{
    lobby::{
        figures::{CarryItem, Fx, PoseDolls, Workshop},
        is_online,
    },
    map::paint::Coat,
    sound::placed::Spot,
};
use bevy::{ecs::system::SystemParam, prelude::*};
use fps_controller::net::convert::look_along;

/// Metres per second of a bullet, and the seconds that its light burns after it has arrived
/// (`BulletPrefab.SetBullet` `0x100D6F0`).
const BULLET_SPEED: f32 = 500.0;
const AFTERGLOW: f32 = 0.01;

/// An effect goes with a point of a thing, but does not turn with it (`FollowTarget`).
#[derive(Component)]
struct Follows {
    thing: Entity,
    point: Vec3,
}

/// The light of a bullet, which is its first system, goes out after so many seconds. Its smoke
/// stays (`BulletPrefab.StopBullet` `0x1010C60`).
#[derive(Component)]
struct GoesOut(f32);

#[derive(SystemParam)]
pub struct Sparks<'w, 's> {
    commands: Commands<'w, 's>,
    workshop: Res<'w, Workshop>,
    meshes: Res<'w, Assets<Mesh>>,
}

impl Sparks<'_, '_> {
    /// Starts an effect somewhere, turned as in the original's files.
    pub fn play(&mut self, fx: Fx, spot: Spot) -> Option<EntityCommands<'_>> {
        let turn = self.workshop.models()?.effect(fx)?.turn;
        self.play_turned(fx, spot, turn)
    }

    /// Starts an effect that somebody else turns.
    pub fn play_turned(&mut self, fx: Fx, spot: Spot, turn: Quat) -> Option<EntityCommands<'_>> {
        self.play_made_of(fx, spot, turn, None)
    }

    /// Starts an effect whose particles may be made of something else than usual.
    pub fn play_made_of(
        &mut self,
        fx: Fx,
        spot: Spot,
        turn: Quat,
        coat: Option<&Coat>,
    ) -> Option<EntityCommands<'_>> {
        let models = self.workshop.models()?;
        let effect = models.effect(fx)?;
        let (place, thing) = match spot {
            Spot::At(place) => (place, None),
            Spot::With(thing, offset) => (offset, Some(thing)),
        };
        let place = Transform::from_translation(place).with_rotation(turn);
        let mut root = self.commands.spawn((place, OfScene));
        if let Some(thing) = thing {
            root.insert(ChildOf(thing));
        }
        let root = root.id();
        let mut stage = models.stage(&mut self.commands, &self.meshes);
        stage.coat = coat;
        stage.begin(effect, root);
        Some(self.commands.entity(root))
    }

    /// Starts an effect at a point of a thing, now at `place`, that keeps its own turn.
    pub fn play_beside(&mut self, fx: Fx, thing: Entity, point: Vec3, place: Transform) {
        let spot = Spot::At(place.translation);
        if let Some(mut root) = self.play_turned(fx, spot, place.rotation) {
            root.insert(Follows { thing, point });
        }
    }

    /// Lets a bullet fly.
    pub fn shoot(&mut self, fx: Fx, from: Vec3, to: Vec3) {
        let Ok((way, length)) = Dir3::new_and_length(to - from) else {
            return;
        };
        if let Some(mut root) = self.play_turned(fx, Spot::At(from), look_along(*way)) {
            root.insert(GoesOut(length / BULLET_SPEED + AFTERGLOW));
        }
    }

    /// Lets something that flies draw a line. It runs out behind the thing when that is gone,
    /// or ends with it.
    pub fn trail(&mut self, fx: Fx, thing: Entity, place: Vec3, runs_out: bool) {
        let Some(models) = self.workshop.models() else {
            return;
        };
        if let Some(effect) = models.effect(fx) {
            let mut stage = models.stage(&mut self.commands, &self.meshes);
            stage.trail(effect, thing, place, runs_out);
        }
    }
}

fn go_out(
    mut commands: Commands,
    time: Res<Time>,
    mut bullets: Query<(Entity, &mut GoesOut, &Children)>,
) {
    for (entity, mut bullet, systems) in &mut bullets {
        bullet.0 -= time.delta_secs();
        if bullet.0 <= 0.0 {
            commands.entity(entity).remove::<GoesOut>();
            if let Some(&light) = systems.first() {
                commands.entity(light).despawn();
            }
        }
    }
}

fn follow(
    effects: Query<(Entity, &Follows)>,
    mut places: ParamSet<(TransformHelper, Query<&mut Transform>)>,
) {
    for (entity, follows) in &effects {
        // Without the thing it stays where it is.
        let Ok(thing) = places.p0().compute_global_transform(follows.thing) else {
            continue;
        };
        if let Ok(mut place) = places.p1().get_mut(entity) {
            place.translation = thing.transform_point(follows.point);
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, go_out.run_if(is_online))
        .add_systems(
            PostUpdate,
            follow
                .run_if(is_online)
                .after(CarryItem)
                .after(PoseDolls)
                .before(TransformSystems::Propagate),
        );
}
