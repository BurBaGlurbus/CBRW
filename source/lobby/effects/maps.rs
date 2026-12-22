//! The sounds of the things in the maps, and what flies out of them when they break or land.

use super::{
    sounds::{
        BLOCK_FALLS, BLOCK_GROWS, BLOCK_LANDS, BOULDER, BURN, BUTTON_CLICKS, BUTTON_MOVES,
        GLASS_BREAKS, LAVA_SPLASHES, Lasting, PLATFORM_CRACKS, SLAB_FALLS, SLAB_LANDS, SLAB_LOWERS,
        STAGE_BAD, STAGE_GOOD, STAGE_NEXT, STATUE_ALARM, STATUE_GREEN, STATUE_HUMS, STATUE_RED,
        STATUE_TURNS, STONE_BREAKS, Sound, Speaker, TILE, WATER_SPLASHES,
    },
    sparks::Sparks,
};
use crate::{
    lobby::{figures::Fx, is_online},
    map::explorer::ActiveMap,
    sound::placed::{Spot, Voice},
};
use bevy::prelude::*;
use fps_controller::{
    net::{
        client::News,
        facts::ButtonState,
        packet::HostPacket,
        round::{Effect, NO_KILLER},
        tables::ModeKind,
    },
    online::{
        MapCue, Online, OnlineNews,
        level::{PartKind, Parts, Piece},
        modes::stage::StageButton,
    },
};

/// The source of a falling block is high above it.
const ABOVE_A_BLOCK: Vec3 = Vec3::new(0.0, 75.0, 0.0);
/// Where the statue hums, seen from its feet.
const HEAD: Vec3 = Vec3::new(0.19, 3.27, 0.6);

/// How a stone of Stepping Stones breaks (`GlassBreak` `0x1087450`). It depends on the map.
fn stones_of(map: u32) -> (Sound, Fx) {
    match map {
        5 | 45 => (GLASS_BREAKS, Fx::GlassBreaks),
        6 | 35 => (STONE_BREAKS, Fx::IceBreaks),
        _ => (STONE_BREAKS, Fx::RockBreaks),
    }
}

/// How a platform of The Floor Is Lava cracks and breaks (`LavaPiece`: `Break` `0x17B7B80`
/// and `FinalBreak` `0x17BA580`).
fn platforms_of(map: u32) -> [Fx; 2] {
    match map {
        10 => [Fx::SandPlatformCracks, Fx::SandPlatformBreaks],
        52 => [Fx::IcePlatformCracks, Fx::IcePlatformBreaks],
        _ => [Fx::RockPlatformCracks, Fx::RockPlatformBreaks],
    }
}

/// The thing whose only source this is, so that each of its sounds cuts off the last one.
#[derive(Component)]
struct SaidBy(Entity);

