//! What this player can pick up or press: snowball piles, buttons and the items that somebody
//! has dropped (`DetectItems`, `ItemPrefab`).

use super::aim::Eyes;
use super::combat::CombatCue;
use super::controls::Controls;
use super::loose;
use super::map::{MapFacts, Path, Thing, ThingKind, Volume, ZoneKind};
use super::modes::stage::StageButton;
use super::{Online, OnlineNews, SceneThing};
use crate::net::client::News;
use crate::net::convert::vector;
use crate::net::items::{Slot, item};
use crate::net::round::{Effect, Round};
use crate::net::tables::ModeKind;
use avian3d::prelude::TransformInterpolation;
use bevy::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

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
/// Not from the original: an original host stumbles over the number of an item that is gone,
/// so each one is asked for only once until the answer can be there.
const ITEM_PATIENCE: f64 = 1.0;
/// Sizes of the objects as balls: the pile's own collider and the button's box.
const PILE_CENTER: Vec3 = Vec3::new(-0.045, 0.5985, 0.0899);
const PILE_RADIUS: f32 = 1.2157;
const BUTTON_RADIUS: f32 = 0.35;
/// The part of a stage button that is used, seen from the pedestal.
const PLATE: Vec3 = Vec3::new(-0.5, 0.5, 1.5);
/// The keys of the four places in the inventory.
const SLOT_KEYS: [KeyCode; 4] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
];

/// An item on the map.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct DroppedItem {
    /// Its number in this round.
    pub object: i32,
    /// Its kind, a number of `net::items`.
    pub item: i32,
    /// Where it was dropped.
    start: Vec3,
}

/// Something that the interact key works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    /// Everything with a number that the host knows.
    Object(i32),
    /// A button of the stage of Bustling Buttons.
    StageButton(i32),
}

/// A mesh of something that the interact key works on, so that it can get an outline.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usable(pub Target);

/// What the interact key would use now. The game outlines it.
#[derive(Resource, Debug, Default)]
pub struct Reach {
    pub target: Option<Target>,
    next_look: f32,
    /// Until when an object rests.
    rests: BTreeMap<i32, f64>,
}

/// One object that can be used, as a ball.
struct Candidate<'a> {
    target: Target,
    /// The object's own position, which is what counts between two of them.
    position: Vec3,
    center: Vec3,
    radius: f32,
    /// What it really looks like, if a ball is not exact enough.
    shape: Option<(&'a Volume, Transform)>,
}

impl<'a> Candidate<'a> {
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
            shape: None,
        })
    }

    /// Items for decoration cannot be picked up: an original host stumbles over them.
    fn dropped(thing: &DroppedItem, pose: &Transform) -> Option<Self> {
        item(thing.item).filter(|kind| kind.slot != Slot::Other)?;
        let shape = loose::volume(thing.item)?;
        Some(Self {
            target: Target::Object(thing.object),
            position: pose.translation,
            center: shape.middle(pose),
            radius: 0.0,
            shape: Some((shape, *pose)),
        })
    }

    /// `BustlingButtonInteract` is a box in front of the button. It stays there when the
    /// button is down.
    fn stage_button(button: &StageButton, pose: &Transform, facts: &'a MapFacts) -> Option<Self> {
        let index = button.index;
        let mut zones = facts.zones.iter();
        let plate = zones.find(|zone| zone.kind == ZoneKind::StageButton { index })?;
        Some(Self {
            target: Target::StageButton(index),
            position: pose.transform_point(PLATE),
            center: plate.shape.middle(pose),
            radius: BUTTON_RADIUS,
            shape: Some((&plate.shape, *pose)),
        })
    }

    /// How far a ray comes before it meets the object.
    fn way(&self, from: Vec3, direction: Dir3) -> Option<f32> {
        if let Some((shape, pose)) = &self.shape {
            return shape.meets_ray(pose, from, direction, AIM_REACH);
        }
        let to_center = self.center - from;
        let along = to_center.dot(*direction);
        let gap = to_center.length_squared() - along * along;
        let half = (self.radius * self.radius - gap).max(0.0).sqrt();
        let way = along - half;
        (gap <= self.radius * self.radius && (0.0..=AIM_REACH).contains(&way)).then_some(way)
    }

    /// Whether the ball that looks for objects touches this one.
    fn near(&self, from: Vec3, direction: Dir3) -> bool {
        if let Some((shape, pose)) = &self.shape {
            let path = Path {
                from,
                direction,
                length: SEARCH_LENGTH,
                thickness: SEARCH_RADIUS,
                is_body: true,
            };
            return shape.meets_ball(pose, path);
        }
        let along = (self.center - from)
            .dot(*direction)
            .clamp(0.0, SEARCH_LENGTH);
        let gap = (from + direction * along).distance(self.center);
        gap <= SEARCH_RADIUS + self.radius
    }
}

