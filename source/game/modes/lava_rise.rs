//! 1:1 Floor is Lava / Lava Climb minigame (`level47` Lava climb, `level62` Lanky Lava, `level30` Lava Run).
//!
//! Smoothly raises the map's real `CrabLiquidMaterial` `MapLavaSurface` mesh upward while applying
//! rapid lethal burn damage (`38 HP/s`), red `DamageVignette`, and Steam `FireDamage` audio to any
//! contestant caught below the rising molten lava level.

use crate::{
    game::{
        bots::{BOT_GROUND_OFFSET, BotContestant},
        state::{
            ActiveModeRules, GameplayAudio, LobbySession, MatchEvent, MatchPhase, MatchState,
            PlayerVitals,
        },
    },
    map::MapLavaSurface,
};
use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::{player::controller::FpsController, settings::GameSettings};

const LAVA_BURN_DPS: f32 = 38.0;

/// Raise the map's real animated lava ocean and burn anyone submerged below `lava.current_y`.
#[allow(clippy::too_many_arguments)]
pub fn tick_lava_rise(
    time: Res<Time>,
    mut commands: Commands,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut lobby: ResMut<LobbySession>,
    mut vitals: ResMut<PlayerVitals>,
    mut ev_w: MessageWriter<MatchEvent>,
    player_q: Query<&Position, With<FpsController>>,
    mut bots_q: Query<(&mut BotContestant, &Transform), Without<MapLavaSurface>>,
    mut lava_q: Query<&mut Transform, With<MapLavaSurface>>,
) {
    let ActiveModeRules::LavaRise(mut lava) = match_state.rules.clone() else {
        return;
    };

    let dt = time.delta_secs().min(0.05);
    let playing = matches!(match_state.phase, MatchPhase::Playing { .. });

    if playing {
        lava.current_y = (lava.current_y + lava.rise_speed * dt).min(lava.max_y);
    }

    // Lift the map's real `CrabLiquidMaterial` lava ocean mesh to match `lava.current_y`
    let dy = lava.current_y - lava.start_y;
    for mut ltr in &mut lava_q {
        ltr.translation.y = dy;
    }

    if !playing {
        match_state.rules = ActiveModeRules::LavaRise(lava);
        return;
    }

    let master = settings.master_volume();
    let sfx_vol = settings.master_volume();
    lava.burn_sfx_timer = (lava.burn_sfx_timer - dt).max(0.0);

    // 1. Check local player lava contact
    if vitals.alive {
        if let Ok(p) = player_q.single() {
            let feet_y = p.0.y - 0.90;
            if feet_y <= lava.current_y + 0.35 {
                let died = vitals.apply_damage(LAVA_BURN_DPS * dt, "Lava");
                if lava.burn_sfx_timer <= 0.0 {
                    lava.burn_sfx_timer = 0.65;
                    audio.play(&mut commands, "fire_damage", 0.78 * sfx_vol, master);
                }
                if died {
                    lobby.mark_eliminated(0);
                    audio.play(&mut commands, "round_end", 0.65 * sfx_vol, master);
                    match_state.push_alert(
                        "ELIMINATED!",
                        "You were consumed by the rising lava",
                        [1.0, 0.28, 0.12],
                        3.2,
                    );
                    match_state.push_chat("You burned in the lava!", [1.0, 0.38, 0.18]);
                    ev_w.write(MatchEvent::Eliminated {
                        player_id: 0,
                        name: "You".into(),
                        reason: "Lava".into(),
                    });
                }
            }
        }
    }

    // 2. Check bot lava contact
    for (mut bot, tr) in &mut bots_q {
        if !bot.alive {
            continue;
        }
        let feet_y = tr.translation.y - BOT_GROUND_OFFSET;
        if feet_y <= lava.current_y + 0.35 {
            bot.hp = (bot.hp - LAVA_BURN_DPS * dt).max(0.0);
            if bot.hp <= 0.0 {
                bot.alive = false;
                lobby.mark_eliminated(bot.roster_id);
                match_state.push_chat(
                    format!("{} burned in the lava!", bot.name),
                    [1.0, 0.42, 0.22],
                );
                ev_w.write(MatchEvent::Eliminated {
                    player_id: bot.roster_id,
                    name: bot.name.clone(),
                    reason: "Lava".into(),
                });
            }
        }
    }

    match_state.rules = ActiveModeRules::LavaRise(lava);
}
