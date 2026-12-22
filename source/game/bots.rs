//! Animated Crab Game bot participants built on the 26-bone GPU-skinned player rig (`world::models`).
//!
//! Each bot grounds cleanly against the active map's Avian static trimesh colliders, plays authentic
//! Crab Game animations (`Idle2`, `Running`, `Walking`, `Hit 2`, `Shuffling`), takes punch/weapon
//! damage & knockback, and follows either Red Light Green Light or Brawl arena AI.

use crate::{
    effect::vfx::SpawnVfx,
    game::state::{ActiveModeRules, GameplayAudio, MatchPhase, MatchState, is_red_light_violation},
    world::models::{HumanoidAnimPlayer, ModelsAssets, spawn_animated_player},
};
use avian3d::prelude::*;
use bevy::{mesh::skinning::SkinnedMeshInverseBindposes, prelude::*};
use fps_controller::settings::GameSettings;

/// Marker for all entities spawned by an active match (bots, doll, pickups, lasers, HUD).
#[derive(Component)]
pub struct GameMatchEntity;

/// Animated bot contestant component.
#[derive(Component)]
pub struct BotContestant {
    pub name: String,
    pub hp: f32,
    pub alive: bool,
    pub safe: bool,
    pub velocity: Vec3,
    pub yaw: f32,
    pub lane_x: f32,
    pub base_speed: f32,
    /// Reaction lag on Red Light (`0.08..0.68 s`) so most bots brake in time while a few slip up!
    pub reaction_delay: f32,
    pub red_timer: f32,
    pub hit_stun: f32,
    pub death_collapse: f32,
    pub wander_timer: f32,
    pub wander_dir: Vec2,
    pub current_anim: &'static str,
}

const BOT_ROSTER: [(&str, &str, [f32; 3]); 11] = [
    ("Karlson", "Hair0", [0.16, 0.56, 0.96]),
    ("Jeff", "Hair1", [0.92, 0.24, 0.24]),
    ("Billy", "Hair2", [0.20, 0.80, 0.36]),
    ("Muck", "Hair3", [0.95, 0.72, 0.16]),
    ("Dani", "Hair4", [0.64, 0.28, 0.94]),
    ("Milkman", "Hair0", [0.92, 0.94, 0.96]),
    ("Bean", "Hair2", [0.96, 0.48, 0.18]),
    ("Bonk", "Hair1", [0.16, 0.82, 0.82]),
    ("Crab", "Hair3", [0.94, 0.32, 0.62]),
    ("Pogchamp", "Hair4", [0.34, 0.68, 0.96]),
    ("Sussy", "Hair0", [0.86, 0.16, 0.30]),
];

/// Raycast downward against the map's static colliders to place a bot cleanly on the ground.
pub fn sample_ground_y(spatial: &SpatialQuery, x: f32, start_y: f32, z: f32) -> f32 {
    let origin = Vec3::new(x, start_y + 16.0, z);
    if let Some(hit) = spatial.cast_ray(
        origin,
        Dir3::NEG_Y,
        48.0,
        true,
        &SpatialQueryFilter::default(),
    ) {
        origin.y - hit.distance
    } else {
        start_y
    }
}