/// The object next to where the eyes look.
fn choose(candidates: &[Candidate], eyes: &Transform) -> Option<Target> {
    let (from, direction) = (eyes.translation, eyes.forward());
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

/// The ready button only exists in the waiting room. An original host throws an error when
/// somebody uses it in another mode.
fn is_offered(thing: &Thing, round: Option<&Round>) -> bool {
    thing.kind != ThingKind::ReadyButton
        || round.is_some_and(|round| round.mode.kind == ModeKind::Waiting)
}

/// Looks for something to use five times a second.
pub(super) fn look_around(
    time: Res<Time>,
    online: Res<Online>,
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
        .filter(|thing| is_offered(thing, online.round()))
        .filter_map(Candidate::of_the_map)
        .collect();
    candidates.extend(
        dropped
            .iter()
            .filter_map(|(thing, pose)| Candidate::dropped(thing, pose)),
    );
    candidates.extend(
        buttons
            .iter()
            .filter_map(|(button, pose)| Candidate::stage_button(button, pose, &facts)),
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
    buttons: Query<&StageButton>,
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
        Some(Target::StageButton(index)) => {
            // One that is down can be looked at, but does nothing.
            let mut buttons = buttons.iter();
            if buttons.any(|button| button.index == index && button.ready) {
                online.act(|client, link| client.press_button(link, index));
            }
            return;
        }
        None => return,
    };
    let thing = facts.objects.iter().find(|thing| thing.id == object);
    let round = online.round();
    let exists = match thing {
        Some(thing) => is_offered(thing, round),
        None => round.is_some_and(|round| round.ground().contains_key(&object)),
    };
    if !exists {
        return;
    }
    let now = time.elapsed_secs_f64();
    if reach.rests.get(&object).is_some_and(|&until| now < until) {
        return;
    }
    let rest = match thing.map(|thing| thing.kind) {
        Some(ThingKind::ReadyButton) => BUTTON_REST,
        Some(_) => PILE_REST,
        None => ITEM_PATIENCE,
    };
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

/// Lets dropped items appear and disappear as the round says. An item can also have been
/// picked up and dropped somewhere else since the last frame.
pub(super) fn sync_items(
    mut commands: Commands,
    online: Res<Online>,
    mut news: MessageReader<OnlineNews>,
    items: Query<(Entity, &DroppedItem, &Transform)>,
    mut reach: ResMut<Reach>,
    mut cues: MessageWriter<CombatCue>,
) {
    let round = online.round();
    let ground = round.map(|round| round.ground());
    let taken: BTreeSet<i32> = news
        .read()
        .filter_map(|OnlineNews(news)| match news {
            News::Round(Effect::ItemPickedUp { held, .. }) => Some(held.object),
            _ => None,
        })
        .collect();
    let mut present = BTreeSet::new();
    for (entity, thing, pose) in &items {
        let entry = ground.and_then(|ground| ground.get(&thing.object));
        let is_same = entry.map(|new| (new.held.item, vector(new.position)))
            == Some((thing.item, thing.start));
        if is_same {
            present.insert(thing.object);
            continue;
        }
        commands.entity(entity).despawn();
        if taken.contains(&thing.object) {
            let place = pose.translation;
            cues.write(CombatCue::PickedUp { place });
        }
        reach.rests.remove(&thing.object);
        if reach.target == Some(Target::Object(thing.object)) {
            reach.target = None;
        }
    }
    for (&object, thing) in ground.into_iter().flatten() {
        if present.contains(&object) {
            continue;
        }
        let mut dropped = commands.spawn((
            Name::new("Dropped item"),
            DroppedItem {
                object,
                item: thing.held.item,
                start: vector(thing.position),
            },
            SceneThing,
            Transform::from_translation(vector(thing.position)),
            Visibility::default(),
            TransformInterpolation,
        ));
        loose::loosen(&mut dropped, thing.held.item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pile(object: i32, position: Vec3) -> Candidate<'static> {
        Candidate {
            target: Target::Object(object),
            position,
            center: position,
            radius: 1.0,
            shape: None,
        }
    }

    /// Stage buttons stand next to each other, and the plate that is used is beside the
    /// pedestal's own position.
    #[test]
    fn looking_at_a_stage_button_chooses_that_one() {
        let zones = (0..5).map(|index| {
            serde_json::json!({
                "kind": "stage_button", "index": index, "part": index,
                "shape": {
                    "form": "box", "center": [-0.5, 0.651, 1.5],
                    "rotation": [0.0, 0.0, 0.0, 1.0], "size": [0.6, 0.6, 0.33],
                },
            })
        });
        let facts = serde_json::json!({ "zones": zones.collect::<Vec<_>>() });
        let facts: MapFacts = serde_json::from_value(facts).unwrap();
        let pose = |index: i32| Transform::from_xyz(3.0 * index as f32 - 6.0, 8.0, -16.0);
        let candidates: Vec<Candidate> = (0..5)
            .filter_map(|index| {
                let mut button = StageButton::default();
                button.index = index;
                Candidate::stage_button(&button, &pose(index), &facts)
            })
            .collect();
        assert_eq!(candidates.len(), 5);
        for index in 0..5 {
            let plate = pose(index).transform_point(Vec3::new(-0.5, 0.651, 1.5));
            for from in [Vec3::new(1.2, 1.0, 2.0), Vec3::new(-1.4, 0.8, 1.5), Vec3::Z] {
                let eyes = Transform::from_translation(plate + from).looking_at(plate, Vec3::Y);
                assert_eq!(choose(&candidates, &eyes), Some(Target::StageButton(index)));
            }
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
