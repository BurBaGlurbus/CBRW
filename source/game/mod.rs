//! Core playable gameplay loop (`source/game/`):
//! - `state`     - Authoritative match/round state machine, vitals, 4-slot inventory, RLGL rules
//! - `bots`      - 11 GPU-skinned animated Crab Game bots with terrain grounding & AI
//! - `red_light` - 1:1 Red Light Green Light (Giant Doll, Green/Red cycles, sniper eliminations, SafeZone)
//! - `combat`    - First-person hands/weapon viewmodel, punching/shoving, pickups, fall damage, spectator
//! - `hud`       - 1:1 `GameUI` HUD (timer, alive/safe, HP/Ammo rings, 4-slot hotbar, crosshair, chat)

pub mod bots;
pub mod combat;
pub mod hud;
pub mod red_light;
pub mod state;

use crate::{
    AppMode,
    map::explorer::ActiveMap,
    sound::PcmClip,
    world::models::{ModelsAssets, tick_humanoid_animations},
};
use avian3d::prelude::*;
use bevy::{
    mesh::skinning::SkinnedMeshInverseBindposes,
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use fps_controller::player::controller::{FpsController, FpsInput, FpsLook, reset_player};
use state::{
    ActiveModeRules, GameplayAudio, GameplayManifest, InventoryState, MatchPhase, MatchState,
    PlayerVitals, RedLightState, SpectatorState, StartMatchRequest, ensure_gameplay_imported,
    load_gameplay_audio,
};
use std::io;

/// Returns true if launched with `--play-rlgl` or `--rlgl-preview`.
pub fn is_play_rlgl_arg() -> bool {
    std::env::args_os().any(|a| a == "--play-rlgl" || a == "--rlgl-preview")
}

/// Returns true if launched with `--rlgl-preview` (captures `target/rlgl-preview.png` and exits).
pub fn is_rlgl_preview_arg() -> bool {
    std::env::args_os().any(|a| a == "--rlgl-preview")
}

/// Register the full gameplay module on `App`.
pub fn install(app: &mut App) -> io::Result<()> {
    let manifest = ensure_gameplay_imported()?;
    let auto_play = is_play_rlgl_arg();
    let preview = is_rlgl_preview_arg();

    app.insert_resource(manifest)
        .init_resource::<GameplayAudio>()
        .insert_resource(MatchState {
            pending_auto_start: auto_play,
            preview_capture: preview,
            ..default()
        })
        .init_resource::<PlayerVitals>()
        .init_resource::<InventoryState>()
        .init_resource::<SpectatorState>()
        .add_message::<StartMatchRequest>()
        .add_systems(Startup, init_gameplay_audio)
        .add_systems(OnExit(AppMode::Map), cleanup_match_on_exit)
        .add_systems(
            Update,
            (
                handle_match_hotkeys_and_autostart,
                handle_start_match_requests,
                red_light::finalize_giant_doll,
                red_light::tick_match_loop,
                bots::tick_match_bots,
                bots::tick_tracer_beams,
            )
                .run_if(in_state(AppMode::Map)),
        )
        .add_systems(
            Update,
            (
                combat::tick_inventory_slots,
                combat::tick_world_pickups,
                combat::tick_player_combat,
                combat::tick_player_hazards,
                combat::sync_viewmodel,
                combat::tick_spectator_camera,
                hud::update_game_hud_status,
                hud::update_game_hud_hotbar,
                hud::update_game_hud_alerts_and_spectator,
                tick_rlgl_preview_capture,
            )
                .run_if(in_state(AppMode::Map)),
        )
        // Ensure Giant Doll head turn runs AFTER `tick_humanoid_animations` overrides bone poses
        .add_systems(
            Update,
            red_light::animate_giant_doll_head
                .after(tick_humanoid_animations)
                .run_if(in_state(AppMode::Map)),
        );
    Ok(())
}

fn init_gameplay_audio(
    manifest: Res<GameplayManifest>,
    mut clips: ResMut<Assets<PcmClip>>,
    mut audio: ResMut<GameplayAudio>,
) {
    *audio = load_gameplay_audio(&manifest, &mut clips);
}

fn cleanup_match_on_exit(
    mut commands: Commands,
    mut match_state: ResMut<MatchState>,
    mut vitals: ResMut<PlayerVitals>,
    mut inv: ResMut<InventoryState>,
    mut spectator: ResMut<SpectatorState>,
    entities: Query<Entity, With<bots::GameMatchEntity>>,
) {
    for ent in &entities {
        commands.entity(ent).despawn();
    }
    match_state.phase = MatchPhase::Inactive;
    match_state.rules = ActiveModeRules::FreeRoam;
    match_state.alert = None;
    match_state.chat_log.clear();
    match_state.transitioned_to_win = false;
    vitals.reset();
    inv.reset();
    spectator.reset();
}

/// Detect `F5` (Start / Restart Match on any map) or pending auto-start after loading a map.
fn handle_match_hotkeys_and_autostart(
    keys: Res<ButtonInput<KeyCode>>,
    active_map: Res<ActiveMap>,
    mut match_state: ResMut<MatchState>,
    mut start_req: MessageWriter<StartMatchRequest>,
    player_q: Query<Entity, With<FpsController>>,
) {
    // Wait until the map player has been spawned by `map::explorer`
    if player_q.is_empty() || active_map.reload {
        return;
    }

    if match_state.pending_auto_start {
        match_state.pending_auto_start = false;
        start_req.write(StartMatchRequest {
            immediate_play: match_state.preview_capture,
        });
        return;
    }

    if keys.just_pressed(KeyCode::F5) {
        start_req.write(StartMatchRequest {
            immediate_play: false,
        });
    }
}

/// Cleanly teardown any prior match entities and spawn a fresh playable round on the active map.
#[allow(clippy::too_many_arguments)]
fn handle_start_match_requests(
    mut requests: MessageReader<StartMatchRequest>,
    mut commands: Commands,
    active_map: Res<ActiveMap>,
    manifest: Res<GameplayManifest>,
    spatial: SpatialQuery,
    mut models: ResMut<ModelsAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut inv_binds: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut match_state: ResMut<MatchState>,
    mut vitals: ResMut<PlayerVitals>,
    mut inv: ResMut<InventoryState>,
    mut spectator: ResMut<SpectatorState>,
    existing: Query<Entity, With<bots::GameMatchEntity>>,
    mut player_q: Query<(
        Entity,
        &mut Transform,
        &mut LinearVelocity,
        &mut FpsController,
        &mut FpsInput,
        &mut FpsLook,
    )>,
) {
    let Some(req) = requests.read().last().copied() else {
        return;
    };

    // Despawn previous match entities (bots, doll, pickups, HUD)
    for ent in &existing {
        commands.entity(ent).despawn();
    }

    vitals.reset();
    inv.reset();
    spectator.reset();

    let rlgl_arena = manifest.rlgl_for_level(active_map.id).cloned();
    let is_rlgl = rlgl_arena.is_some();
    let spawn_center = rlgl_arena
        .as_ref()
        .map(|a| Vec3::from_array(a.spawn_center))
        .unwrap_or(active_map.spawn);

    // Position the local player cleanly at spawn facing downfield (-Z on Plains/Desert)
    if let Ok((p_ent, mut ptf, mut pvel, mut pctrl, mut pinp, mut plook)) = player_q.single_mut() {
        let px = spawn_center.x;
        let pz = if match_state.preview_capture && is_rlgl {
            // Stand just past the back wall shadow so the full Plains grass + running bots + Giant Doll shine!
            spawn_center.z - 18.0
        } else {
            spawn_center.z
        };
        let gy = bots::sample_ground_y(&spatial, px, spawn_center.y, pz);
        let target = Vec3::new(px, gy + 2.0, pz);
        commands.entity(p_ent).insert(Position(target));
        ptf.translation = target;
        reset_player(&mut pvel, &mut pctrl);
        pctrl.noclip = false;
        pinp.frozen = !req.immediate_play;
        plook.yaw = 0.0; // Facing -Z (straight down the Red Light Green Light field toward the Giant Doll!)
        plook.pitch = -3.0;
    }

    // Spawn Giant Doll if on Plains (level4) or Desert (level3)
    if let Some(arena) = &rlgl_arena {
        red_light::spawn_giant_doll(
            &mut commands,
            &mut models,
            &mut meshes,
            &mut mats,
            &mut images,
            &mut inv_binds,
            &spatial,
            arena,
        );
    }

    // Spawn 11 animated GPU-skinned Crab Game bots
    let bot_count = bots::spawn_match_bots(
        &mut commands,
        &mut models,
        &mut meshes,
        &mut mats,
        &mut images,
        &mut inv_binds,
        &spatial,
        spawn_center,
        is_rlgl,
        match_state.preview_capture,
    );

    // Spawn interactive world weapon pickups (`Stick`, `Bat`, `Knife`, `Pistol`)
    combat::spawn_arena_pickups(
        &mut commands,
        &manifest,
        &mut models,
        &mut meshes,
        &mut mats,
        &mut images,
        &spatial,
        spawn_center,
        is_rlgl,
    );

    // Give the local player a Bat in slot 2 during `--rlgl-preview` so the 4-slot hotbar & viewmodel show off
    if match_state.preview_capture {
        if let Some(bat) = manifest.weapon_by_id("bat") {
            inv.pickup(bat);
        }
        if let Some(pistol) = manifest.weapon_by_id("pistol") {
            inv.slots[1] = Some(state::ItemSlot {
                weapon_id: pistol.id.clone(),
                name: pistol.name.clone(),
                ammo: pistol.max_ammo,
                reserve: pistol.reserve_ammo,
            });
        }
        inv.selected = 0;
    }

    // Spawn 1:1 `GameUI` HUD
    hud::spawn_game_hud(&mut commands);

    match_state.round_number += 1;
    match_state.map_id = active_map.id;
    match_state.map_name = active_map.name.clone();
    match_state.transitioned_to_win = false;
    match_state.total_count = bot_count + 1;
    match_state.alive_count = bot_count + 1;
    match_state.safe_count = 0;
    match_state.chat_log.clear();

    if let Some(arena) = rlgl_arena {
        match_state.rules = ActiveModeRules::RedLightGreenLight(RedLightState::from_arena(&arena));
        match_state.phase = if req.immediate_play {
            MatchPhase::Playing {
                remaining: arena.round_seconds,
            }
        } else {
            MatchPhase::Freeze {
                remaining: arena.freeze_seconds,
            }
        };
        match_state.push_chat(
            format!(
                "Red Light, Green Light on {} - {} players!",
                arena.name,
                bot_count + 1
            ),
            [0.36, 0.96, 0.56],
        );
        if req.immediate_play {
            match_state.push_alert(
                "GREEN LIGHT!",
                "Run to the finish line behind the Giant Doll",
                [0.24, 0.96, 0.44],
                4.0,
            );
        }
    } else {
        match_state.rules = ActiveModeRules::Brawl;
        match_state.phase = if req.immediate_play {
            MatchPhase::Playing { remaining: 90.0 }
        } else {
            MatchPhase::Freeze { remaining: 4.0 }
        };
        match_state.push_chat(
            format!(
                "Arena Brawl on {} - {} players!",
                active_map.name,
                bot_count + 1
            ),
            [0.36, 0.84, 1.0],
        );
    }
}

/// Automated screenshot capture for `--rlgl-preview` -> `target/rlgl-preview.png`.
fn tick_rlgl_preview_capture(
    time: Res<Time>,
    mut timer: Local<f32>,
    mut stage: Local<u8>,
    mut commands: Commands,
    match_state: Res<MatchState>,
    mut exit: MessageWriter<AppExit>,
) {
    if !match_state.preview_capture || !match_state.is_active() {
        return;
    }
    *timer += time.delta_secs();
    let out = std::env::args()
        .skip_while(|a| a != "--out")
        .nth(1)
        .unwrap_or_else(|| "target/rlgl-preview.png".into());
    match *stage {
        0 if *timer >= 2.6 => {
            let _ = std::fs::remove_file(&out);
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(out));
            *stage = 1;
            *timer = 0.0;
        }
        1 if std::path::Path::new(&out).is_file() || *timer >= 4.0 => {
            println!("RLGL preview written to {out}");
            exit.write(AppExit::Success);
        }
        _ => {}
    }
}
