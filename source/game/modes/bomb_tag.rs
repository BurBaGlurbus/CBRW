//! 1:1 Bomb Tag minigame (Bitter Beach, Cocky Containers, Playground, Tiny Town, etc.).
//!
//! - Uses Steam's real `Bomb` 3D mesh (`models.json`) + pulsing red beacon above the bomb holder.
//! - Uses Steam's authentic audio clips: `BombFuse` (`resources.assets`), `Tag` (`sharedassets0`),
//!   and `ExplodePlayer` (`sharedassets2`).
//! - Punching/pushing another player (or colliding within `1.85 m`) passes the bomb cleanly via
//!   `PlayerAction::PassBomb` with `0.9 s` pass-back immunity.

use crate::{
    effect::vfx::SpawnVfx,
    game::{
        bots::{BotContestant, GameMatchEntity},
        state::{
            ActiveModeRules, GameplayAudio, LobbySession, MatchEvent, MatchPhase, MatchState,
            PlayerAction, PlayerVitals,
        },
    },
    world::models::{ModelsAssets, build_static_bevy_mesh, make_pbr_material},
};
use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::{player::controller::FpsController, settings::GameSettings};

const BOMB_COUNTDOWN_SECS: f32 = 12.0;
const BOMB_PASS_COOLDOWN: f32 = 0.90;
const BOMB_CONTACT_DIST: f32 = 1.90;

#[derive(Component)]
pub struct BombVisualBeacon;

#[derive(Component)]
pub struct BombBeaconLight;

