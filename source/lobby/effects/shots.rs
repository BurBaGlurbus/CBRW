//! What is seen of shots, blows and snowballs: flashes, bullets, what breaks out of the walls,
//! and the marks that stay there.

use super::{sounds::OfScene, sparks::Sparks};
use crate::{
    AppMode,
    lobby::{
        figures::{CarryItem, Fx, ItemModel, Models, Workshop},
        is_online,
    },
    map::scene::Walls,
    sound::placed::Spot,
};
use bevy::{ecs::system::SystemParam, light::NotShadowCaster, prelude::*};
use fps_controller::{
    controller::{FpsCamera, MovementEvents},
    net::{
        convert::look_along,
        items::{REVOLVER, Slot, item},
        packet::PlayerId,
    },
    online::{Online, combat::CombatCue, level::MadeOf, others::OtherPlayerModel},
};
use std::f32::consts::PI;

/// `Decals..ctor` `0x117CE40`: a map never has more marks. Then the oldest one moves.
const MOST_MARKS: usize = 50;
/// Metres between a mark and its wall (`Decals.UpdateDecal` `0x117CB60`).
const GAP: f32 = 0.001;

/// What a weapon leaves on a wall. The prefabs with the script `BulletHit` say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Bullet,
    Paint,
    Cut,
}

impl Mark {
    fn of(number: i32) -> Option<Self> {
        Some(match item(number)?.slot {
            Slot::Melee => Self::Cut,
            // It shoots with paint.
            _ if number == REVOLVER => Self::Paint,
            Slot::Primary | Slot::Secondary => Self::Bullet,
            Slot::Throwable | Slot::Other => return None,
        })
    }

    /// Metres from side to side.
    fn size(self) -> f32 {
        match self {
            Self::Paint => 0.6,
            Self::Bullet | Self::Cut => 0.2,
        }
    }

    /// What flies out of the wall.
    fn pieces(self) -> Fx {
        match self {
            Self::Cut => Fx::MeleeHit,
            Self::Bullet | Self::Paint => Fx::BulletHit,
        }
    }

    /// `ItemMelee` `0x141EB50` calls `BulletHit.SetHit` twice.
    fn times(self) -> usize {
        if self == Self::Cut { 2 } else { 1 }
    }
}

/// The marks of a map with their sizes, and which one the next hit takes.
#[derive(Resource, Default)]
struct Marks {
    slots: Vec<(Entity, f32)>,
    next: usize,
}

impl Marks {
    /// The mark that a new one replaces, if there are enough. It keeps the size that it was
    /// made with (`Decals.AddDecal` `0x1174440`).
    fn oldest(&self) -> Option<(Entity, f32)> {
        self.slots.get(self.next).copied()
    }

    fn put(&mut self, mark: Entity, size: f32) {
        if let Some(slot) = self.slots.get_mut(self.next) {
            *slot = (mark, size);
        } else {
            self.slots.push((mark, size));
        }
        self.next = (self.next + 1) % MOST_MARKS;
    }
}

fn forget_marks(mut marks: ResMut<Marks>) {
    *marks = default();
}

/// The items in the hands of all players.
#[derive(SystemParam)]
struct Hands<'w, 's> {
    items: Query<'w, 's, (Entity, &'static ItemModel, &'static ChildOf)>,
    cameras: Query<'w, 's, (), With<FpsCamera>>,
    others: Query<'w, 's, &'static OtherPlayerModel>,
    places: TransformHelper<'w, 's>,
}

impl Hands<'_, '_> {
    /// An item in somebody's hand, where bullets leave it, and that place in the world.
    fn muzzle(
        &self,
        player: PlayerId,
        me: PlayerId,
        number: i32,
        models: &Models,
    ) -> Option<(Entity, Vec3, Transform)> {
        let is_holding = |hand: Entity| {
            if player == me {
                self.cameras.contains(hand)
            } else {
                self.others.get(hand).is_ok_and(|other| other.0 == player)
            }
        };
        let mut items = self.items.iter();
        let (entity, ..) =
            items.find(|(_, item, hand)| item.0 == number && is_holding(hand.parent()))?;
        let tip = models.items.get(usize::try_from(number).ok()?)?.tip?;
        let place = self.places.compute_global_transform(entity).ok()?;
        // Guns lie along Unity's -z, and the object at the tip is turned round.
        let turn = place.rotation() * Quat::from_rotation_y(PI);
        let place = Transform::from_translation(place.transform_point(tip)).with_rotation(turn);
        Some((entity, tip, place))
    }
}

/// What can be hit.
#[derive(SystemParam)]
struct Ground<'w, 's> {
    walls: Res<'w, Walls>,
    looks: Query<'w, 's, &'static MadeOf>,
    marks: ResMut<'w, Marks>,
    shown: Query<'w, 's, (), With<Mesh3d>>,
}

