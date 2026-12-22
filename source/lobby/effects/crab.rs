//! What is heard and seen of the crab's attacks (the prefabs of `CrabFightCrabManager`).

use super::{
    sounds::{
        BALL_BURNS, BALL_BURSTS, BALL_FALLS, CRAB_DIES, CRAB_JUMPS, CRAB_LANDS, CRAB_RAINS,
        CRAB_SLAMS, GROUND_RUMBLES, Lasting, SPIKES_RISE, SPIKES_START, Speaker,
    },
    sparks::Sparks,
};
use crate::{
    lobby::{
        figures::{CrabHips, Fx},
        is_online,
    },
    sound::placed::Spot,
};
use bevy::prelude::*;
use fps_controller::{
    net::convert::look_along,
    online::modes::{
        crab::{Boss, CrabCue, CrabSound},
        crab_attacks::{FireBall, Ring},
    },
};

/// All sounds of the crab itself come out of its hips. When it appears, every one of its
/// sources plays at once (`PlayOnAwake`).
fn appear(hips: Query<Entity, Added<CrabHips>>, mut speaker: Speaker) {
    for hips in &hips {
        let itself = Spot::With(hips, Vec3::ZERO);
        speaker.begin(Lasting::Crab, itself);
        for sound in [CRAB_JUMPS, CRAB_SLAMS, CRAB_RAINS, CRAB_DIES] {
            speaker.play_from(sound, itself);
        }
    }
}

fn attack(
    mut cues: MessageReader<CrabCue>,
    boss: Res<Boss>,
    hips: Query<Entity, With<CrabHips>>,
    balls: Query<&Transform, With<FireBall>>,
    mut speaker: Speaker,
    mut sparks: Sparks,
) {
    let itself = match hips.iter().next() {
        Some(hips) => Spot::With(hips, Vec3::ZERO),
        None => Spot::At(boss.place().translation),
    };
    for cue in cues.read() {
        match *cue {
            CrabCue::Appears => {}
            CrabCue::Sounds(sound) => {
                let sound = match sound {
                    CrabSound::Jump => CRAB_JUMPS,
                    CrabSound::Slam => CRAB_SLAMS,
                    CrabSound::Rain => CRAB_RAINS,
                    CrabSound::Death => CRAB_DIES,
                };
                speaker.play_from(sound, itself);
            }
            CrabCue::FallsSilent => speaker.end(Lasting::Crab),
            CrabCue::Lands { place } => {
                speaker.play_at(CRAB_LANDS, place);
                sparks.play(Fx::CrabLands, Spot::At(place));
            }
            CrabCue::SpikesStart { place } => {
                speaker.play_at(SPIKES_START, place);
                sparks.play(Fx::SpikesStart, Spot::At(place));
            }
            CrabCue::Rumbles { place } => {
                speaker.play_at(GROUND_RUMBLES, place);
            }
            CrabCue::SpikesRise { place } => {
                speaker.play_at(SPIKES_RISE, place);
                sparks.play(Fx::Spikes, Spot::At(place));
            }
            CrabCue::BallFalls { ball } => {
                let Ok(place) = balls.get(ball) else { continue };
                let itself = Spot::With(ball, Vec3::ZERO);
                speaker.play_from(BALL_FALLS, itself);
                speaker.play_from(BALL_BURNS, itself);
                // The ball looks down on its way.
                sparks.play_turned(Fx::FireBall, itself, look_along(Vec3::NEG_Y));
                sparks.trail(Fx::FireBall, ball, place.translation, false);
            }
            CrabCue::BallBursts { place, normal } => {
                speaker.play_at(BALL_BURSTS, place);
                sparks.play_turned(Fx::BallBursts, Spot::At(place), look_along(normal));
            }
        }
    }
}

/// Dust flies up all along a shock wave.
fn spread(rings: Query<Entity, Added<Ring>>, mut sparks: Sparks) {
    for ring in &rings {
        sparks.play(Fx::Ring, Spot::With(ring, Vec3::ZERO));
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, (appear, attack, spread).run_if(is_online));
}