/// Spawn all 11 Crab Game bots arranged across the starting zone (or around `spawn_center`).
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
    preview_spread: bool,
) -> u32 {
    let count = BOT_ROSTER.len();
    for (idx, (name, hair, color)) in BOT_ROSTER.iter().enumerate() {
        let col = (idx % 6) as f32 - 2.5;
        let row = (idx / 6) as f32;
        let (x, z, yaw) = if is_rlgl {
            let x = spawn_center.x + col * 5.2 + (fastrand::f32() - 0.5) * 1.6;
            // In `--rlgl-preview`, scatter bots forward across the grass field just like a live match!
            let z_offset = if preview_spread {
                -10.0 - (idx as f32) * 5.4 - fastrand::f32() * 3.5
            } else {
                -3.0 - row * 3.8 + (fastrand::f32() - 0.5) * 1.2
            };
            (x, spawn_center.z + z_offset, std::f32::consts::PI)
        } else {
            let ang = (idx as f32 / count as f32) * std::f32::consts::TAU;
            let rad = 5.5 + (idx % 3) as f32 * 2.2;
            (
                spawn_center.x + ang.cos() * rad,
                spawn_center.z + ang.sin() * rad,
                ang + std::f32::consts::PI,
            )
        };
        let ground_y = sample_ground_y(spatial, x, spawn_center.y, z);
        let pos = Vec3::new(x, ground_y + 0.05, z);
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
            hair,
            Some(*color),
        );

        // Reaction lag: most bots stop cleanly on Red Light, ~3 bots have slower reactions so
        // real sniper eliminations happen dynamically during a round!
        let reaction_delay = if idx % 4 == 1 {
            0.48 + fastrand::f32() * 0.24
        } else {
            0.12 + fastrand::f32() * 0.24
        };

        commands.entity(root).insert((
            GameMatchEntity,
            BotContestant {
                name: (*name).to_string(),
                hp: 100.0,
                alive: true,
                safe: false,
                velocity: Vec3::ZERO,
                yaw,
                lane_x: x,
                base_speed: 8.6 + fastrand::f32() * 3.4,
                reaction_delay,
                red_timer: 0.0,
                hit_stun: 0.0,
                death_collapse: 0.0,
                wander_timer: 0.5 + fastrand::f32() * 1.5,
                wander_dir: Vec2::new(yaw.sin(), yaw.cos()),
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
        vfx.write(SpawnVfx::at("ExplodedPlayer", pos + Vec3::Y * 1.1));
        match_state.push_chat(
            format!("{} was eliminated by {}", bot.name, attacker_label),
            [0.98, 0.34, 0.34],
        );
        true
    } else {
        vfx.write(SpawnVfx::at("BulletHitPlayer", pos + Vec3::Y * 1.1));
        false
    }
}

/// Simulate all active bots (movement, terrain grounding, RLGL braking, Brawl wandering, animations).
#[allow(clippy::too_many_arguments)]
pub fn tick_match_bots(
    time: Res<Time>,
    spatial: SpatialQuery,
    models: Res<ModelsAssets>,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut commands: Commands,
    mut vfx: MessageWriter<SpawnVfx>,
    mut bots: Query<(&mut Transform, &mut BotContestant, &mut HumanoidAnimPlayer)>,
) {
    if !match_state.is_active() {
        return;
    }
    let dt = time.delta_secs().min(0.05);
    let playing = matches!(match_state.phase, MatchPhase::Playing { .. });
    let rl_snapshot = match &match_state.rules {
        ActiveModeRules::RedLightGreenLight(rl) => Some(rl.clone()),
        _ => None,
    };

    for (mut tf, mut bot, mut anim) in &mut bots {
        // Dead bots smoothly collapse onto the ground and stay visible as fallen players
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
            tf.translation.y = tf.translation.y.lerp(ground + 0.18, (dt * 8.0).min(1.0));
            anim.speed = 0.0;
            continue;
        }

        bot.hit_stun = (bot.hit_stun - dt).max(0.0);

        let mut desired_vel = Vec3::ZERO;
        let mut target_anim: &'static str = "Idle2";

        if !playing {
            // Freeze countdown or RoundOver: stand idle or dance if safe
            target_anim = if bot.safe { "Shuffling" } else { "Idle2" };
        } else if let Some(rl) = &rl_snapshot {
            // Red Light Green Light AI
            if rl.is_pos_safe(tf.translation) && !bot.safe {
                bot.safe = true;
                vfx.write(SpawnVfx::at("ScoreVisuals", tf.translation + Vec3::Y * 1.6));
                match_state.push_chat(format!("{} reached safety!", bot.name), [0.32, 0.96, 0.56]);
            }

            if bot.safe {
                target_anim = "Shuffling";
                bot.yaw = 0.0; // Face back toward the arena while celebrating
            } else {
                let red_visual = rl.is_red_visual();
                if red_visual {
                    bot.red_timer += dt;
                } else {
                    bot.red_timer = 0.0;
                }

                // Bots brake once their personal reaction_delay elapses after Red Light starts
                let should_run = !red_visual || bot.red_timer < bot.reaction_delay;
                if should_run && bot.hit_stun <= 0.0 {
                    let goal = Vec3::new(bot.lane_x, tf.translation.y, rl.finish_z - 5.0);
                    let to_goal =
                        Vec3::new(goal.x - tf.translation.x, 0.0, goal.z - tf.translation.z);
                    if let Some(dir) = to_goal.try_normalize() {
                        desired_vel = dir * bot.base_speed;
                        bot.yaw = dir.x.atan2(dir.z);
                        target_anim = "Running";
                    }
                } else {
                    target_anim = "Idle2";
                }
            }
        } else {
            // Brawl / Free-For-All arena AI (works on all other 65 maps!)
            bot.wander_timer -= dt;
            if bot.wander_timer <= 0.0 {
                bot.wander_timer = 1.2 + fastrand::f32() * 2.2;
                let a = fastrand::f32() * std::f32::consts::TAU;
                bot.wander_dir = Vec2::new(a.sin(), a.cos());
            }
            if bot.hit_stun <= 0.0 {
                let spd = bot.base_speed * 0.72;
                desired_vel = Vec3::new(bot.wander_dir.x * spd, 0.0, bot.wander_dir.y * spd);
                bot.yaw = bot.wander_dir.x.atan2(bot.wander_dir.y);
                target_anim = "Running";
            }
        }

        // Blend horizontal velocity smoothly (snappy brake during Red Light)
        let accel = if bot.hit_stun > 0.0 {
            3.0
        } else if desired_vel.length_squared() < 0.01 {
            16.0
        } else {
            9.0
        };
        bot.velocity.x = bot.velocity.x.lerp(desired_vel.x, (dt * accel).min(1.0));
        bot.velocity.z = bot.velocity.z.lerp(desired_vel.z, (dt * accel).min(1.0));

        // Vertical gravity + terrain ground snap
        bot.velocity.y -= 18.0 * dt;
        let next_x = tf.translation.x + bot.velocity.x * dt;
        let next_z = tf.translation.z + bot.velocity.z * dt;
        let ground_y = sample_ground_y(&spatial, next_x, tf.translation.y, next_z);
        let mut next_y = tf.translation.y + bot.velocity.y * dt;
        if next_y <= ground_y + 0.05 {
            next_y = ground_y + 0.05;
            bot.velocity.y = 0.0;
        }
        tf.translation = Vec3::new(next_x, next_y, next_z);
        tf.rotation = Quat::from_rotation_y(bot.yaw);

        // Void out-of-bounds elimination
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

        // Red Light movement violation check -> Doll snipes moving bot!
        if let Some(rl) = &rl_snapshot {
            let hspeed = Vec2::new(bot.velocity.x, bot.velocity.z).length();
            if playing && is_red_light_violation(rl, hspeed, tf.translation) {
                let pos = tf.translation;
                let eye = rl.statue_pos + Vec3::new(0.0, 9.8, 0.0);
                spawn_sniper_tracer(&mut commands, eye, pos + Vec3::Y * 1.1);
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
