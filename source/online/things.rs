//! What this player can pick up or press: snowball piles, buttons and the items that somebody
//! has dropped (`DetectItems`, `ItemPrefab`).

use super::aim::Eyes;
use super::controls::Controls;
use super::map::{MapFacts, MapWorld, Thing, ThingKind};
use super::modes::stage::StageButton;
use super::{Online, SceneThing};
use crate::net::convert::vector;
use crate::net::items::{Slot, item};
use avian3d::prelude::TransformInterpolation;
use bevy::prelude::*;
use std::collections::BTreeMap;

/// `DetectItems` `0xBE4710`: seconds between two looks, and where it looks.
const LOOK_PERIOD: f32 = 0.2;
const AIM_REACH: f32 = 4.0;
/// The aim point when nothing is in the way.
const AIM_DEFAULT: f32 = 2.75;
const SEARCH_RADIUS: f32 = 3.0;
const SEARCH_LENGTH: f32 = 3.0;
/// Seconds before the same object can be used again (`SnowballPile.TryInteract` `0xBD1B70`,
/// `LobbyReadyInteract.TryInteract` `0x15EA4B0`).
const PILE_REST: f64 = 0.5;
const BUTTON_REST: f64 = 1.0;
/// Sizes of the objects as balls: the pile's own collider, the button's box and an item.
const PILE_CENTER: Vec3 = Vec3::new(-0.045, 0.5985, 0.0899);
const PILE_RADIUS: f32 = 1.2157;
const BUTTON_RADIUS: f32 = 0.35;
const ITEM_RADIUS: f32 = 0.5;
/// Metres per second squared (the project's gravity), and what lies under an item's middle.
const GRAVITY: f32 = 9.81;
const ITEM_REST: f32 = 0.3;
/// The keys of the four places in the inventory.
const SLOT_KEYS: [KeyCode; 4] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
];

/// An item on the map. Every player's computer lets its own copy fall.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct DroppedItem {
    /// Its number in this round.
    pub object: i32,
    /// Its kind, a number of `net::items`.
    pub item: i32,
    speed: f32,
}

/// Something that the interact key works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    /// Everything with a number that the host knows.
    Object(i32),
    /// A button of the stage of Bustling Buttons.
    StageButton(i32),
}

/// What the interact key would use now. The game outlines it.
#[derive(Resource, Debug, Default)]
pub struct Reach {
    pub target: Option<Target>,
    next_look: f32,
    /// Until when an object rests.
    rests: BTreeMap<i32, f64>,
}

/// One object that can be used, as a ball.
struct Candidate {
    target: Target,
    /// The object's own position, which is what counts between two of them.
    position: Vec3,
    center: Vec3,
    radius: f32,
}

impl Candidate {
    fn of_the_map(thing: &Thing) -> Option<Self> {
        let (offset, radius) = match thing.kind {
            ThingKind::ReadyButton => (Vec3::ZERO, BUTTON_RADIUS),
            ThingKind::SnowPile => (PILE_CENTER, PILE_RADIUS),
            ThingKind::Stone | ThingKind::Other => return None,
        };
        Some(Self {
            target: Target::Object(thing.id),
            position: thing.position,
            center: thing.position + offset,
            radius,
        })
    }

    fn dropped(item: &DroppedItem, place: Vec3) -> Self {
        Self {
            target: Target::Object(item.object),
            position: place,
            center: place,
            radius: ITEM_RADIUS,
        }
    }

    /// `BustlingButtonInteract` is a box in front of the button.
    fn stage_button(button: &StageButton, place: Vec3) -> Self {
        Self {
            target: Target::StageButton(button.index),
            position: place,
            center: place,
            radius: BUTTON_RADIUS,
        }
    }

    /// How far a ray comes before it enters the ball.
    fn way(&self, from: Vec3, direction: Vec3) -> Option<f32> {
        let to_center = self.center - from;
        let along = to_center.dot(direction);
        let gap = to_center.length_squared() - along * along;
        let half = (self.radius * self.radius - gap).max(0.0).sqrt();
        let way = along - half;
        (gap <= self.radius * self.radius && (0.0..=AIM_REACH).contains(&way)).then_some(way)
    }