/// Spawn the floating 3D Steam `Bomb` visual marker (repositioned above whichever player holds the bomb).
pub fn spawn_bomb_visual(
    commands: &mut Commands,
    models: &mut ModelsAssets,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) {
    let root = commands
        .spawn((
            GameMatchEntity,
            BombVisualBeacon,
            Transform::from_translation(Vec3::new(0.0, -500.0, 0.0)),
            Visibility::Hidden,
        ))
        .id();

    if let Some(entry) = models
        .manifest
        .weapons
        .iter()
        .find(|w| w.name.eq_ignore_ascii_case("Bomb"))
        .cloned()
    {
        for sub in &entry.submeshes {
            let mh = meshes.add(build_static_bevy_mesh(&models.static_bin, sub));
            let mat = make_pbr_material(&sub.material, models, images, materials);
            let child = commands
                .spawn((
                    Mesh3d(mh),
                    MeshMaterial3d(mat),
                    Transform::from_scale(Vec3::splat(1.4)),
                ))
                .id();
            commands.entity(root).add_child(child);
        }
    } else {
        let mh = meshes.add(Sphere::new(0.38));
        let mat = materials.add(StandardMaterial {
            base_color: Color::srgb(0.12, 0.12, 0.14),
            emissive: LinearRgba::rgb(2.5, 0.25, 0.10),
            ..default()
        });
        let child = commands
            .spawn((Mesh3d(mh), MeshMaterial3d(mat), Transform::IDENTITY))
            .id();
        commands.entity(root).add_child(child);
    }

    let light = commands
        .spawn((
            BombBeaconLight,
            PointLight {
                color: Color::srgb(1.0, 0.22, 0.12),
                intensity: 18_000.0,
                range: 14.0,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_translation(Vec3::Y * 0.4),
        ))
        .id();
    commands.entity(root).add_child(light);
}

fn pick_next_holder(
    seed: u64,
    player_alive: bool,
    bots: &[(u32, String, bool)],
) -> Option<(u32, String)> {
    let mut alive_list: Vec<(u32, String)> = Vec::new();
    if player_alive {
        alive_list.push((0, "You".into()));
    }
    for (id, name, alive) in bots {
        if *alive {
            alive_list.push((*id, name.clone()));
        }
    }
    if alive_list.len() < 2 {
        return None;
    }
    let idx = (seed as usize) % alive_list.len();
    Some(alive_list[idx].clone())
}

/// Drive Bomb Tag timer, pass-on-hit / pass-on-contact, fuse SFX, beacon tracking, and detonations.
#[allow(clippy::too_many_arguments)]
pub fn tick_bomb_tag(
    time: Res<Time>,
    mut commands: Commands,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut lobby: ResMut<LobbySession>,
    mut vitals: ResMut<PlayerVitals>,
    mut actions_r: MessageReader<PlayerAction>,
    mut vfx_w: MessageWriter<SpawnVfx>,
    mut ev_w: MessageWriter<MatchEvent>,
    player_q: Query<&Position, With<FpsController>>,
    mut bots_q: Query<(&mut BotContestant, &Transform), Without<BombVisualBeacon>>,
    mut beacon_q: Query<(&mut Transform, &mut Visibility), With<BombVisualBeacon>>,
    mut light_q: Query<&mut PointLight, With<BombBeaconLight>>,
) {
    if !matches!(match_state.phase, MatchPhase::Playing { .. }) {
        if let Ok((_, mut vis)) = beacon_q.single_mut() {
            *vis = Visibility::Hidden;
        }
        return;
    }
    let ActiveModeRules::BombTag(mut bt) = match_state.rules.clone() else {
        return;
    };

    let dt = time.delta_secs().min(0.05);
    let master = settings.master_volume();
    let sfx_vol = settings.master_volume();
    let player_pos = player_q.single().ok().map(|p| p.0);

    // Build snapshot of bots
    let bot_snapshot: Vec<(u32, String, bool, Vec3)> = bots_q
        .iter()
        .map(|(b, t)| (b.roster_id, b.name.clone(), b.alive, t.translation))
        .collect();
    let bot_alive_list: Vec<(u32, String, bool)> = bot_snapshot
        .iter()
        .map(|(id, n, a, _)| (*id, n.clone(), *a))
        .collect();

    // 1. Assign initial bomb holder if none (or holder died externally)
    let holder_valid = bt.holder_id.is_some_and(|hid| {
        if hid == 0 {
            vitals.alive
        } else {
            bot_snapshot.iter().any(|(id, _, a, _)| *id == hid && *a)
        }
    });
    if !holder_valid {
        let pick_seed = lobby
            .seed
            .wrapping_add(bt.explosions as u64 * 131)
            .wrapping_add((time.elapsed_secs() * 100.0) as u64);
        if let Some((hid, hname)) = pick_next_holder(pick_seed, vitals.alive, &bot_alive_list) {
            bt.holder_id = Some(hid);
            bt.holder_name = hname.clone();
            bt.bomb_timer = BOMB_COUNTDOWN_SECS;
            bt.pass_cooldown = 0.6;
            bt.fuse_sfx_timer = 0.0;
            let msg = if hid == 0 {
                "YOU HAVE THE BOMB - PASS IT (LMB)!"
            } else {
                "BOMB ARMED - RUN!"
            };
            match_state.push_alert(msg, format!("Holder: {}", hname), [1.0, 0.35, 0.14], 2.2);
            match_state.push_chat(format!("{} got the bomb!", hname), [1.0, 0.55, 0.20]);
        } else {
            bt.holder_id = None;
        }
    }

    // 2. Process explicit `PlayerAction::PassBomb` (from player LMB melee/push hit!)
    bt.pass_cooldown = (bt.pass_cooldown - dt).max(0.0);
    for act in actions_r.read() {
        if let PlayerAction::PassBomb { from_id, to_id } = *act {
            if bt.holder_id == Some(from_id) && bt.pass_cooldown <= 0.0 && from_id != to_id {
                let target_name = if to_id == 0 {
                    vitals.alive.then(|| "You".to_string())
                } else {
                    bot_snapshot
                        .iter()
                        .find(|(id, _, a, _)| *id == to_id && *a)
                        .map(|(_, n, _, _)| n.clone())
                };
                if let Some(tname) = target_name {
                    bt.holder_id = Some(to_id);
                    bt.holder_name = tname.clone();
                    bt.pass_cooldown = BOMB_PASS_COOLDOWN;
                    audio.play(&mut commands, "tag", 0.85 * sfx_vol, master);
                    match_state.push_chat(format!("Bomb passed to {}!", tname), [1.0, 0.72, 0.20]);
                    if to_id == 0 {
                        match_state.push_alert(
                            "YOU GOT THE BOMB!",
                            "Punch someone (LMB) to pass it!",
                            [1.0, 0.22, 0.15],
                            1.8,
                        );
                    }
                    ev_w.write(MatchEvent::BombPassed {
                        new_holder_id: to_id,
                        new_holder_name: tname,
                    });
                }
            }
        }
    }

    // 3. Proximity tag pass when bomb holder touches another player
    if let Some(hid) = bt.holder_id {
        if bt.pass_cooldown <= 0.0 {
            let holder_pos = if hid == 0 {
                player_pos
            } else {
                bot_snapshot
                    .iter()
                    .find(|(id, _, _, _)| *id == hid)
                    .map(|(_, _, _, p)| *p)
            };
            if let Some(hpos) = holder_pos {
                let mut best: Option<(u32, String, f32)> = None;
                if hid != 0 && vitals.alive {
                    if let Some(pp) = player_pos {
                        let d = Vec2::new(pp.x - hpos.x, pp.z - hpos.z).length();
                        if d < BOMB_CONTACT_DIST && (pp.y - hpos.y).abs() < 2.2 {
                            best = Some((0, "You".into(), d));
                        }
                    }
                }
                for (bid, bname, balive, bpos) in &bot_snapshot {
                    if *balive && *bid != hid {
                        let d = Vec2::new(bpos.x - hpos.x, bpos.z - hpos.z).length();
                        if d < BOMB_CONTACT_DIST
                            && (bpos.y - hpos.y).abs() < 2.2
                            && best.as_ref().map(|x| d < x.2).unwrap_or(true)
                        {
                            best = Some((*bid, bname.clone(), d));
                        }
                    }
                }
                if let Some((to_id, to_name, _)) = best {
                    bt.holder_id = Some(to_id);
                    bt.holder_name = to_name.clone();
                    bt.pass_cooldown = BOMB_PASS_COOLDOWN;
                    audio.play(&mut commands, "tag", 0.85 * sfx_vol, master);
                    match_state
                        .push_chat(format!("Bomb tagged onto {}!", to_name), [1.0, 0.72, 0.20]);
                    if to_id == 0 {
                        match_state.push_alert(
                            "YOU GOT THE BOMB!",
                            "Tag someone else before it blows!",
                            [1.0, 0.22, 0.15],
                            1.8,
                        );
                    }
                    ev_w.write(MatchEvent::BombPassed {
                        new_holder_id: to_id,
                        new_holder_name: to_name,
                    });
                }
            }
        }
    }

    // 4. Tick bomb countdown, fuse SFX, and detonation!
    if let Some(hid) = bt.holder_id {
        bt.bomb_timer -= dt;
        bt.fuse_sfx_timer -= dt;
        let beep_interval = if bt.bomb_timer < 3.5 { 0.45 } else { 1.45 };
        if bt.fuse_sfx_timer <= 0.0 && bt.bomb_timer > 0.2 {
            bt.fuse_sfx_timer = beep_interval;
            let vol = if hid == 0 { 0.72 } else { 0.35 };
            audio.play(&mut commands, "bomb_fuse", vol * sfx_vol, master);
        }

        // Track floating 3D bomb visual above holder
        let hpos = if hid == 0 {
            player_pos.map(|p| p + Vec3::Y * 1.45)
        } else {
            bot_snapshot
                .iter()
                .find(|(id, _, _, _)| *id == hid)
                .map(|(_, _, _, p)| *p + Vec3::Y * 2.15)
        };
        if let (Some(bp), Ok((mut btr, mut bvis))) = (hpos, beacon_q.single_mut()) {
            *bvis = Visibility::Visible;
            let bob = (time.elapsed_secs() * 6.0).sin() * 0.12;
            btr.translation = bp + Vec3::Y * bob;
            btr.rotation = Quat::from_rotation_y(time.elapsed_secs() * 3.5);
            if let Ok(mut pl) = light_q.single_mut() {
                let pulse_hz = if bt.bomb_timer < 3.5 { 18.0 } else { 6.0 };
                let p = 0.5 + 0.5 * (time.elapsed_secs() * pulse_hz).sin();
                pl.intensity = 10_000.0 + p * 35_000.0;
            }
        }

        if bt.bomb_timer <= 0.0 {
            bt.explosions += 1;
            audio.play(&mut commands, "explode_player", 0.95 * sfx_vol, master);
            if let Some(ep) = hpos {
                vfx_w.write(SpawnVfx::at("ExplodedPlayer", ep));
            }
            if hid == 0 {
                vitals.apply_damage(999.0, "Bomb Explosion");
                lobby.mark_eliminated(0);
                match_state.push_alert(
                    "BOOM! ELIMINATED!",
                    "The bomb detonated in your hands",
                    [1.0, 0.20, 0.14],
                    3.2,
                );
                match_state.push_chat("You exploded!", [1.0, 0.30, 0.25]);
                ev_w.write(MatchEvent::Eliminated {
                    player_id: 0,
                    name: "You".into(),
                    reason: "Bomb Explosion".into(),
                });
            } else {
                for (mut bot, _) in &mut bots_q {
                    if bot.roster_id == hid && bot.alive {
                        bot.alive = false;
                        bot.hp = 0.0;
                        lobby.mark_eliminated(hid);
                        match_state.push_chat(format!("{} exploded!", bot.name), [1.0, 0.38, 0.25]);
                        ev_w.write(MatchEvent::Eliminated {
                            player_id: hid,
                            name: bot.name.clone(),
                            reason: "Bomb Explosion".into(),
                        });
                        break;
                    }
                }
            }
            bt.holder_id = None;
            bt.bomb_timer = BOMB_COUNTDOWN_SECS;
        }
    } else if let Ok((_, mut vis)) = beacon_q.single_mut() {
        *vis = Visibility::Hidden;
    }

    match_state.rules = ActiveModeRules::BombTag(bt);
}
