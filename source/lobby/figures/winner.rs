//! The winner of a game, who only stands there at first and then dances, with the name
//! swinging over the head ("OnlinePlayer" of `level55` with the animator "EndPlayer").

use super::{
    human::Pose,
    models::{Joint, Models, Puppet, Workshop},
    moves::{Clip, Motion},
    names::{ABOVE, SIZE, WIDTH},
    skeleton::Skeleton,
    wardrobe::{Clothes, Dyes},
};
use crate::ui::{
    caption::Caption,
    writing::{Writing, WritingSystems},
};
use bevy::prelude::*;
use fps_controller::net::outfit::Worn;
use std::f32::consts::PI;

/// Seconds in which the dance takes over.
const CHANGE: f32 = 0.25;
/// The canvas "NameUI", seen from the bone "Head". It looks to the front of the figure.
const CANVAS: Vec3 = Vec3::new(0.0, 3.1475, -0.0471);

/// A figure that nobody controls. It looks along the -z axis of its entity.
#[derive(Component)]
pub struct Dancer {
    puppet: Puppet,
    clothes: Clothes,
    name: Option<Entity>,
    seconds: f32,
    /// For how many seconds it has been dancing.
    dance: Option<f32>,
}

impl Dancer {
    /// `outfit` is what this player is known to wear.
    pub fn new(
        models: &Models,
        commands: &mut Commands,
        dyes: &mut Dyes,
        on: Entity,
        name: Option<&str>,
        outfit: Option<&[Worn]>,
    ) -> Self {
        let puppet = models.build(&models.player, commands, on);
        let clothes = Clothes::new(models, &puppet, commands);
        let name = name.map(|name| {
            let name = Writing::new(Caption::new(name, SIZE, Color::WHITE).cut(WIDTH));
            commands.spawn((Joint, name, ChildOf(on))).id()
        });
        let mut dancer = Self {
            puppet,
            clothes,
            name,
            seconds: 0.0,
            dance: None,
        };
        if let Some(outfit) = outfit {
            dancer.change(outfit, models, commands, dyes);
        }
        dancer
    }

    /// Puts other clothes on.
    pub fn change(
        &mut self,
        outfit: &[Worn],
        models: &Models,
        commands: &mut Commands,
        dyes: &mut Dyes,
    ) {
        self.clothes
            .change(outfit, models, &self.puppet, commands, dyes);
    }

    pub fn start(&mut self) {
        self.dance = Some(0.0);
    }

    /// Stands as in the first moment again.
    pub fn begin_again(&mut self) {
        (self.seconds, self.dance) = (0.0, None);
    }

    /// The entities of all nodes of the figure.
    #[cfg(test)]
    pub fn joints(&self) -> &[Entity] {
        &self.puppet.nodes
    }

    fn step(&mut self, seconds: f32) {
        self.seconds += seconds;
        if let Some(dance) = &mut self.dance {
            *dance += seconds;
        }
    }

    fn pose(&self, motions: &[Motion]) -> Pose {
        let pose = |clip: Clip, seconds: f32| {
            let motion = &motions[clip as usize];
            motion.at(seconds / motion.seconds)
        };
        let idle = pose(Clip::Idle, self.seconds);
        let Some(seconds) = self.dance else {
            return idle;
        };
        let share = (seconds / CHANGE).min(1.0);
        Pose::mix([(1.0 - share, idle), (share, pose(Clip::Dance, seconds))])
    }
}

fn dance(
    time: Res<Time>,
    workshop: Res<Workshop>,
    mut dancers: Query<&mut Dancer>,
    mut joints: Query<&mut Transform, With<Joint>>,
) {
    let Some(player) = workshop.models().map(|models| &models.player) else {
        return;
    };
    let (Some(avatar), Some(head)) = (&player.avatar, player.node("Head")) else {
        return;
    };
    for mut dancer in &mut dancers {
        dancer.step(time.delta_secs());
        let mut skeleton = Skeleton::new(player);
        skeleton.stand(avatar, &dancer.pose(&player.motions));
        dancer.clothes.fit.lift(player, &mut skeleton.places);
        for (&node, place) in dancer.puppet.nodes.iter().zip(&skeleton.places) {
            if let Ok(mut transform) = joints.get_mut(node) {
                *transform = *place;
            }
        }
        let name = dancer.name.and_then(|name| joints.get_mut(name).ok());
        if let Some(mut transform) = name {
            let head = skeleton.whole(head);
            let turn = head.rotation * Quat::from_rotation_y(PI);
            let place = head.transform_point(CANVAS) + turn * Vec3::Y * ABOVE;
            *transform = Transform::from_translation(place).with_rotation(turn);
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(
        PostUpdate,
        dance
            .before(WritingSystems)
            .before(TransformSystems::Propagate),
    );
}

#[cfg(test)]
mod tests {
    use super::{super::models::read_player, *};

    #[test]
    #[ignore = "reads the original's files"]
    fn the_name_is_over_the_head_and_reads_from_the_front() {
        let player = read_player();
        let avatar = player.avatar.as_ref().unwrap();
        let head = player.node("Head").unwrap();
        let mut skeleton = Skeleton::new(&player);
        skeleton.stand(avatar, &player.motions[Clip::Idle as usize].poses[0]);
        let head = skeleton.whole(head);
        let front = head.rotation * Quat::from_rotation_y(PI) * Vec3::Z;
        assert!(front.angle_between(Vec3::NEG_Z) < 0.35, "{front}");
        let place = head.transform_point(CANVAS);
        assert!((2.2..2.7).contains(&place.y), "{place}");
    }
}