    /// Whether the ball that looks for objects touches this one.
    fn near(&self, from: Vec3, direction: Vec3) -> bool {
        let along = (self.center - from)
            .dot(direction)
            .clamp(0.0, SEARCH_LENGTH);
        let gap = (from + direction * along).distance(self.center);
        gap <= SEARCH_RADIUS + self.radius
    }
}

/// The object next to where the eyes look.
fn choose(candidates: &[Candidate], eyes: &Transform) -> Option<Target> {
    let (from, direction) = (eyes.translation, *eyes.forward());
    let way = candidates
        .iter()
        .filter_map(|candidate| candidate.way(from, direction))
        .min_by(f32::total_cmp)
        .unwrap_or(AIM_DEFAULT);
    let aim = from + direction * way;
    candidates
        .iter()
        .filter(|candidate| candidate.near(from, direction))
        .min_by(|a, b| {
            a.position
                .distance_squared(aim)
                .total_cmp(&b.position.distance_squared(aim))
        })
        .map(|candidate| candidate.target)
}

/// Looks for something to use five times a second.
pub(super) fn look_around(
    time: Res<Time>,
    eyes: Eyes,
    facts: Res<MapFacts>,
    dropped: Query<(&DroppedItem, &Transform)>,
    buttons: Query<(&StageButton, &Transform)>,
    mut reach: ResMut<Reach>,
) {
    let Some(eyes) = eyes.view() else {
        if reach.target.is_some() {
            reach.target = None;
        }
        return;
    };
    reach.next_look -= time.delta_secs();
    if reach.next_look > 0.0 {
        return;
    }
    reach.next_look = LOOK_PERIOD;
    let mut candidates: Vec<Candidate> = facts
        .objects
        .iter()
        .filter_map(Candidate::of_the_map)
        .collect();
    candidates.extend(
        dropped
            .iter()
            .filter(|(thing, _)| item(thing.item).is_some_and(|kind| kind.slot != Slot::Other))
            .map(|(thing, place)| Candidate::dropped(thing, place.translation)),
    );
    candidates.extend(
        buttons
            .iter()
            .filter(|(button, _)| button.ready)
            .map(|(button, place)| Candidate::stage_button(button, place.translation)),
    );
    let target = choose(&candidates, &eyes);
    if reach.target != target {
        reach.target = target;
    }
}

/// The keys for objects and items (`PlayerInput.Update` `0x105EF50`).
pub(super) fn use_things(
    controls: Controls,
    time: Res<Time<Real>>,
    facts: Res<MapFacts>,
    mut online: ResMut<Online>,
    mut reach: ResMut<Reach>,
) {
    let slot = SLOT_KEYS
        .iter()
        .position(|&key| controls.hit(crate::settings::InputBind::Key(key)));
    if let Some(slot) = slot {
        online.act(|client, link| client.choose_slot(link, slot));
    }
    if controls.hit(controls.keys().drop) {
        online.act(|client, link| client.drop_item(link));
    }
    let target = reach
        .target
        .filter(|_| controls.hit(controls.keys().interact));
    let object = match target {
        Some(Target::Object(object)) => object,
        Some(Target::StageButton(button)) => {
            online.act(|client, link| client.press_button(link, button));
            return;
        }
        None => return,
    };
    let now = time.elapsed_secs_f64();
    if reach.rests.get(&object).is_some_and(|&until| now < until) {
        return;
    }
    let rest = facts
        .objects
        .iter()
        .find(|thing| thing.id == object)
        .map_or(0.0, |thing| match thing.kind {
            ThingKind::ReadyButton => BUTTON_REST,
            _ => PILE_REST,
        });
    if online.act(|client, link| client.interact(link, object)) {
        reach.rests.insert(object, now + rest);
    }
}

