//! Starts the particle effects of the original where something happens.

use super::sounds::OfScene;
use crate::{
    lobby::figures::{Fx, Workshop},
    sound::placed::Spot,
};
use bevy::{ecs::system::SystemParam, prelude::*};

#[derive(SystemParam)]
pub struct Sparks<'w, 's> {
    commands: Commands<'w, 's>,
    workshop: Res<'w, Workshop>,
    meshes: Res<'w, Assets<Mesh>>,
}

impl Sparks<'_, '_> {
    /// Starts an effect somewhere, turned as in the original's files.
    pub fn play(&mut self, fx: Fx, spot: Spot) -> Option<Entity> {
        let turn = self.workshop.models()?.effect(fx)?.turn;
        self.play_turned(fx, spot, turn)
    }

    /// Starts an effect that somebody else turns.
    pub fn play_turned(&mut self, fx: Fx, spot: Spot, turn: Quat) -> Option<Entity> {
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
        stage.begin(effect, root);
        Some(root)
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
