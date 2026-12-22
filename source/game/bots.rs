//! Animated Crab Game bot participants built on the 26-bone GPU-skinned player rig (`world::models`).
//!
//! 1:1 Steam parity:
//! - Player model forward axis in Bevy is `-Z` (measured from `Jaw_lower.z = -0.407` after Unity Z-mirror),
//!   so `yaw_facing(dx, dz) = (-dx).atan2(-dz)` faces characters cleanly toward their movement direction!
//! - Feet/shoes sit at `y = -0.97 m` below `spawn_animated_player`'s root, so `BOT_GROUND_OFFSET = 0.97`
//!   grounds every bot's shoes flush on top of the terrain instead of sinking into the grass.
//! - Every bot wears Steam's authentic blue tracksuit with crisp white stripes (`outfit_color = None`,
//!   `Hair0`), matching `ss_01`, `ss_10`, `ss_13`, and `ref_08`.
//! - Running bots kick up small white footstep dust puffs behind their feet just like `ss_10`.

use crate::{
    effect::vfx::SpawnVfx,
    game::state::{
        ActiveModeRules, GameplayAudio, MatchPhase, MatchState, RosterPlayer,
        is_red_light_violation,
    },
    world::models::{HumanoidAnimPlayer, ModelsAssets, spawn_animated_player},
};
use avian3d::prelude::*;
use bevy::{light::NotShadowCaster, mesh::skinning::SkinnedMeshInverseBindposes, prelude::*};
use fps_controller::{player::controller::FpsController, settings::GameSettings};

/// Vertical offset from ground surface to `spawn_animated_player` root so shoes sit flush on terrain.
/// Derived from `models.json` rig: `model_root.y (0.39) + Foot/Shoes bottom (-1.36) = -0.97 m`.
pub const BOT_GROUND_OFFSET: f32 = 0.97;

/// Compute Y-rotation so a Crab Game character (whose local face/front is `-Z` in Bevy) faces `(dx, dz)`.
#[inline]
pub fn yaw_facing(dx: f32, dz: f32) -> f32 {
    (-dx).atan2(-dz)
}

/// Marker for all entities spawned by an active match (bots, doll, scoreboards, pickups, lasers, HUD).
#[derive(Component)]
pub struct GameMatchEntity;

/// Animated bot contestant component.
#[derive(Component)]
pub struct BotContestant {
    pub roster_id: u32,
    pub name: String,
    pub hp: f32,
    pub alive: bool,
    pub safe: bool,
    pub velocity: Vec3,
    pub yaw: f32,
    pub lane_x: f32,
    pub base_speed: f32,
    /// Reaction lag on Red Light (`0.12..0.72 s`) so most bots stop in time while a few slip up.
    pub reaction_delay: f32,
    pub red_timer: f32,
    pub hit_stun: f32,
    pub death_collapse: f32,
    pub dust_timer: f32,
    pub wander_timer: f32,
    pub wander_dir: Vec2,
    pub glass_row: usize,
    pub glass_choice: usize,
    pub current_anim: &'static str,
}

const BOT_NAMES: [&str; 11] = [
    "Karlson", "Jeff", "Billy", "Muck", "Dani", "Milkman", "Bean", "Bonk", "Crab", "Pogchamp",
    "Sussy",
];

/// Raycast downward against the map's static colliders to place a bot cleanly on the ground.
/// Returns `None` when over an open pit (such as a shattered Stepping Stones glass panel).
pub fn try_sample_ground_y(spatial: &SpatialQuery, x: f32, start_y: f32, z: f32) -> Option<f32> {
    let origin = Vec3::new(x, start_y + 18.0, z);
    spatial
        .cast_ray(
            origin,
            Dir3::NEG_Y,
            64.0,
            true,
            &SpatialQueryFilter::default(),
        )
        .map(|hit| origin.y - hit.distance)
}

