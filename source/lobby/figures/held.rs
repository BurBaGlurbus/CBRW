//! What another player has in the hands (`ItemHandle`).

use super::{
    ItemModel,
    arms::Arm,
    models::{Joint, Models},
    skeleton::Skeleton,
};
use bevy::prelude::*;
use fps_controller::net::convert::rotation;

/// "ItemOrbit" of the prefab "OnlinePlayer" turns with the view about this point.
const ORBIT: Vec3 = Vec3::new(0.0, 0.818, 0.0);
/// "ItemParent": where the item is in the orbit, and its turn in Unity's axes.
const PLACE: Vec3 = Vec3::new(0.351, -0.018, -0.278);
const TURN: Quat = Quat::from_xyzw(-0.006_872, -0.034_838, 0.000_24, 0.999_369);
/// A new item starts so many metres lower and comes up at this rate.
const LOWERED: f32 = 0.5;
const RAISING: f32 = 15.0;
/// The arms belong to the motion for so many seconds after a swing (`DisableIK` `0x1598E60`).
const SWINGING: f32 = 1.0;

/// The item of one player.
#[derive(Debug)]
pub struct Hold {
    right: Option<Arm>,
    left: Option<Arm>,
    /// The bone that carries the item during a swing.
    hand: Option<usize>,
    item: Option<usize>,
    /// Shows the item. It hangs on the figure.
    shown: Option<Entity>,
    lowered: f32,
    /// Seconds that are left of a swing.
    swing: f32,
    /// The item as the figure sees it, and as the hand saw it before the swing.
    place: Transform,
    in_hand: Transform,
}

impl Hold {
    pub fn new(models: &Models) -> Self {
        Self {
            right: Arm::of(&models.player, 'R'),
            left: Arm::of(&models.player, 'L'),
            hand: models.player.node("Hand.R"),
            item: None,
            shown: None,
            lowered: 0.0,
            swing: 0.0,
            place: Transform::IDENTITY,
            in_hand: Transform::IDENTITY,
        }
    }

    /// `EquipItem` `0x1598FA0`.
    fn equip(&mut self, item: Option<usize>, models: &Models, commands: &mut Commands, on: Entity) {
        if let Some(shown) = self.shown.take() {
            commands.entity(shown).despawn();
        }
        self.item = item;
        self.lowered = LOWERED;
        self.swing = 0.0;
        if let Some(item) = item {
            // Seen as soon as it has a place.
            let shown = commands
                .spawn((
                    Joint,
                    ItemModel(item as i32),
                    Visibility::Hidden,
                    ChildOf(on),
                ))
                .id();
            models.hang(&models.items[item].parts, commands, shown);
            self.shown = Some(shown);
        }
    }

    /// Shows what the player has chosen, if it is something new.
    pub fn follow(
        &mut self,
        item: Option<i32>,
        models: &Models,
        commands: &mut Commands,
        on: Entity,
    ) {
        let item = item.and_then(|item| usize::try_from(item).ok());
        let item = item.filter(|&item| item < models.items.len());
        if item != self.item {
            self.equip(item, models, commands, on);
        }
    }

    /// The arm of the motion takes the item along.
    pub fn swing(&mut self) {
        self.swing = SWINGING;
    }

    /// Puts the item and the arms in their places. `pitch` is the view of the player in
    /// degrees downwards.
    pub fn step(&mut self, seconds: f32, pitch: f32, models: &Models, skeleton: &mut Skeleton) {
        self.lowered -= self.lowered * (RAISING * seconds).min(1.0);
        self.swing = (self.swing - seconds).max(0.0);
        let Some(item) = self.item.map(|item| &models.items[item]) else {
            return;
        };
        if self.swing > 0.0 {
            self.place = self.hand(skeleton) * self.in_hand;
            return;
        }
        let orbit = Transform::from_translation(ORBIT)
            .with_rotation(rotation(Quat::from_rotation_x(pitch.to_radians())));
        let parent = Transform::from_translation(PLACE - Vec3::Y * self.lowered)
            .with_rotation(rotation(TURN.normalize()));
        let own = Transform::from_translation(item.others_offset).with_rotation(item.turn);
        self.place = orbit * parent * own;
        for (arm, grip) in [(&self.right, item.right_grip), (&self.left, item.left_grip)] {
            if let (Some(arm), Some(grip)) = (arm, grip) {
                arm.reach(skeleton, self.place.transform_point(grip));
            }
        }
        let hand = self.hand(skeleton);
        let back = hand.rotation.inverse();
        self.in_hand =
            Transform::from_translation(back * (self.place.translation - hand.translation))
                .with_rotation(back * self.place.rotation);
    }

    /// The bone that carries the item, without its size.
    fn hand(&self, skeleton: &Skeleton) -> Transform {
        self.hand
            .map_or(Transform::IDENTITY, |hand| skeleton.whole(hand))
            .with_scale(Vec3::ONE)
    }

    /// The entity of the item and where it belongs.
    pub fn shown(&self) -> Option<(Entity, Transform)> {
        Some((self.shown?, self.place))
    }
}
