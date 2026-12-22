//! The sounds of punches, weapons, snowballs and deaths.

use super::{
    sounds::{
        self, EMPTY, EXPLOSION, FUSE, HIT_MARKER, HIT_PLAYER, PICKUP, PUNCH, SNOWBALL_BURSTS,
        SNOWBALL_FLIES, SNOWBALL_MARKER, Speaker,
    },
    sparks::Sparks,
};
use crate::{
    lobby::{
        figures::{Fx, ItemModel, WICK},
        is_online,
    },
    sound::placed::Spot,
};
use bevy::prelude::*;
use fps_controller::{
    controller::FpsCamera,
    net::{
        client::News,
        convert::vector,
        items::{BOMB, SNOWBALL, Slot, item},
        packet::PlayerId,
        round::{Effect, NO_KILLER, Round},
        tables::ModeKind,
    },
    online::{
        Online, OnlineNews,
        combat::{CombatCue, OTHER_HAND, OWN_HAND},
        others::OtherPlayerModel,
    },
};

fn slot_of(number: i32) -> Option<Slot> {
    item(number).map(|item| item.slot)
}

/// Where somebody holds a weapon.
fn hand_of(
    player: PlayerId,
    me: PlayerId,
    cameras: &Query<Entity, With<FpsCamera>>,
    others: &Query<(Entity, &OtherPlayerModel)>,
) -> Option<Spot> {
    if player == me {
        let camera = cameras.iter().next()?;
        return Some(Spot::With(camera, OWN_HAND));
    }
    let (model, _) = others.iter().find(|(_, model)| model.0 == player)?;
    Some(Spot::With(model, OTHER_HAND))
}

fn hear(
    online: Res<Online>,
    mut cues: MessageReader<CombatCue>,
    cameras: Query<Entity, With<FpsCamera>>,
    others: Query<(Entity, &OtherPlayerModel)>,
    mut speaker: Speaker,
) {
    for cue in cues.read() {
        match *cue {
            CombatCue::Punched => {
                speaker.play(PUNCH);
            }
            CombatCue::Used { player, item, .. } => {
                let is_gun = matches!(slot_of(item), Some(Slot::Primary | Slot::Secondary));
                let hand = hand_of(player, online.me(), &cameras, &others);
                if let Some((sound, hand)) = sounds::attack(item, is_gun).zip(hand) {
                    speaker.play_from(sound, hand);
                }
            }
            CombatCue::Empty => {
                speaker.play(EMPTY);
            }
            CombatCue::Struck {
                item, place, wall, ..
            } => {
                let sound = match wall {
                    Some(_) => sounds::hit(item),
                    None => Some(HIT_PLAYER),
                };
                // `ItemMelee` `0x141EB50` calls `BulletHit.SetHit` `0x173C8E0` twice.
                let times = match slot_of(item) {
                    Some(Slot::Melee) => 2,
                    _ => 1,
                };
                for sound in std::iter::repeat_n(sound, times).flatten() {
                    speaker.play_at(sound, place);
                }
            }
            CombatCue::Hurt { item, .. } => {
                speaker.play(if item == SNOWBALL {
                    SNOWBALL_MARKER
                } else {
                    HIT_MARKER
                });
            }
            CombatCue::Thrown { ball, .. } => {
                speaker.play_with(SNOWBALL_FLIES, ball);
            }
            CombatCue::Burst { place } => {
                speaker.play_at(SNOWBALL_BURSTS, place);
            }
            CombatCue::PickedUp { place } => {
                speaker.play_at(PICKUP, place);
            }
        }
    }
}

/// Whoever dies without a killer explodes, and in Practice everybody does
/// (`PlayerManager.Die`).
fn explodes(round: &Round, killer: PlayerId) -> bool {
    killer == NO_KILLER || round.mode.kind == ModeKind::Practice
}

fn hear_news(online: Res<Online>, mut news: MessageReader<OnlineNews>, mut speaker: Speaker) {
    let Some(round) = online.round() else {
        return news.clear();
    };
    for OnlineNews(item) in news.read() {
        match *item {
            News::Round(Effect::Punched) => {
                speaker.play(PUNCH);
            }
            News::Round(Effect::Died { player, killer, .. }) if explodes(round, killer) => {
                if let Some(player) = round.player(player) {
                    speaker.play_at(EXPLOSION, vector(player.body.position));
                }
            }
            _ => {}
        }
    }
}

/// Every item sounds when it comes into the hand (`PlayerInventory.EquipItem` `0x1019530`).
fn take(online: Res<Online>, mut last: Local<Option<(i32, i32)>>, mut speaker: Speaker) {
    let held = online.client().hands().held();
    let held = held.map(|held| (held.item, held.object));
    if *last != held {
        *last = held;
        if let Some(sound) = held.and_then(|(item, _)| sounds::equip(item)) {
            speaker.play(sound);
        }
    }
}

/// A bomb burns wherever it is.
fn burn(
    items: Query<(Entity, &ItemModel), Added<ItemModel>>,
    mut speaker: Speaker,
    mut sparks: Sparks,
) {
    for (entity, _) in items.iter().filter(|(_, item)| item.0 == BOMB) {
        speaker.play_from(FUSE, Spot::With(entity, WICK));
        // Its systems know themselves where the wick is.
        sparks.play(Fx::Fuse, Spot::With(entity, Vec3::ZERO));
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, (hear, hear_news, take, burn).run_if(is_online));
}