/// A new map: the old numbers mean nothing any more.
pub(super) fn forget_things(online: Option<Res<Online>>, mut reach: ResMut<Reach>) {
    let gone = online.is_none_or(|online| !online.in_scene());
    if gone && (reach.target.is_some() || !reach.rests.is_empty()) {
        *reach = Reach::default();
    }
}

/// Lets dropped items appear and disappear as the round says.
pub(super) fn sync_items(
    mut commands: Commands,
    online: Res<Online>,
    items: Query<(Entity, &DroppedItem)>,
) {
    let round = online.round();
    let ground = round.map(|round| round.ground());
    for (entity, thing) in &items {
        if ground.is_none_or(|ground| !ground.contains_key(&thing.object)) {
            commands.entity(entity).despawn();
        }
    }
    for (&object, thing) in ground.into_iter().flatten() {
        if items.iter().any(|(_, item)| item.object == object) {
            continue;
        }
        commands.spawn((
            Name::new("Dropped item"),
            DroppedItem {
                object,
                item: thing.held.item,
                speed: 0.0,
            },
            SceneThing,
            Transform::from_translation(vector(thing.position)),
            Visibility::default(),
            TransformInterpolation,
        ));
    }
}

/// The original's items are loose bodies that every computer moves for itself. Here they
/// fall straight down and stay where they land.
pub(super) fn drop_items(
    time: Res<Time>,
    world: MapWorld,
    mut items: Query<(&mut DroppedItem, &mut Transform)>,
) {
    let seconds = time.delta_secs();
    for (mut thing, mut place) in &mut items {
        let ground = world.ground_below(place.translation);
        let lowest = ground.map_or(f32::NEG_INFINITY, |ground| ground.y + ITEM_REST);
        thing.speed += GRAVITY * seconds;
        let next = place.translation.y - thing.speed * seconds;
        if next <= lowest {
            thing.speed = 0.0;
        }
        let height = next.max(lowest).min(place.translation.y.max(lowest));
        if height != place.translation.y {
            place.translation.y = height;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pile(object: i32, position: Vec3) -> Candidate {
        Candidate {
            target: Target::Object(object),
            position,
            center: position,
            radius: 1.0,
        }
    }

    #[test]
    fn the_object_next_to_the_aim_is_chosen() {
        let eyes = Transform::default().looking_to(Vec3::NEG_Z, Vec3::Y);
        let left = pile(1, Vec3::new(-1.0, 0.0, -3.0));
        let right = pile(2, Vec3::new(1.5, 0.0, -3.0));
        let behind = pile(3, Vec3::new(0.0, 0.0, 3.0));
        let far = pile(4, Vec3::new(0.0, 0.0, -8.0));
        assert_eq!(
            choose(&[left, right, behind, far], &eyes),
            Some(Target::Object(1))
        );
        // Everything within reach counts, also behind the player's back.
        let behind = pile(3, Vec3::new(0.0, 0.0, 3.0));
        let far = pile(4, Vec3::new(0.0, 0.0, -8.0));
        assert_eq!(choose(&[behind, far], &eyes), Some(Target::Object(3)));
        let far = pile(4, Vec3::new(0.0, 0.0, -8.0));
        assert_eq!(choose(&[far], &eyes), None);
    }

    #[test]
    fn looking_at_an_object_moves_the_aim_to_its_surface() {
        let eyes = Transform::default().looking_to(Vec3::NEG_Z, Vec3::Y);
        let small = |object, position| Candidate {
            radius: 0.2,
            ..pile(object, position)
        };
        // Without a hit the aim is 2.75 m ahead, where the second one is nearer.
        let near = small(1, Vec3::new(0.0, 0.0, -1.0));
        let beside = small(2, Vec3::new(0.5, 0.0, -2.6));
        assert_eq!(choose(&[near, beside], &eyes), Some(Target::Object(1)));
        let near = small(1, Vec3::new(0.0, 0.5, -1.0));
        let beside = small(2, Vec3::new(0.5, 0.0, -2.6));
        assert_eq!(choose(&[near, beside], &eyes), Some(Target::Object(2)));
    }
}
