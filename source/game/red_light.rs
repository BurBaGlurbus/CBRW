//! 1:1 Red Light Green Light mode & authoritative match round controller.
//!
//! Spawns the giant `StatueFinal` doll on `level3` (Desert) and `level4` (Plains) at Steam's exact
//! coordinates using our 26-bone skinned player rig, rotates its `Head` bone 180° with Steam's
//! `StatueTurn`, `GreenLight`, and `RedLight` audio clips, snipes moving runners, detects `SafeZone`
//! crossings, and transitions seamlessly to `AppMode::WinScreen` when a round finishes.

use crate::{
    AppMode,
    effect::vfx::SpawnVfx,
    game::{
        bots::{BotContestant, GameMatchEntity, sample_ground_y, spawn_sniper_tracer},
        state::{
            ActiveModeRules, GameplayAudio, MatchPhase, MatchState, PlayerVitals, RlglArenaSpec,
            RlglTransition, SpectatorState, is_red_light_violation, step_red_light_cycle,
        },
    },
    ui::{
        fade::{FadeState, TransitionTarget},
        win_screen::WinBannerConfig,
    },
    world::models::{HumanoidAnimPlayer, ModelsAssets, spawn_animated_player},
};
use avian3d::prelude::*;
use bevy::{mesh::skinning::SkinnedMeshInverseBindposes, prelude::*};
use fps_controller::{
    player::controller::{FpsController, FpsInput, damage_shake},
    settings::GameSettings,
};

/// Marker for the Giant Red Light Green Light Doll (`StatueFinal`).
#[derive(Component)]
pub struct GiantStatueDoll {
    pub head_joint: Entity,
    pub base_head_rot: Quat,
}

/// Glowing red eye orbs attached to the doll's head during Red Light scanning.
#[derive(Component)]
pub struct DollScanEye;

/// Spawn the Giant Red Light Green Light Doll (`StatueFinal`) at Steam's exact arena coordinates.
#[allow(clippy::too_many_arguments)]
pub fn spawn_giant_doll(
    commands: &mut Commands,
    models: &mut ModelsAssets,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    inv_binds: &mut Assets<SkinnedMeshInverseBindposes>,
    spatial: &SpatialQuery,
    arena: &RlglArenaSpec,
) {
    let raw_pos = Vec3::from_array(arena.statue_pos);
    let ground_y = sample_ground_y(spatial, raw_pos.x, raw_pos.y, raw_pos.z);
    let base_pos = Vec3::new(raw_pos.x, ground_y, raw_pos.z);
    // Body faces away from runners (+Z = toward tree -> yaw PI faces -Z tree, yaw 0 faces +Z runners).
    // In Bevy coords, spawn is at +Z (~+60) and tree/finish is at -Z (~-139), so yaw = PI faces the tree.
    let body_rot = Quat::from_rotation_y(std::f32::consts::PI);

    // Classic Doll outfit palette measured from level4 StatueFinal SMRs (`Shirt` cream, `Pants` warm)
    let root = spawn_animated_player(
        commands,
        models,
        meshes,
        materials,
        images,
        inv_binds,
        base_pos,
        body_rot,
        "Idle2",
        "Hair0",
        Some([0.92, 0.72, 0.24]),
    );

    // Scale to Steam's `StatueFinal` giant height (~12.9m tall -> ~5.2x human rig)
    commands.entity(root).insert((
        GameMatchEntity,
        Transform::from_translation(base_pos)
            .with_rotation(body_rot)
            .with_scale(Vec3::splat(arena.statue_scale)),
        GiantStatuePending,
    ));
}

#[derive(Component)]
pub struct GiantStatuePending;