/// Raycast downward against the map's static colliders to place a bot cleanly on the ground.
pub fn sample_ground_y(spatial: &SpatialQuery, x: f32, start_y: f32, z: f32) -> f32 {
    try_sample_ground_y(spatial, x, start_y, z).unwrap_or(start_y)
}

/// Line-of-sight check from the Giant Doll's eyes to a contestant's chest (rocks/walls block sight, 1:1!).
pub fn has_doll_line_of_sight(spatial: &SpatialQuery, doll_eye: Vec3, target_chest: Vec3) -> bool {
    let delta = target_chest - doll_eye;
    let dist = delta.length();
    if dist < 1.0 {
        return true;
    }
    let Ok(dir) = Dir3::new(delta / dist) else {
        return true;
    };
    match spatial.cast_ray(
        doll_eye,
        dir,
        dist - 0.85,
        true,
        &SpatialQueryFilter::default(),
    ) {
        Some(hit) => hit.distance >= dist - 1.2,
        None => true,
    }
}

/// Spawn surviving tournament bots (or all 11 default bots in standalone mode) in authentic blue tracksuits!
#[allow(clippy::too_many_arguments)]
pub fn spawn_match_bots(
    commands: &mut Commands,
    models: &mut ModelsAssets,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    inv_binds: &mut Assets<SkinnedMeshInverseBindposes>,
    spatial: &SpatialQuery,
    spawn_center: Vec3,
    is_rlgl: bool,
    is_glass: bool,
    preview_spread: bool,
    roster_bots: Option<&[RosterPlayer]>,
) -> u32 {
    let entries: Vec<(u32, String, String, Option<[f32; 3]>)> = if let Some(rb) = roster_bots {
        rb.iter()
            .filter(|p| !p.is_local && p.alive)
            .map(|p| (p.id, p.name.clone(), p.hair_key.clone(), p.outfit_color))
            .collect()
    } else {
        BOT_NAMES
            .iter()
            .enumerate()
            .map(|(i, &n)| ((i + 1) as u32, n.to_string(), "Hair0".to_string(), None))
            .collect()
    };
    let count = entries.len();
    for (idx, (roster_id, name, hair_key, outfit_color)) in entries.into_iter().enumerate() {
        let col = (idx % 6) as f32 - 2.5;
        let row = (idx / 6) as f32;
        let (x, z, yaw) = if is_rlgl {
            if preview_spread {
                // Arrange bots across the Plains grass ahead of the camera, just like Steam's `ss_10`!
                const PREVIEW_POSITIONS: [(f32, f32); 11] = [
                    (-0.6, -9.5),
                    (2.8, -8.5),
                    (-5.8, -19.0),
                    (4.5, -24.0),
                    (-2.5, -30.0),
                    (14.0, -26.0),
                    (-10.5, -38.0),
                    (7.5, -42.0),
                    (-1.5, -52.0),
                    (11.0, -56.0),
                    (-8.0, -64.0),
                ];
                let (ox, oz) = PREVIEW_POSITIONS[idx % PREVIEW_POSITIONS.len()];
                (
                    spawn_center.x + ox,
                    spawn_center.z - 18.0 + oz,
                    yaw_facing(0.0, -1.0),
                )
            } else {
                let x = spawn_center.x + col * 5.0 + (fastrand::f32() - 0.5) * 1.4;
                let z = spawn_center.z - 3.5 - row * 3.8 + (fastrand::f32() - 0.5) * 1.2;
                (x, z, yaw_facing(0.0, -1.0))
            }
        } else if is_glass {
            let x = spawn_center.x + col * 2.1;
            let z = spawn_center.z - 1.5 - row * 2.2;
            (x, z, yaw_facing(0.0, -1.0))
        } else {
            let ang = (idx as f32 / count.max(1) as f32) * std::f32::consts::TAU;
            let rad = 5.5 + (idx % 3) as f32 * 2.2;
            (
                spawn_center.x + ang.cos() * rad,
                spawn_center.z + ang.sin() * rad,
                yaw_facing(-ang.cos(), -ang.sin()),
            )
        };
        let ground_y = sample_ground_y(spatial, x, spawn_center.y, z);
        let pos = Vec3::new(x, ground_y + BOT_GROUND_OFFSET, z);
        let initial_clip = if preview_spread { "Running" } else { "Idle2" };

        let root = spawn_animated_player(
            commands,
            models,
            meshes,
            materials,
            images,
            inv_binds,
            pos,
            Quat::from_rotation_y(yaw),
            initial_clip,
            &hair_key,
            outfit_color,
        );

        let reaction_delay = if idx % 4 == 1 {
            0.48 + fastrand::f32() * 0.24
        } else {
            0.12 + fastrand::f32() * 0.24
        };

        commands.entity(root).insert((
            GameMatchEntity,
            BotContestant {
                roster_id,
                name,
                hp: 100.0,
                alive: true,
                safe: false,
                velocity: Vec3::ZERO,
                yaw,
                lane_x: x,
                base_speed: 8.6 + fastrand::f32() * 3.2,
                reaction_delay,
                red_timer: 0.0,
                hit_stun: 0.0,
                death_collapse: 0.0,
                dust_timer: fastrand::f32() * 0.14,
                wander_timer: 0.5 + fastrand::f32() * 1.5,
                wander_dir: Vec2::new(-yaw.sin(), -yaw.cos()),
                glass_row: 0,
                glass_choice: (idx + fastrand::usize(0..2)) % 2,
                current_anim: initial_clip,
            },
        ));
    }
    count as u32
}