type Voices<'w, 's> = Query<'w, 's, (Entity, &'static SaidBy)>;

/// The endless hum of the statue.
#[derive(Component)]
struct Hum;

/// `point` is where the source is, seen from the thing.
fn say_as(thing: Entity, point: Vec3, sound: Sound, voices: &Voices, speaker: &mut Speaker) {
    for (voice, _) in voices.iter().filter(|(_, by)| by.0 == thing) {
        speaker.stop(voice);
    }
    if let Some(mut voice) = speaker.play_from(sound, Spot::With(thing, point)) {
        voice.insert(SaidBy(thing));
    }
}

/// `RedLightStatue`: `RedLight` `0x1450BD0` and `GreenLight` `0x1450AE0`.
fn turn_statue(
    red: bool,
    parts: &Parts,
    hums: &mut Query<&mut Voice, With<Hum>>,
    voices: &Voices,
    speaker: &mut Speaker,
) {
    for mut hum in hums {
        hum.pauses = red;
    }
    let Some(statue) = statue(parts) else { return };
    let head = Spot::With(statue, HEAD);
    speaker.play_from(if red { STATUE_RED } else { STATUE_GREEN }, head);
    say_as(statue, HEAD, STATUE_TURNS, voices, speaker);
    if red {
        speaker.begin(Lasting::Scan, head);
    } else {
        speaker.end(Lasting::Scan);
    }
}

fn statue(parts: &Parts) -> Option<Entity> {
    let part = parts.find(|kind| kind == PartKind::Statue)?;
    parts.entity(part)
}

fn hear(
    mut cues: MessageReader<MapCue>,
    (map, parts): (Res<ActiveMap>, Res<Parts>),
    buttons: Query<&GlobalTransform, With<StageButton>>,
    voices: Voices,
    mut hums: Query<&mut Voice, With<Hum>>,
    (mut speaker, mut sparks): (Speaker, Sparks),
) {
    for cue in cues.read() {
        match *cue {
            MapCue::Siren { on } => speaker.keep(Lasting::Siren, on),
            MapCue::StoneBroken { place } => {
                let (sound, splinters) = stones_of(map.id);
                speaker.play_at(sound, place);
                sparks.play(splinters, Spot::At(place));
            }
            MapCue::TileTouched => {
                speaker.play(TILE);
            }
            MapCue::PlatformCracks { place } => {
                let [cracks, _] = platforms_of(map.id);
                speaker.play_at(PLATFORM_CRACKS, place);
                sparks.play_turned(cracks, Spot::At(place), Quat::IDENTITY);
            }
            MapCue::PlatformBroken { pose } => {
                let ([_, breaks], place) = (platforms_of(map.id), pose.translation);
                speaker.play_at(STONE_BREAKS, place);
                sparks.play_turned(breaks, Spot::At(place), pose.rotation);
            }
            MapCue::Burnt => {
                speaker.play(BURN);
            }
            MapCue::SlabLowers { slab } => {
                speaker.play_with(SLAB_LOWERS, slab);
            }
            MapCue::SlabMoves { slab } => {
                speaker.play_with(SLAB_FALLS, slab);
            }
            MapCue::SlabLands { slab, place } => {
                speaker.play_with(SLAB_LANDS, slab);
                sparks.play(Fx::SlabLands, Spot::At(place));
            }
            MapCue::BlockGrows { block } => {
                say_as(block, ABOVE_A_BLOCK, BLOCK_GROWS, &voices, &mut speaker);
            }
            MapCue::BlockFalls { block } => {
                say_as(block, ABOVE_A_BLOCK, BLOCK_FALLS, &voices, &mut speaker);
            }
            MapCue::BlockLands { block, place } => {
                say_as(block, ABOVE_A_BLOCK, BLOCK_LANDS, &voices, &mut speaker);
                sparks.play(Fx::BlockLands, Spot::At(place));
            }
            MapCue::ButtonPressed { place } => {
                speaker.play_at(BUTTON_CLICKS, place);
                speaker.play_at(BUTTON_MOVES, place);
            }
            MapCue::ButtonsRise => {
                for button in &buttons {
                    speaker.play_at(BUTTON_MOVES, button.translation());
                }
            }
            MapCue::StatueTurns { red } => {
                turn_statue(red, &parts, &mut hums, &voices, &mut speaker);
            }
            MapCue::Bounced { .. } => speaker.punch(),
            MapCue::Splashed { place, is_lava } => {
                let (sound, drops) = if is_lava {
                    (LAVA_SPLASHES, Fx::LavaSplash)
                } else {
                    (WATER_SPLASHES, Fx::WaterSplash)
                };
                speaker.play_at(sound, place);
                sparks.play(drops, Spot::At(place));
            }
        }
    }
}

/// `StageController` and `GameModeButtons`; the alarm of the statue is only heard by the host,
/// for everybody who moves or does not arrive in time (`GameModeRedLight`: `CheckMovement`
/// `0x117FA50` and `OnRoundOver` `0x1180200`).
fn hear_news(
    online: Res<Online>,
    parts: Res<Parts>,
    voices: Voices,
    mut news: MessageReader<OnlineNews>,
    mut speaker: Speaker,
) {
    let Some(round) = online.round() else {
        return news.clear();
    };
    let mut is_caught = false;
    for OnlineNews(item) in news.read() {
        let News::Round(effect) = item else { continue };
        match effect {
            Effect::Mode(HostPacket::ButtonState { state }) => match ButtonState::read(*state) {
                Some(ButtonState::Harmless) => {
                    speaker.play(STAGE_GOOD);
                }
                Some(ButtonState::Deadly) => {
                    speaker.play(STAGE_BAD);
                }
                _ => {}
            },
            Effect::Mode(HostPacket::ButtonNextPlayer { .. }) => {
                speaker.play(STAGE_NEXT);
                speaker.begin(Lasting::StageClock, Spot::At(Vec3::ZERO));
            }
            // `GameModeButtons.PlayerDied` `0x11C7C30`.
            Effect::Died {
                killer, direction, ..
            } => {
                speaker.end(Lasting::StageClock);
                // Whoever falls dies with a direction.
                is_caught |= *killer == NO_KILLER && *direction == Vec3::ZERO;
            }
            _ => {}
        }
    }
    let is_watched = round.mode.kind == ModeKind::RedLightGreenLight && online.is_host();
    if let Some(statue) = statue(&parts).filter(|_| is_caught && is_watched) {
        say_as(statue, HEAD, STATUE_ALARM, &voices, &mut speaker);
    }
}

/// Some things are never silent.
fn wake_up(parts: Res<Parts>, pieces: Query<(Entity, &Piece), Added<Piece>>, mut speaker: Speaker) {
    for (entity, piece) in &pieces {
        match parts.kind(piece.0) {
            Some(PartKind::Statue) => {
                let voice = speaker.play_from(STATUE_HUMS, Spot::With(entity, HEAD));
                if let Some(mut voice) = voice {
                    voice.insert(Hum);
                }
            }
            Some(PartKind::Boulder) => {
                speaker.play_with(BOULDER, entity);
            }
            _ => {}
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, (wake_up, hear, hear_news).chain().run_if(is_online));
}