/// Attach glowing red scanning eyes & register `GiantStatueDoll` once `HumanoidAnimPlayer` is ready.
pub fn finalize_giant_doll(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    pending: Query<(Entity, &HumanoidAnimPlayer), With<GiantStatuePending>>,
    transforms: Query<&Transform>,
) {
    for (root, anim) in &pending {
        let base_head_rot = transforms
            .get(anim.head_joint)
            .map(|t| t.rotation)
            .unwrap_or(Quat::IDENTITY);
        let eye_mesh = meshes.add(Sphere::new(0.055));
        let eye_mat = mats.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.08, 0.08),
            emissive: LinearRgba::rgb(12.0, 0.4, 0.2),
            unlit: true,
            ..default()
        });
        // Attach left & right glowing eyes to the doll's Head bone (hidden during Green Light)
        commands.entity(anim.head_joint).with_children(|head| {
            for sx in [-0.075_f32, 0.075] {
                head.spawn((
                    GameMatchEntity,
                    DollScanEye,
                    Mesh3d(eye_mesh.clone()),
                    MeshMaterial3d(eye_mat.clone()),
                    Transform::from_xyz(sx, 0.14, 0.15),
                    Visibility::Hidden,
                ));
            }
        });
        commands
            .entity(root)
            .remove::<GiantStatuePending>()
            .insert(GiantStatueDoll {
                head_joint: anim.head_joint,
                base_head_rot,
            });
    }
}