/// Apply damage + knockback impulse to a bot; returns `true` if this killed the bot.
pub fn damage_bot(
    bot: &mut BotContestant,
    damage: f32,
    impulse: Vec3,
    attacker_label: &str,
    match_state: &mut MatchState,
    pos: Vec3,
    vfx: &mut MessageWriter<SpawnVfx>,
) -> bool {
    if !bot.alive {
        return false;
    }
    bot.hp = (bot.hp - damage).max(0.0);
    bot.velocity += impulse;
    bot.hit_stun = 0.48;
    if bot.hp <= 0.0 {
        bot.alive = false;
        bot.death_collapse = 0.01;
        vfx.write(SpawnVfx::at("ExplodedPlayer", pos + Vec3::Y * 0.4));
        match_state.push_chat(
            format!("{} was eliminated by {}", bot.name, attacker_label),
            [0.98, 0.34, 0.34],
        );
        true
    } else {
        vfx.write(SpawnVfx::at("BulletHitPlayer", pos + Vec3::Y * 0.4));
        false
    }
}

/// Small white footstep dust puff kicked up by running players (matching Steam `ss_10`).
#[derive(Component)]
pub struct FootstepDustPuff {
    pub vel: Vec3,
    pub age: f32,
    pub lifetime: f32,
}

#[derive(Resource, Default)]
pub struct DustPuffAssets {
    pub mesh: Option<Handle<Mesh>>,
    pub mat: Option<Handle<StandardMaterial>>,
}

