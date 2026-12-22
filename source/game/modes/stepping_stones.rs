//! 1:1 Stepping Stones / Glass Bridge minigame (`level5` Glass Jump & `level45` Small Glass Jump).
//!
//! Measured directly from `Crab Game_Data`:
//! - `level5`: 8 rows x 2 `GlassBreakable` panels (`6.0 x 0.12 x 4.0 m` at `y = 10.01`, `x = -8.25 / +0.25`, `z = -22..-92`)
//! - `level45`: 3 rows x 2 `GlassBreakable` panels (`6.0 x 0.12 x 4.0 m` at `y = 10.01`, `x = -4.80 / +3.70`, `z = +9.1, -0.9, -10.9`)
//! - Each row has exactly 1 solid glass panel and 1 fragile panel that shatters with Steam `GlassBreak` SFX on contact.

use crate::{
    effect::vfx::SpawnVfx,
    game::{
        bots::{BOT_GROUND_OFFSET, BotContestant, GameMatchEntity},
        state::{
            ActiveModeRules, GameplayAudio, LobbySession, MatchEvent, MatchPhase, MatchState,
            PlayerVitals, SteppingStonesState,
        },
    },
};
use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::{player::controller::FpsController, settings::GameSettings};

#[derive(Component, Clone, Copy, Debug)]
pub struct GlassTile {
    pub row: usize,
    pub side: usize, // 0 = left, 1 = right
    pub solid: bool,
    pub center: Vec3,
    pub half_extents: Vec3,
}

/// Spawn all interactive glass bridge tiles for the active Stepping Stones arena.
pub fn spawn_glass_bridge(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    ss: &SteppingStonesState,
) {
    let tile_mesh = meshes.add(Cuboid::new(ss.tile_size.x, ss.tile_size.y, ss.tile_size.z));
    // Crisp translucent Crab Game glass look (visually identical for solid & fragile panels!)
    let glass_mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.68, 0.88, 0.98, 0.48),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 0.12,
        metallic: 0.05,
        cull_mode: None,
        ..default()
    });
    let half = ss.tile_size * 0.5;

    for (row, &z) in ss.row_zs.iter().enumerate() {
        for side in 0..2usize {
            let x = if side == 0 { ss.left_x } else { ss.right_x };
            let center = Vec3::new(x, ss.tile_y, z);
            let solid = ss.is_tile_solid(row, side);
            commands.spawn((
                GameMatchEntity,
                GlassTile {
                    row,
                    side,
                    solid,
                    center,
                    half_extents: half,
                },
                Mesh3d(tile_mesh.clone()),
                MeshMaterial3d(glass_mat.clone()),
                Transform::from_translation(center),
                RigidBody::Static,
                Collider::cuboid(ss.tile_size.x, ss.tile_size.y, ss.tile_size.z),
                Friction::ZERO,
            ));
        }
    }
}

fn is_stepping_on(feet_pos: Vec3, tile: &GlassTile) -> bool {
    (feet_pos.x - tile.center.x).abs() <= tile.half_extents.x + 0.15
        && (feet_pos.z - tile.center.z).abs() <= tile.half_extents.z + 0.15
        && (feet_pos.y - tile.center.y).abs() <= 0.95
}

/// Shatter fragile glass panels on contact, track finish-platform arrivals, and eliminate fallers.
#[allow(clippy::too_many_arguments)]
pub fn tick_stepping_stones(
    mut commands: Commands,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut lobby: ResMut<LobbySession>,
    mut vitals: ResMut<PlayerVitals>,
    mut vfx_w: MessageWriter<SpawnVfx>,
    mut ev_w: MessageWriter<MatchEvent>,
    player_q: Query<&Position, With<FpsController>>,
    mut bots_q: Query<(&mut BotContestant, &Transform)>,
    tiles_q: Query<(Entity, &GlassTile)>,
) {
    if !matches!(match_state.phase, MatchPhase::Playing { .. }) {
        return;
    }
    let ActiveModeRules::SteppingStones(mut ss) = match_state.rules.clone() else {
        return;
    };

    let master = settings.master_volume();
    let sfx_vol = settings.master_volume();

    // Collect feet positions of alive player + alive bots
    let player_pos = player_q.single().ok().map(|p| p.0);
    let player_feet = player_pos.map(|p| p - Vec3::Y * 0.95);

    // 1. Check glass tile shatters
    let mut shattered_any: Vec<(Entity, usize, usize, Vec3)> = Vec::new();
    for (ent, tile) in &tiles_q {
        if tile.solid {
            continue;
        }
        let mut stepped = false;
        if vitals.alive {
            if let Some(pf) = player_feet {
                if is_stepping_on(pf, tile) {
                    stepped = true;
                }
            }
        }
        if !stepped {
            for (bot, tr) in &bots_q {
                if bot.alive {
                    let bf = tr.translation - Vec3::Y * BOT_GROUND_OFFSET;
                    if is_stepping_on(bf, tile) {
                        stepped = true;
                        break;
                    }
                }
            }
        }
        if stepped {
            shattered_any.push((ent, tile.row, tile.side, tile.center));
        }
    }

    for (ent, row, side, pos) in shattered_any {
        commands.entity(ent).despawn();
        if let Some(flags) = ss.row_shattered.get_mut(row) {
            flags[side] = true;
        }
        audio.play(&mut commands, "glass_break", 0.85 * sfx_vol, master);
        vfx_w.write(SpawnVfx::at("SnowballHitFx", pos + Vec3::Y * 0.25));
        ev_w.write(MatchEvent::GlassShattered { row, side });
    }

    // 2. Check finish-line safety & fall elimination for local player
    if vitals.alive {
        if let Some(p) = player_pos {
            if !vitals.safe && ss.is_pos_safe(p) {
                vitals.safe = true;
                match_state.push_alert(
                    "SAFE!",
                    "You crossed the glass bridge!",
                    [0.24, 0.94, 0.42],
                    2.6,
                );
                match_state.push_chat("You reached the finish platform!", [0.35, 1.0, 0.50]);
            } else if p.y < ss.fall_kill_y {
                vitals.apply_damage(999.0, "Fell through Glass");
                lobby.mark_eliminated(0);
                audio.play(&mut commands, "round_end", 0.65 * sfx_vol, master);
                match_state.push_alert(
                    "ELIMINATED!",
                    "You fell through a fragile glass panel",
                    [1.0, 0.22, 0.22],
                    3.2,
                );
                match_state.push_chat("You fell through the glass!", [1.0, 0.35, 0.35]);
                ev_w.write(MatchEvent::Eliminated {
                    player_id: 0,
                    name: "You".into(),
                    reason: "Glass Fall".into(),
                });
            }
        }
    }

    // 3. Check finish-line safety & fall elimination for bots
    for (mut bot, tr) in &mut bots_q {
        if !bot.alive {
            continue;
        }
        if !bot.safe && ss.is_pos_safe(tr.translation) {
            bot.safe = true;
            match_state.push_chat(
                format!("{} crossed the glass bridge!", bot.name),
                [0.45, 0.95, 0.55],
            );
        } else if tr.translation.y < ss.fall_kill_y {
            bot.alive = false;
            bot.hp = 0.0;
            lobby.mark_eliminated(bot.roster_id);
            match_state.push_chat(
                format!("{} fell through the glass!", bot.name),
                [1.0, 0.42, 0.42],
            );
            ev_w.write(MatchEvent::Eliminated {
                player_id: bot.roster_id,
                name: bot.name.clone(),
                reason: "Glass Fall".into(),
            });
        }
    }

    match_state.rules = ActiveModeRules::SteppingStones(ss);
}
