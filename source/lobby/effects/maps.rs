//! The sounds of the things in the maps.

use super::sounds::{
    BLOCK_FALLS, BLOCK_GROWS, BLOCK_LANDS, BOULDER, BURN, BUTTON_CLICKS, BUTTON_MOVES,
    GLASS_BREAKS, Lasting, PLATFORM_CRACKS, SLAB_FALLS, SLAB_LANDS, SLAB_LOWERS, STAGE_BAD,
    STAGE_GOOD, STAGE_NEXT, STATUE_ALARM, STATUE_GREEN, STATUE_HUMS, STATUE_RED, STATUE_TURNS,
    STONE_BREAKS, Sound, Speaker, TILE,
};
use crate::{
    lobby::is_online,
    map::explorer::ActiveMap,
    sound::placed::{Spot, Voice},
};
use bevy::prelude::*;
use fps_controller::{
    net::{
        client::News,
        facts::ButtonState,
        packet::{HostPacket, ModeState},
        round::Effect,
        tables::ModeKind,
    },
    online::{
        MapCue, Online, OnlineNews,
        level::{PartKind, Parts, Piece},
        modes::stage::StageButton,
    },
};

/// Maps whose Stepping Stones are of glass. All others are of ice or rock.
const GLASS_MAPS: [u32; 2] = [5, 45];
/// The source of a falling block is high above it.
const ABOVE_A_BLOCK: Vec3 = Vec3::new(0.0, 75.0, 0.0);
/// Where the statue hums, seen from its feet.
const HEAD: Vec3 = Vec3::new(0.19, 3.27, 0.6);

/// A block has one source for all of its sounds, and each sound cuts off the last one.
#[derive(Component)]
struct OfBlock(Entity);

/// The endless hum of the statue.
#[derive(Component)]
struct Hum;

fn say_as_block(
    speaker: &mut Speaker,
    voices: &Query<(Entity, &OfBlock)>,
    block: Entity,
    sound: Sound,
) {
    for (voice, _) in voices.iter().filter(|(_, of)| of.0 == block) {
        speaker.stop(voice);
    }
    if let Some(mut voice) = speaker.play_from(sound, Spot::With(block, ABOVE_A_BLOCK)) {
        voice.insert(OfBlock(block));
    }
}

/// `RedLightStatue`: `RedLight` `0x1450BD0` and `GreenLight` `0x1450AE0`.
fn turn_statue(
    red: bool,
    parts: &Parts,
    hums: &mut Query<&mut Voice, With<Hum>>,
    speaker: &mut Speaker,
) {
    for mut hum in hums {
        hum.pauses = red;
    }
    let Some(head) = statue(parts) else { return };
    speaker.play_from(if red { STATUE_RED } else { STATUE_GREEN }, head);
    speaker.play_from(STATUE_TURNS, head);
    if red {
        speaker.begin(Lasting::Scan, head);
    } else {
        speaker.end(Lasting::Scan);
    }
}

fn statue(parts: &Parts) -> Option<Spot> {
    let part = parts.find(|kind| kind == PartKind::Statue)?;
    Some(Spot::With(parts.entity(part)?, HEAD))
}

fn hear(
    mut cues: MessageReader<MapCue>,
    (map, parts): (Res<ActiveMap>, Res<Parts>),
    buttons: Query<&GlobalTransform, With<StageButton>>,
    blocks: Query<(Entity, &OfBlock)>,
    mut hums: Query<&mut Voice, With<Hum>>,
    mut speaker: Speaker,
) {
    for cue in cues.read() {
        match *cue {
            MapCue::Siren { on } => speaker.keep(Lasting::Siren, on),
            MapCue::StoneBroken { place } => {
                let is_glass = GLASS_MAPS.contains(&map.id);
                speaker.play_at(if is_glass { GLASS_BREAKS } else { STONE_BREAKS }, place);
            }
            MapCue::TileTouched => {
                speaker.play(TILE);
            }
            MapCue::PlatformCracks { place } => {
                speaker.play_at(PLATFORM_CRACKS, place);
            }
            MapCue::PlatformBroken { pose } => {
                speaker.play_at(STONE_BREAKS, pose.translation);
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
            MapCue::SlabLands { slab, .. } => {
                speaker.play_with(SLAB_LANDS, slab);
            }
            MapCue::BlockGrows { block } => {
                say_as_block(&mut speaker, &blocks, block, BLOCK_GROWS);
            }
            MapCue::BlockFalls { block } => {
                say_as_block(&mut speaker, &blocks, block, BLOCK_FALLS);
            }
            MapCue::BlockLands { block, .. } => {
                say_as_block(&mut speaker, &blocks, block, BLOCK_LANDS);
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
                turn_statue(red, &parts, &mut hums, &mut speaker);
            }
            // The original has no sound for it but that of the push.
            MapCue::Bounced { .. } => {}
        }
    }
}

/// `StageController` and `GameModeButtons`; the alarm of the statue is only heard by the host
/// (`GameModeRedLight.OnRoundOver` `0x1180200`).
fn hear_news(
    online: Res<Online>,
    parts: Res<Parts>,
    mut news: MessageReader<OnlineNews>,
    mut speaker: Speaker,
) {
    let Some(round) = online.round() else {
        return news.clear();
    };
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
            Effect::Died { .. } => {
                speaker.end(Lasting::StageClock);
                let is_caught = round.mode.kind == ModeKind::RedLightGreenLight
                    && round.phase() == ModeState::Ended
                    && online.is_host();
                if let Some(head) = statue(&parts).filter(|_| is_caught) {
                    speaker.play_from(STATUE_ALARM, head);
                }
            }
            _ => {}
        }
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
