//! The sounds of a round itself: its clock, its start and end, and what the modes do with the
//! players.

use super::{
    sounds::{LIGHTS, Lasting, READY, REWARD, ROUND_END, ROUND_START, Speaker, TAG, TICK},
    sparks::Sparks,
};
use crate::{
    effect::particles::Cloud,
    lobby::{figures::Fx, hud::ClockTurned, is_online},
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
/// `LobbyReadyInteract.readySfx` and `unreadySfx`.
const READY_PITCH: f32 = 1.1;
const UNREADY_PITCH: f32 = 0.7;

/// `GameAudio.PlayerClockTick` `0x122ED20`.
fn tick(
    online: Res<Online>,
    mut clock: MessageReader<ClockTurned>,
    mut news: MessageReader<OnlineNews>,
    mut has_risen: Local<bool>,
    mut speaker: Speaker,
) {
    if news.read().any(|news| news.0 == News::EnterMap) {
        *has_risen = false;
    }
    let phase = online.round().map(|round| round.phase());
    let runs = matches!(phase, Some(ModeState::Freeze | ModeState::Playing));
    for &ClockTurned(seconds) in clock.read() {
        if !runs || !(1..=LAST_SECONDS).contains(&seconds) {
            continue;
        }
        if !*has_risen {
            *has_risen = true;
            speaker.keep(Lasting::Riser, true);
        }
        let passed = 1.0 - seconds as f32 / LAST_SECONDS as f32;
        speaker.play(TICK.louder(passed * 0.5 + 0.5));
    }
}

/// Who gets the shower of confetti: the new tagged player, seeker or bomber, but in Hat King
/// the one who has lost the hat.
fn celebrated(packet: &HostPacket) -> Option<PlayerId> {
    match *packet {
        HostPacket::TagPlayer { tagged, .. } => Some(tagged),
        HostPacket::MakeSeeker {
            player,
            seeker: true,
        } => Some(player),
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
                    let pitch = if player.ready {
                        READY_PITCH
                    } else {
                        UNREADY_PITCH
                    };
                    speaker.play_at(READY.at_pitch(pitch), button.position);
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
    let Some(round) = online.round() else { return };
    let (facts, me) = (round.facts(), round.me());
    let is_playing = round.phase() == ModeState::Playing && round.is_alive();
    let has_hat = round.mode.kind == ModeKind::HatKing && facts.marked.contains(&me);
    speaker.keep(Lasting::Hat, is_playing && has_hat);
    speaker.keep(Lasting::Hill, holds_hill(round));
    // `GameModeLights.ToggleLights` `0xD69280`.
    if *was_dark != facts.dark {
        *was_dark = facts.dark;
        speaker.play(LIGHTS);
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
            HostPacket::GiveHat { to: 1, from: 2 },
        ];
        for packet in packets {
            assert_eq!(celebrated(&packet), Some(2));
        }
        let is_no_seeker = HostPacket::MakeSeeker {
            player: 2,
            seeker: false,
        };
        assert_eq!(celebrated(&is_no_seeker), None);
    }
}
