//! Core playable gameplay loop (`source/game/`):
//! - `state`     - Authoritative match/round state machine, vitals, 4-slot inventory, RLGL rules, Steam assets
//! - `bots`      - 11 GPU-skinned animated Crab Game bots in 1:1 blue tracksuits facing forward (`-Z`)
//! - `red_light` - 1:1 Red Light Green Light (real `StatueFinal` overalls doll, 3D wall `RoundTimer` boards, sniper + LOS)
//! - `combat`    - First-person weapon viewmodels, punching/shoving, pickups, fall damage, spectator camera
//! - `hud`       - 1:1 `GameUI` HUD (top-center hotbar + real Steam icons, top-right `Jeff_icon`, bottom-right `HollowCircle` HP, left `IntroUI`)

pub mod bots;
pub mod combat;
pub mod hud;
pub mod red_light;
pub mod state;

use crate::{AppMode, map::explorer::ActiveMap, sound::PcmClip, world::models::ModelsAssets};
use avian3d::prelude::*;
use bevy::{
    ecs::system::SystemParam,
    mesh::skinning::SkinnedMeshInverseBindposes,
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};
use fps_controller::player::controller::{FpsController, FpsInput, FpsLook, reset_player};
use state::{
    ActiveModeRules, GameplayAudio, GameplayManifest, GameplayVisualAssets, InventoryState,
    MatchPhase, MatchState, PlayerVitals, RedLightState, SpectatorState, StartMatchRequest,
    ensure_gameplay_imported, load_gameplay_audio, load_gameplay_visuals,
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
        .init_resource::<GameplayVisualAssets>()
        .insert_resource(MatchState {
            pending_auto_start: auto_play,
            preview_capture: preview,
            ..default()
        })
        .init_resource::<PlayerVitals>()
        .init_resource::<InventoryState>()
        .init_resource::<SpectatorState>()
        .add_message::<StartMatchRequest>()
        .add_systems(Startup, init_gameplay_assets)
        .add_systems(OnExit(AppMode::Map), cleanup_match_on_exit)
        .add_systems(
            Update,
            (
                handle_match_hotkeys_and_autostart,
                handle_start_match_requests,
                red_light::tick_match_loop,
                red_light::animate_giant_doll,
                red_light::update_wall_scoreboards,
                bots::tick_match_bots,
                bots::tick_footstep_dust,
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
        );
    Ok(())
}

fn init_gameplay_assets(
    manifest: Res<GameplayManifest>,
    mut clips: ResMut<Assets<PcmClip>>,
    mut images: ResMut<Assets<Image>>,
    mut audio: ResMut<GameplayAudio>,
    mut visuals: ResMut<GameplayVisualAssets>,
) {
    *audio = load_gameplay_audio(&manifest, &mut clips);
    *visuals = load_gameplay_visuals(&manifest, &mut images);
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

#[derive(SystemParam)]
struct MatchSpawnAssets<'w> {
    models: ResMut<'w, ModelsAssets>,
    meshes: ResMut<'w, Assets<Mesh>>,
    mats: ResMut<'w, Assets<StandardMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    inv_binds: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
}

/// Cleanly teardown any prior match entities and spawn a fresh playable round on the active map.
#[allow(clippy::too_many_arguments)]
fn handle_start_match_requests(
    mut requests: MessageReader<StartMatchRequest>,
    mut commands: Commands,
    active_map: Res<ActiveMap>,
    manifest: Res<GameplayManifest>,
    visuals: Res<GameplayVisualAssets>,
    spatial: SpatialQuery,
    mut assets: MatchSpawnAssets,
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

    if let Ok((p_ent, mut ptf, mut pvel, mut pctrl, mut pinp, mut plook)) = player_q.single_mut() {
        let px = spawn_center.x;
        let pz = if match_state.preview_capture && is_rlgl {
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
        plook.yaw = 0.0; // Facing -Z straight downfield toward the Giant Doll!
        plook.pitch = -3.0;
        vitals.last_look_yaw = plook.yaw;
        vitals.last_look_pitch = plook.pitch;
    }

    // Spawn real 1:1 StatueFinal overalls doll + live 3D wall RoundTimer scoreboards!
    if let Some(arena) = &rlgl_arena {
        red_light::spawn_giant_doll(
            &mut commands,
            &manifest,
            &visuals,
            &mut assets.models,
            &mut assets.meshes,
            &mut assets.mats,
            &mut assets.images,
            &mut assets.inv_binds,
            &spatial,
            arena,
        );
        red_light::spawn_wall_scoreboards(
            &mut commands,
            &mut assets.meshes,
            &mut assets.mats,
            &mut assets.images,
            arena,
        );
    }

    let bot_count = bots::spawn_match_bots(
        &mut commands,
        &mut assets.models,
        &mut assets.meshes,
        &mut assets.mats,
        &mut assets.images,
        &mut assets.inv_binds,
        &spatial,
        spawn_center,
        is_rlgl,
        match_state.preview_capture,
    );

    // Spawn world weapon pickups only on Arena Brawl maps (RLGL is 1:1 empty-handed!)
    combat::spawn_arena_pickups(
        &mut commands,
        &manifest,
        &mut assets.models,
        &mut assets.meshes,
        &mut assets.mats,
        &mut assets.images,
        &spatial,
        spawn_center,
        is_rlgl,
    );

    // Spawn 1:1 `GameUI` HUD using Steam's exact sprites (`Jeff_icon`, `HollowCircle`, weapon icons)
    hud::spawn_game_hud(&mut commands, &visuals);

    match_state.round_number += 1;
    match_state.map_id = active_map.id;
    match_state.map_name = active_map.name.clone();
    match_state.transitioned_to_win = false;
    match_state.intro_dismissed = req.immediate_play;
    match_state.alert = None;
    match_state.total_count = bot_count + 1;
    match_state.alive_count = bot_count + 1;
    match_state.safe_count = 0;
    match_state.chat_log.clear();

    if let Some(arena) = rlgl_arena {
        match_state.mode_title = "Red Light Green Light".into();
        match_state.mode_description = arena.intro_description.clone();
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
    } else {
        match_state.mode_title = "Arena Brawl".into();
        match_state.mode_description =
            "Pick up weapons around the arena [E], shove players with LMB, and be the last one standing!"
                .into();
        match_state.rules = ActiveModeRules::Brawl;
        match_state.phase = if req.immediate_play {
            MatchPhase::Playing { remaining: 90.0 }
        } else {
            MatchPhase::Freeze { remaining: 4.0 }
        };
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
        0 if *timer >= 1.8 => {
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