/// Apply the doll's smooth 180-degree head turn AFTER `tick_humanoid_animations` each frame!
pub fn animate_giant_doll_head(
    match_state: Res<MatchState>,
    dolls: Query<&GiantStatueDoll>,
    mut head_tfs: Query<&mut Transform>,
    mut eyes: Query<&mut Visibility, With<DollScanEye>>,
) {
    let ActiveModeRules::RedLightGreenLight(rl) = &match_state.rules else {
        return;
    };
    let show_eyes = rl.is_red_visual();
    for mut vis in &mut eyes {
        *vis = if show_eyes {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    for doll in &dolls {
        if let Ok(mut tf) = head_tfs.get_mut(doll.head_joint) {
            tf.rotation = doll.base_head_rot * Quat::from_rotation_y(rl.doll_head_yaw);
        }
    }
}

/// Authoritative match state machine tick: Freeze countdown -> Active Play -> Red/Green cycles -> RoundOver -> WinScreen.
#[allow(clippy::too_many_arguments)]
pub fn tick_match_loop(
    time: Res<Time>,
    mut commands: Commands,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut vitals: ResMut<PlayerVitals>,
    mut spectator: ResMut<SpectatorState>,
    mut winner_res: ResMut<WinBannerConfig>,
    mut fade: ResMut<FadeState>,
    mut vfx: MessageWriter<SpawnVfx>,
    mut player_q: Query<(
        &Transform,
        &LinearVelocity,
        &mut FpsController,
        &mut FpsInput,
    )>,
    mut bots_q: Query<(&Transform, &mut BotContestant)>,
) {
    if !match_state.is_active() {
        return;
    }
    let dt = time.delta_secs().min(0.05);

    // Decay HUD alert, chat ages, and hit/damage flashes
    if let Some(alert) = &mut match_state.alert {
        alert.remaining -= dt;
        if alert.remaining <= 0.0 {
            match_state.alert = None;
        }
    }
    for entry in &mut match_state.chat_log {
        entry.age += dt;
    }
    vitals.damage_flash = (vitals.damage_flash - dt * 2.2).max(0.0);
    vitals.hitmarker_flash = (vitals.hitmarker_flash - dt * 4.5).max(0.0);

    // Sync alive/safe counts across local player + all bots
    let mut alive_total = if vitals.alive { 1u32 } else { 0u32 };
    let mut safe_total = if vitals.alive && vitals.safe {
        1u32
    } else {
        0u32
    };
    let mut total_players = 1u32;
    let mut surviving_name = if vitals.alive {
        "You".to_string()
    } else {
        String::new()
    };
    for (_, bot) in &bots_q {
        total_players += 1;
        if bot.alive {
            alive_total += 1;
            if surviving_name.is_empty() {
                surviving_name = bot.name.clone();
            }
            if bot.safe {
                safe_total += 1;
            }
        }
    }
    match_state.alive_count = alive_total;
    match_state.safe_count = safe_total;
    match_state.total_count = total_players;

    let vol = settings.master_volume();

    match match_state.phase.clone() {
        MatchPhase::Inactive => {}
        MatchPhase::Freeze { remaining } => {
            // Freeze player movement cleanly during the 5-second start countdown
            for (_, _, _, mut inp) in &mut player_q {
                inp.frozen = true;
            }
            let next = remaining - dt;
            if next <= 0.0 {
                for (_, _, _, mut inp) in &mut player_q {
                    inp.frozen = false;
                }
                let round_secs = match &match_state.rules {
                    ActiveModeRules::RedLightGreenLight(_) => 120.0,
                    _ => 90.0,
                };
                match_state.phase = MatchPhase::Playing {
                    remaining: round_secs,
                };
                audio.play(&mut commands, "round_start", 0.65, vol);
                if matches!(match_state.rules, ActiveModeRules::RedLightGreenLight(_)) {
                    audio.play(&mut commands, "green_light", 0.72, vol);
                    match_state.push_alert(
                        "GREEN LIGHT!",
                        "Run to the finish line behind the Giant Doll",
                        [0.24, 0.94, 0.42],
                        2.6,
                    );
                } else {
                    match_state.push_alert(
                        "ROUND STARTED!",
                        "Punch, shove, and outlast every other player",
                        [0.28, 0.84, 1.0],
                        2.6,
                    );
                }
                match_state.push_chat("Round started!", [0.35, 0.92, 1.0]);
            } else {
                let prev_sec = remaining.ceil() as i32;
                let cur_sec = next.ceil() as i32;
                if cur_sec != prev_sec || match_state.alert.is_none() {
                    match_state.push_alert(
                        format!("STARTING IN {}", cur_sec.max(1)),
                        "Get ready to move!",
                        [1.0, 0.88, 0.25],
                        1.1,
                    );
                }
                match_state.phase = MatchPhase::Freeze { remaining: next };
            }
        }
        MatchPhase::Playing { remaining } => {
            for (_, _, _, mut inp) in &mut player_q {
                inp.frozen = !vitals.alive;
            }
            let next_rem = (remaining - dt).max(0.0);

            // Step Red Light Green Light light cycles & local player checks
            let mut rl_transition = None;
            let mut rl_snapshot = None;
            if let ActiveModeRules::RedLightGreenLight(rl) = &mut match_state.rules {
                let next_g = 2.8 + fastrand::f32() * 2.8;
                let next_r = 2.1 + fastrand::f32() * 1.8;
                rl_transition = step_red_light_cycle(rl, dt, next_g, next_r);
                rl_snapshot = Some(rl.clone());
            }

            if let Some(tr) = rl_transition {
                match tr {
                    RlglTransition::TurnToRed => {
                        audio.play(&mut commands, "statue_turn", 0.60, vol);
                    }
                    RlglTransition::RedActive => {
                        audio.play(&mut commands, "red_light", 0.78, vol);
                        match_state.push_alert("RED LIGHT!", "DON'T MOVE!", [1.0, 0.22, 0.22], 2.2);
                    }
                    RlglTransition::TurnToGreen => {
                        audio.play(&mut commands, "statue_turn", 0.48, vol);
                    }
                    RlglTransition::GreenActive => {
                        audio.play(&mut commands, "green_light", 0.72, vol);
                        match_state.push_alert("GREEN LIGHT!", "GO!", [0.24, 0.96, 0.44], 1.8);
                    }
                }
            }

            // Check local player SafeZone & Red Light violation (skip during noclip exploration)
            if let Some(rl) = &rl_snapshot {
                if vitals.alive {
                    if let Ok((ptf, pvel, mut pctrl, _)) = player_q.single_mut() {
                        if !pctrl.noclip {
                            if rl.is_pos_safe(ptf.translation) && !vitals.safe {
                                vitals.safe = true;
                                vfx.write(SpawnVfx::at(
                                    "ScoreVisuals",
                                    ptf.translation + Vec3::Y * 1.6,
                                ));
                                match_state.push_alert(
                                    "YOU ARE SAFE!",
                                    "You crossed the finish line!",
                                    [0.24, 0.96, 0.56],
                                    3.2,
                                );
                                match_state
                                    .push_chat("You reached the finish line!", [0.32, 0.98, 0.56]);
                            } else {
                                let hspeed = Vec2::new(pvel.x, pvel.z).length();
                                if is_red_light_violation(rl, hspeed, ptf.translation) {
                                    let eye = rl.statue_pos + Vec3::new(0.0, 9.8, 0.0);
                                    spawn_sniper_tracer(
                                        &mut commands,
                                        eye,
                                        ptf.translation + Vec3::Y * 1.1,
                                    );
                                    audio.play(&mut commands, "ar_shot", 0.62, vol);
                                    audio.play(&mut commands, "bullet_hit", 0.75, vol);
                                    damage_shake(&mut pctrl, 1.0);
                                    vfx.write(SpawnVfx::at("ExplodedPlayer", ptf.translation));
                                    vitals.apply_damage(999.0, "Caught moving on Red Light");
                                    spectator.active = true;
                                    match_state.push_alert(
                                        "ELIMINATED!",
                                        "You moved during Red Light - Spectating",
                                        [1.0, 0.22, 0.22],
                                        4.0,
                                    );
                                    match_state.push_chat(
                                        "You were eliminated by Red Light!",
                                        [1.0, 0.30, 0.30],
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // Round completion checks
            let mut end_round = false;
            if next_rem <= 0.0 {
                // Time expired! In Red Light Green Light, eliminate anyone not safe.
                if let Some(rl) = &rl_snapshot {
                    if vitals.alive && !vitals.safe {
                        vitals.apply_damage(999.0, "Ran out of time");
                        spectator.active = true;
                    }
                    for (btf, mut bot) in &mut bots_q {
                        if bot.alive && !bot.safe && !rl.is_pos_safe(btf.translation) {
                            bot.alive = false;
                            bot.death_collapse = 0.01;
                            vfx.write(SpawnVfx::at("ExplodedPlayer", btf.translation + Vec3::Y));
                        }
                    }
                }
                end_round = true;
            } else if rl_snapshot.is_some() {
                // RLGL ends early once every living player is safe, or nobody is left alive
                if alive_total == 0 || (alive_total > 0 && safe_total == alive_total) {
                    end_round = true;
                }
            } else if alive_total <= 1 {
                end_round = true;
            }

            if end_round {
                audio.play(&mut commands, "round_end", 0.72, vol);
                let local_won = vitals.alive && (rl_snapshot.is_none() || vitals.safe);
                let winner_name = if local_won {
                    "You".to_string()
                } else if !surviving_name.is_empty() {
                    surviving_name
                } else {
                    "Nobody".to_string()
                };
                winner_res.winner_name = winner_name.clone();
                winner_res.prize_text = if local_won {
                    "Won $1,000,000!".to_string()
                } else {
                    format!("{} won the match!", winner_name)
                };
                match_state.push_alert(
                    if local_won {
                        "ROUND WON!"
                    } else {
                        "ROUND OVER!"
                    },
                    format!("Winner: {} - heading to Victory Screen...", winner_name),
                    if local_won {
                        [1.0, 0.88, 0.24]
                    } else {
                        [0.95, 0.38, 0.32]
                    },
                    4.5,
                );
                match_state.phase = MatchPhase::RoundOver {
                    remaining: 4.2,
                    winner_name,
                    local_won,
                };
            } else {
                match_state.phase = MatchPhase::Playing {
                    remaining: next_rem,
                };
            }
        }
        MatchPhase::RoundOver {
            remaining,
            winner_name,
            local_won,
        } => {
            let next = remaining - dt;
            if next <= 0.0 && !match_state.transitioned_to_win && !match_state.preview_capture {
                match_state.transitioned_to_win = true;
                fade.start_transition(TransitionTarget::Mode(AppMode::WinScreen));
            } else {
                match_state.phase = MatchPhase::RoundOver {
                    remaining: next.max(0.0),
                    winner_name,
                    local_won,
                };
            }
        }
    }
}