/// Simulate all active bots (mode-aware AI for RLGL, Stepping Stones, Lights Out, Bomb Tag, Lava Rise, Brawl).
#[allow(clippy::too_many_arguments)]
pub fn tick_match_bots(
    time: Res<Time>,
    spatial: SpatialQuery,
    models: Res<ModelsAssets>,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut commands: Commands,
    mut dust_assets: Local<DustPuffAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut vfx: MessageWriter<SpawnVfx>,
    player_q: Query<&Position, With<FpsController>>,
    mut bots: Query<(&mut Transform, &mut BotContestant, &mut HumanoidAnimPlayer)>,
) {
    if !match_state.is_active() {
        return;
    }
    let dt = time.delta_secs().min(0.05);
    let playing = matches!(match_state.phase, MatchPhase::Playing { .. });
    let rules_snapshot = match_state.rules.clone();
    let rl_snapshot = match &rules_snapshot {
        ActiveModeRules::RedLightGreenLight(rl) => Some(rl.clone()),
        _ => None,
    };
    let player_pos = player_q.single().ok().map(|p| p.0);
    // Snapshot alive bot positions for Bomb Tag chase/flee steering
    let alive_positions: Vec<(u32, Vec3)> = bots
        .iter()
        .filter(|(_, b, _)| b.alive)
        .map(|(t, b, _)| (b.roster_id, t.translation))
        .collect();

    let dust_mesh = dust_assets
        .mesh
        .get_or_insert_with(|| meshes.add(Sphere::new(0.11)))
        .clone();
    let dust_mat = dust_assets
        .mat
        .get_or_insert_with(|| {
            mats.add(StandardMaterial {
                base_color: Color::srgba(0.96, 0.97, 0.98, 0.92),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            })
        })
        .clone();

    for (mut tf, mut bot, mut anim) in &mut bots {
        if !bot.alive {
            bot.death_collapse = (bot.death_collapse + dt * 3.4).min(1.0);
            let fall = bot.death_collapse * bot.death_collapse;
            tf.rotation = Quat::from_rotation_y(bot.yaw)
                * Quat::from_rotation_x(fall * std::f32::consts::FRAC_PI_2);
            let ground = sample_ground_y(
                &spatial,
                tf.translation.x,
                tf.translation.y,
                tf.translation.z,
            );
            tf.translation.y = tf.translation.y.lerp(ground + 0.25, (dt * 8.0).min(1.0));
            anim.speed = 0.0;
            continue;
        }

        bot.hit_stun = (bot.hit_stun - dt).max(0.0);

        let mut desired_vel = Vec3::ZERO;
        let mut target_anim: &'static str = "Idle2";

        if !playing {
            target_anim = if bot.safe { "Shuffling" } else { "Idle2" };
        } else if let Some(rl) = &rl_snapshot {
            if rl.is_pos_safe(tf.translation) && !bot.safe {
                bot.safe = true;
                vfx.write(SpawnVfx::at("ScoreVisuals", tf.translation + Vec3::Y * 0.8));
                match_state.push_chat(format!("{} reached safety!", bot.name), [0.32, 0.96, 0.56]);
            }

            if bot.safe {
                target_anim = "Shuffling";
                // Face back toward the players (+Z) while celebrating behind the finish line
                bot.yaw = yaw_facing(0.0, 1.0);
            } else {
                let red_visual = rl.is_red_visual();
                if red_visual {
                    bot.red_timer += dt;
                } else {
                    bot.red_timer = 0.0;
                }

                let should_run = !red_visual || bot.red_timer < bot.reaction_delay;
                if should_run && bot.hit_stun <= 0.0 {
                    let goal = Vec3::new(bot.lane_x, tf.translation.y, rl.finish_z - 5.0);
                    let to_goal =
                        Vec3::new(goal.x - tf.translation.x, 0.0, goal.z - tf.translation.z);
                    if let Some(dir) = to_goal.try_normalize() {
                        desired_vel = dir * bot.base_speed;
                        bot.yaw = yaw_facing(dir.x, dir.z);
                        target_anim = "Running";
                    }
                } else {
                    target_anim = "Idle2";
                }
            }
        } else if let ActiveModeRules::SteppingStones(ss) = &rules_snapshot {
            if bot.safe {
                target_anim = "Shuffling";
                bot.yaw = yaw_facing(0.0, 1.0);
            } else if bot.hit_stun <= 0.0 {
                let target = if bot.glass_row < ss.row_zs.len() {
                    let row = bot.glass_row;
                    let rz = ss.row_zs[row];
                    // If one side of this row already shattered, pick the surviving safe side!
                    let shat = ss.row_shattered.get(row).copied().unwrap_or([false, false]);
                    let side = if shat[0] && !shat[1] {
                        1
                    } else if shat[1] && !shat[0] {
                        0
                    } else {
                        bot.glass_choice % 2
                    };
                    let rx = if side == 0 { ss.left_x } else { ss.right_x };
                    if (tf.translation.z - rz).abs() < 1.35 && (tf.translation.x - rx).abs() < 2.2 {
                        bot.glass_row += 1;
                        bot.glass_choice = fastrand::usize(0..2);
                    }
                    Vec3::new(rx, ss.tile_y, rz)
                } else {
                    ss.finish_pos
                };
                let to_t = Vec3::new(
                    target.x - tf.translation.x,
                    0.0,
                    target.z - tf.translation.z,
                );
                if let Some(dir) = to_t.try_normalize() {
                    let spd = bot.base_speed * 0.78;
                    desired_vel = dir * spd;
                    bot.yaw = yaw_facing(dir.x, dir.z);
                    target_anim = "Running";
                    // Hop across the 6m gaps between glass panels when grounded near a tile edge
                    if bot.velocity.y.abs() < 0.05 && to_t.length() > 3.2 && to_t.length() < 9.5 {
                        bot.velocity.y = 6.6;
                    }
                }
            }
        } else if let ActiveModeRules::BombTag(bt) = &rules_snapshot {
            if bot.hit_stun <= 0.0 {
                let is_holder = bt.holder_id == Some(bot.roster_id);
                if is_holder {
                    // Chase nearest alive target (player or another bot) at full sprint!
                    let mut best_p: Option<Vec3> = player_pos;
                    let mut best_d = player_pos
                        .map(|p| Vec2::new(p.x - tf.translation.x, p.z - tf.translation.z).length())
                        .unwrap_or(f32::MAX);
                    for &(oid, opos) in &alive_positions {
                        if oid != bot.roster_id {
                            let d = Vec2::new(opos.x - tf.translation.x, opos.z - tf.translation.z)
                                .length();
                            if d < best_d {
                                best_d = d;
                                best_p = Some(opos);
                            }
                        }
                    }
                    if let Some(tp) = best_p {
                        let d = Vec3::new(tp.x - tf.translation.x, 0.0, tp.z - tf.translation.z);
                        if let Some(dir) = d.try_normalize() {
                            desired_vel = dir * (bot.base_speed * 1.05);
                            bot.yaw = yaw_facing(dir.x, dir.z);
                            target_anim = "Running";
                        }
                    }
                } else if let Some(hid) = bt.holder_id {
                    // Flee away from the bomb holder!
                    let hpos = if hid == 0 {
                        player_pos
                    } else {
                        alive_positions
                            .iter()
                            .find(|(id, _)| *id == hid)
                            .map(|(_, p)| *p)
                    };
                    if let Some(hp) = hpos {
                        let away = Vec3::new(tf.translation.x - hp.x, 0.0, tf.translation.z - hp.z);
                        if away.length() < 26.0 {
                            if let Some(dir) = away.try_normalize() {
                                desired_vel = dir * (bot.base_speed * 0.90);
                                bot.yaw = yaw_facing(dir.x, dir.z);
                                target_anim = "Running";
                            }
                        }
                    }
                }
            }
        } else if let ActiveModeRules::LavaRise(lava) = &rules_snapshot {
            if bot.hit_stun <= 0.0 {
                let to_goal = Vec3::new(
                    lava.goal_pos.x - tf.translation.x,
                    0.0,
                    lava.goal_pos.z - tf.translation.z,
                );
                if let Some(dir) = to_goal.try_normalize() {
                    let spd = bot.base_speed * 0.85;
                    desired_vel = dir * spd;
                    bot.yaw = yaw_facing(dir.x, dir.z);
                    target_anim = "Running";
                    if bot.velocity.y.abs() < 0.05 && fastrand::f32() < dt * 1.4 {
                        bot.velocity.y = 7.4;
                    }
                }
            }
        } else {
            // Lights Out & Arena Brawl AI: prowl and wander aggressively across the arena
            bot.wander_timer -= dt;
            if bot.wander_timer <= 0.0 {
                bot.wander_timer = 1.2 + fastrand::f32() * 2.2;
                let a = fastrand::f32() * std::f32::consts::TAU;
                bot.wander_dir = Vec2::new(a.sin(), a.cos());
            }
            if bot.hit_stun <= 0.0 {
                let spd = bot.base_speed * 0.76;
                desired_vel = Vec3::new(bot.wander_dir.x * spd, 0.0, bot.wander_dir.y * spd);
                bot.yaw = yaw_facing(bot.wander_dir.x, bot.wander_dir.y);
                target_anim = "Running";
            }
        }

        let accel = if bot.hit_stun > 0.0 {
            3.0
        } else if desired_vel.length_squared() < 0.01 {
            16.0
        } else {
            9.0
        };
        bot.velocity.x = bot.velocity.x.lerp(desired_vel.x, (dt * accel).min(1.0));
        bot.velocity.z = bot.velocity.z.lerp(desired_vel.z, (dt * accel).min(1.0));

        bot.velocity.y -= 18.0 * dt;
        let next_x = tf.translation.x + bot.velocity.x * dt;
        let next_z = tf.translation.z + bot.velocity.z * dt;
        let is_glass_mode = matches!(rules_snapshot, ActiveModeRules::SteppingStones(_));
        let ground_opt = try_sample_ground_y(&spatial, next_x, tf.translation.y, next_z);
        let ground_y = if is_glass_mode {
            ground_opt.unwrap_or(-200.0)
        } else {
            ground_opt.unwrap_or(tf.translation.y - BOT_GROUND_OFFSET)
        };
        let mut next_y = tf.translation.y + bot.velocity.y * dt;
        if next_y <= ground_y + BOT_GROUND_OFFSET {
            next_y = ground_y + BOT_GROUND_OFFSET;
            bot.velocity.y = 0.0;
        }
        tf.translation = Vec3::new(next_x, next_y, next_z);
        tf.rotation = Quat::from_rotation_y(bot.yaw);

        // Emit crisp white footstep dust puffs behind running bots (1:1 with Steam `ss_10`)
        let hspeed = Vec2::new(bot.velocity.x, bot.velocity.z).length();
        if hspeed > 3.5 && (next_y - (ground_y + BOT_GROUND_OFFSET)).abs() < 0.25 {
            bot.dust_timer -= dt;
            if bot.dust_timer <= 0.0 {
                bot.dust_timer = 0.075 + fastrand::f32() * 0.055;
                let foot_pos = Vec3::new(
                    next_x + (fastrand::f32() - 0.5) * 0.55,
                    ground_y + 0.16,
                    next_z + (fastrand::f32() - 0.5) * 0.55,
                );
                let scl = 0.65 + fastrand::f32() * 0.75;
                commands.spawn((
                    GameMatchEntity,
                    NotShadowCaster,
                    FootstepDustPuff {
                        vel: Vec3::new(
                            (fastrand::f32() - 0.5) * 0.6,
                            0.65 + fastrand::f32() * 0.6,
                            (fastrand::f32() - 0.5) * 0.6,
                        ),
                        age: 0.0,
                        lifetime: 0.55,
                    },
                    Mesh3d(dust_mesh.clone()),
                    MeshMaterial3d(dust_mat.clone()),
                    Transform::from_translation(foot_pos).with_scale(Vec3::splat(scl)),
                ));
            }
        }

        if tf.translation.y < -45.0 {
            let pos = tf.translation;
            damage_bot(
                &mut bot,
                999.0,
                Vec3::ZERO,
                "The Void",
                &mut match_state,
                pos,
                &mut vfx,
            );
            continue;
        }

        // Red Light movement violation check with Doll Line-of-Sight cover!
        if let Some(rl) = &rl_snapshot {
            if playing && is_red_light_violation(rl, hspeed, 0.0, tf.translation) {
                let doll_eye = rl.statue_pos + Vec3::new(0.0, 6.4, 0.0);
                if has_doll_line_of_sight(&spatial, doll_eye, tf.translation + Vec3::Y * 0.35) {
                    let pos = tf.translation;
                    spawn_sniper_tracer(&mut commands, doll_eye, pos + Vec3::Y * 0.4);
                    audio.play(&mut commands, "ar_shot", 0.38, settings.master_volume());
                    audio.play(&mut commands, "bullet_hit", 0.45, settings.master_volume());
                    damage_bot(
                        &mut bot,
                        999.0,
                        Vec3::new(0.0, 4.5, 6.0),
                        "Red Light",
                        &mut match_state,
                        pos,
                        &mut vfx,
                    );
                    continue;
                }
            }
        }

        if bot.hit_stun > 0.0 {
            target_anim = "Hit 2";
        }
        if bot.current_anim != target_anim {
            bot.current_anim = target_anim;
            if let Some(idx) = models.find_anim(target_anim) {
                anim.clip_index = idx;
                anim.time = 0.0;
                anim.speed = 1.0;
                anim.looping = target_anim != "Hit 2";
            }
        }
    }
}