impl Ground<'_, '_> {
    /// Leaves a mark on a wall. It goes away with the wall.
    fn mark(
        &mut self,
        commands: &mut Commands,
        models: &Models,
        kind: Mark,
        place: Transform,
        (wall, stands): (Entity, GlobalTransform),
    ) {
        let look = match kind {
            Mark::Bullet => models.decals.bullet,
            Mark::Paint => models.decals.paint,
            Mark::Cut => models.decals.cut,
        };
        let oldest = self.marks.oldest();
        let size = oldest.map_or(kind.size(), |(_, size)| size);
        let place = GlobalTransform::from(place.with_scale(Vec3::splat(size)));
        let place = (place.reparented_to(&stands), ChildOf(wall));
        // Colliders are seen by nobody, but something on them is.
        commands
            .entity(wall)
            .try_insert_if_new(Visibility::default());
        let again = oldest.filter(|(mark, _)| self.shown.contains(*mark));
        let mut mark = match again {
            Some((mark, _)) => commands.entity(mark),
            None => commands.spawn((Mesh3d(models.decal.clone()), NotShadowCaster, OfScene)),
        };
        mark.insert(place);
        models.surfaces()[look].coat.put_on(&mut mark);
        self.marks.put(mark.id(), size);
    }
}

fn show(
    mut commands: Commands,
    (online, workshop): (Res<Online>, Res<Workshop>),
    mut cues: MessageReader<CombatCue>,
    hands: Hands,
    mut ground: Ground,
    mut sparks: Sparks,
) {
    let Some(models) = workshop.models() else {
        return cues.clear();
    };
    for cue in cues.read() {
        match *cue {
            // `ItemGun.AllUse` `0x118B170`.
            CombatCue::Used { player, item, aim } => {
                let bullet = match Mark::of(item) {
                    Some(Mark::Bullet) => Fx::Bullet,
                    Some(Mark::Paint) => Fx::PaintBullet,
                    _ => continue,
                };
                let muzzle = hands.muzzle(player, online.me(), item, models);
                if let Some((gun, tip, place)) = muzzle {
                    sparks.play_beside(Fx::Muzzle, gun, tip, place);
                    sparks.shoot(bullet, place.translation, aim);
                }
            }
            // `BulletHit.SetHit` `0x173C8E0`.
            CombatCue::Struck {
                item,
                place,
                normal,
                wall,
                ..
            } => {
                let Some(kind) = Mark::of(item) else { continue };
                let turn = look_along(normal);
                for _ in 0..kind.times() {
                    let Some(wall) = wall else {
                        sparks.play_turned(Fx::PlayerHit, Spot::At(place), turn);
                        continue;
                    };
                    let look = ground.looks.get(wall).ok();
                    let coat = look.and_then(|&look| ground.walls.coat(look));
                    sparks.play_made_of(kind.pieces(), Spot::At(place), turn, coat);
                    if let Ok(stands) = hands.places.compute_global_transform(wall) {
                        let mark = Transform::from_translation(place + normal * GAP);
                        let mark = mark.with_rotation(turn);
                        ground.mark(&mut commands, models, kind, mark, (wall, stands));
                    }
                }
            }
            CombatCue::Thrown { ball, place, .. } => {
                sparks.trail(Fx::Snowball, ball, place, true);
            }
            // `ThrownSnowball.OnCollisionEnter` `0x172F680` does not turn it.
            CombatCue::Burst { place } => {
                sparks.play_turned(Fx::SnowballBurst, Spot::At(place), Quat::IDENTITY);
            }
            CombatCue::Punched
            | CombatCue::Empty
            | CombatCue::Hurt { .. }
            | CombatCue::PickedUp { .. } => {}
        }
    }
}

pub fn install(app: &mut App) {
    // The flash points where the gun was before the shot has kicked it.
    app.init_resource::<Marks>().add_systems(
        PostUpdate,
        show.run_if(is_online)
            .after(MovementEvents)
            .before(CarryItem),
    );
    for scene in [AppMode::Dorm, AppMode::Map] {
        app.add_systems(OnExit(scene), forget_marks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_mark_makes_room_and_keeps_its_size() {
        let mut world = World::new();
        let walls: Vec<Entity> = (0..MOST_MARKS).map(|_| world.spawn_empty().id()).collect();
        let mut marks = Marks::default();
        for (number, &mark) in walls.iter().enumerate() {
            assert_eq!(marks.oldest(), None);
            marks.put(mark, number as f32);
        }
        for (number, &mark) in walls.iter().enumerate().take(3) {
            let oldest = marks.oldest();
            assert_eq!(oldest, Some((mark, number as f32)));
            marks.put(mark, number as f32);
        }
        assert_eq!(marks.slots.len(), MOST_MARKS);
    }

    #[test]
    fn weapons_leave_the_marks_of_their_prefabs() {
        use fps_controller::net::items::{BAT, DOUBLE_BARREL, KATANA, PISTOL, RIFLE, SNOWBALL};
        for gun in [RIFLE, PISTOL, DOUBLE_BARREL] {
            assert_eq!(Mark::of(gun), Some(Mark::Bullet));
        }
        for blade in [BAT, KATANA] {
            assert_eq!(Mark::of(blade), Some(Mark::Cut));
        }
        assert_eq!(Mark::of(REVOLVER), Some(Mark::Paint));
        assert_eq!(Mark::of(SNOWBALL), None);
    }
}
