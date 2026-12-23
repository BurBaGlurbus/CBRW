//! The sounds of a round itself: its clock, its start and end, and what the modes do with the
//! players.

use super::{
    sounds::{LIGHTS, Lasting, REWARD, ROUND_END, ROUND_START, Speaker, TAG, TICK},
    sparks::Sparks,
};
use crate::{
    effect::particles::Cloud,
    lobby::{figures::Fx, is_online},
    sound::placed::Spot,
};
use bevy::prelude::*;
use fps_controller::{
    net::{
        client::News,
        convert::vector,
        packet::{HostPacket, ModeState, PlayerId},
        round::{Effect, Round},
        tables::ModeKind,
    },
    online::{
        Online, OnlineNews,
        map::{MapFacts, ThingKind},
    },
};

/// The clock ticks in the last seconds.
const LAST_SECONDS: i32 = 5;

/// The number on the clock, as long as each new one ticks (`GameMode.Update` `0x105D330`).
fn last_seconds(round: &Round) -> Option<i32> {
    let has_clock = !matches!(round.mode.kind, ModeKind::Waiting | ModeKind::Practice);
    let runs = matches!(round.phase(), ModeState::Freeze | ModeState::Playing);
    let seconds = round.seconds_left().filter(|_| has_clock && runs)?;
    let seconds = seconds.ceil() as i32;
    (1..=LAST_SECONDS).contains(&seconds).then_some(seconds)
}

/// `GameAudio.PlayerClockTick` `0x122ED20`. The clock on the screen only follows once in a
/// second.
fn tick(
    online: Res<Online>,
    mut news: MessageReader<OnlineNews>,
    (mut last, mut has_risen): (Local<Option<i32>>, Local<bool>),
    mut speaker: Speaker,
) {
    for OnlineNews(item) in news.read() {
        match item {
            News::EnterMap => (*last, *has_risen) = (None, false),
            News::Round(Effect::Phase(_)) => *last = None,
            _ => {}
        }
    }
    let Some(seconds) = online.round().and_then(last_seconds) else {
        return;
    };
    if last.is_some_and(|last| last <= seconds) {
        return;
    }
    *last = Some(seconds);
    if !*has_risen {
        *has_risen = true;
        speaker.keep(Lasting::Riser, true);
    }
    let passed = 1.0 - seconds as f32 / LAST_SECONDS as f32;
    speaker.play(TICK.louder(passed * 0.5 + 0.5));
}

/// Who gets the shower of confetti: the new tagged player or bomber, whoever becomes a seeker
/// or is none any more, but in Hat King the one who has lost the hat.
fn celebrated(packet: &HostPacket) -> Option<PlayerId> {
    match *packet {
        HostPacket::TagPlayer { tagged, .. } => Some(tagged),
        HostPacket::MakeSeeker { player, .. } => Some(player),
        HostPacket::SetBomber { to, .. } => Some(to),
        HostPacket::GiveHat { from, .. } => Some(from),
        _ => None,
    }
}

fn place_of(round: &Round, player: PlayerId) -> Option<Vec3> {
    let player = round.player(player).filter(|player| player.alive)?;
    Some(vector(player.body.position))
}

fn hear(
    online: Res<Online>,
    facts: Res<MapFacts>,
    mut news: MessageReader<OnlineNews>,
    mut speaker: Speaker,
    mut sparks: Sparks,
) {
    let Some(round) = online.round() else {
        return news.clear();
    };
    for OnlineNews(item) in news.read() {
        let News::Round(effect) = item else { continue };
        match effect {
            Effect::Phase(ModeState::Playing) => {
                speaker.play(ROUND_START);
                speaker.end(Lasting::Riser);
            }
            Effect::Phase(ModeState::Ended) => {
                speaker.play(ROUND_END);
                speaker.play(REWARD);
            }
            Effect::Mode(packet) => {
                let place = celebrated(packet).and_then(|player| place_of(round, player));
                if let Some(place) = place {
                    speaker.play_at(TAG, place);
                    sparks.play(Fx::Tag, Spot::At(place));
                }
            }
            &Effect::Interacted { player, object } => {
                let button = facts
                    .objects
                    .iter()
                    .find(|thing| thing.id == object && thing.kind == ThingKind::ReadyButton);
                if let Some((button, player)) = button.zip(round.player(player)) {
                    let source = if player.ready {
                        Lasting::Ready
                    } else {
                        Lasting::Unready
                    };
                    speaker.begin(source, Spot::At(button.position));
                }
            }
            _ => {}
        }
    }
}