/// Animate & despawn white footstep dust puffs.
pub fn tick_footstep_dust(
    time: Res<Time>,
    mut commands: Commands,
    mut puffs: Query<(Entity, &mut Transform, &mut FootstepDustPuff)>,
) {
    let dt = time.delta_secs();
    for (ent, mut tf, mut p) in &mut puffs {
        p.age += dt;
        if p.age >= p.lifetime {
            commands.entity(ent).despawn();
            continue;
        }
        tf.translation += p.vel * dt;
        p.vel *= (1.0 - dt * 3.0).max(0.0);
        let frac = 1.0 - (p.age / p.lifetime);
        tf.scale = Vec3::splat((frac * 1.1).max(0.05));
    }
}

/// Short-lived glowing red laser beam fired from the Giant Doll's eyes or Pistol barrel.
#[derive(Component)]
pub struct TracerBeam {
    pub remaining: f32,
}

pub fn spawn_sniper_tracer(commands: &mut Commands, from: Vec3, to: Vec3) {
    commands.spawn((
        GameMatchEntity,
        TracerBeam { remaining: 0.24 },
        Transform::from_translation(from),
        Visibility::default(),
        TracerEndpoints { from, to },
    ));
}

#[derive(Component)]
pub struct TracerEndpoints {
    pub from: Vec3,
    pub to: Vec3,
}

pub fn tick_tracer_beams(
    time: Res<Time>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut beams: Query<(Entity, &mut TracerBeam, Option<&TracerEndpoints>), Without<Mesh3d>>,
    mut active_meshes: Query<(Entity, &mut TracerBeam), With<Mesh3d>>,
) {
    let dt = time.delta_secs();
    for (ent, _, eps) in &mut beams {
        if let Some(ep) = eps {
            let delta = ep.to - ep.from;
            let len = delta.length().max(0.2);
            let mid = (ep.from + ep.to) * 0.5;
            let rot = Quat::from_rotation_arc(Vec3::Y, delta / len);
            commands.entity(ent).insert((
                Mesh3d(meshes.add(Cylinder::new(0.06, len))),
                MeshMaterial3d(mats.add(StandardMaterial {
                    base_color: Color::srgb(1.0, 0.14, 0.12),
                    emissive: LinearRgba::rgb(8.0, 0.6, 0.4),
                    unlit: true,
                    ..default()
                })),
                Transform::from_translation(mid).with_rotation(rot),
            ));
        }
    }
    for (ent, mut beam) in &mut active_meshes {
        beam.remaining -= dt;
        if beam.remaining <= 0.0 {
            commands.entity(ent).despawn();
        }
    }
}