fn holds_hill(round: &Round) -> bool {
    round.mode.kind == ModeKind::KingOfTheHill
        && round.phase() == ModeState::Playing
        && round.is_alive()
        && round.safe().contains(&round.me())
}

/// What is heard as long as something is so.
fn keep_on(online: Res<Online>, mut was_dark: Local<bool>, mut speaker: Speaker) {
    let Some(round) = online.round() else {
        *was_dark = false;
        return;
    };
    let (facts, me) = (round.facts(), round.me());
    // Whoever dies with a hat goes on hearing it, because only the living pass theirs on
    // (`HatUI.SlowUpdate` `0x16F2F50`, `GameModeHat.PlayerDied` `0xFF4E60`).
    let is_playing = round.phase() == ModeState::Playing;
    let has_hat = round.mode.kind == ModeKind::HatKing && facts.marked.contains(&me);
    speaker.keep(Lasting::Hat, is_playing && has_hat);
    speaker.keep(Lasting::Hill, holds_hill(round));
    // `GameModeLights.ToggleLights` `0xD69280`. A new round begins with light in silence.
    if *was_dark != facts.dark {
        *was_dark = facts.dark;
        if round.phase() != ModeState::Freeze {
            speaker.play(LIGHTS);
        }
    }
}

/// The particles of the hill.
#[derive(Component)]
struct Fountain;

/// They rise as long as this player holds it (`ScoreVisuals` `0x14F6730`).
fn rise(
    online: Res<Online>,
    facts: Res<MapFacts>,
    fountains: Query<&Children, With<Fountain>>,
    mut clouds: Query<&mut Cloud>,
    mut sparks: Sparks,
) {
    let holds_hill = online.round().is_some_and(holds_hill);
    for systems in &fountains {
        let mut systems = clouds.iter_many_mut(systems);
        while let Some(Ok(mut cloud)) = systems.fetch_next() {
            cloud.emits = holds_hill;
        }
    }
    let place = facts.score_sparks;
    if let Some(place) = place.filter(|_| holds_hill && fountains.is_empty())
        && let Some(mut fountain) = sparks.play(Fx::KingZone, Spot::At(place))
    {
        fountain.insert(Fountain);
    }
}

pub fn install(app: &mut App) {
    app.add_systems(
        Update,
        (tick, hear, keep_on, rise).chain().run_if(is_online),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use fps_controller::net::{round::LobbyRules, tables::WAITING_ROOM};

    #[test]
    fn confetti_is_for_the_new_one_but_for_the_old_owner_of_a_hat() {
        let packets = [
            HostPacket::TagPlayer {
                tagger: 1,
                tagged: 2,
            },
            HostPacket::SetBomber { from: 1, to: 2 },
            HostPacket::MakeSeeker {
                player: 2,
                seeker: true,
            },
            HostPacket::MakeSeeker {
                player: 2,
                seeker: false,
            },
            HostPacket::GiveHat { to: 1, from: 2 },
        ];
        for packet in packets {
            assert_eq!(celebrated(&packet), Some(2));
        }
    }

    #[test]
    fn the_clock_ticks_with_each_of_the_last_seconds() {
        const TAG_MODE: i32 = 4;
        let ticks = |mode| {
            let mut round = Round::new(1, mode, 2, LobbyRules::default());
            let mut ticks = Vec::new();
            // The time before the round and its first second.
            for _ in 0..200 {
                round.update(0.1);
                ticks.extend(last_seconds(&round));
            }
            ticks.dedup();
            ticks
        };
        assert_eq!(ticks(TAG_MODE), [5, 4, 3, 2, 1]);
        assert!(ticks(WAITING_ROOM).is_empty());
    }
}
