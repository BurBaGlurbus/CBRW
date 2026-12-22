//! Dorm Waiting Room Lobby & Multi-Round Tournament Coordinator (`AppMode::Dorm`).
//!
//! When the player clicks **Start Game** in the Main Menu (or launches `--play-tournament`),
//! `LobbySession.active_tournament` is enabled. Entering `AppMode::Dorm` populates the Dorm
//! waiting room with all 11 animated contestants around the beds, runs a live countdown banner,
//! and launches Round 1 through the 1:1 Loading Screen (`AppMode::Loading -> AppMode::Map`).

use crate::{
    AppMode,
    game::{
        bots::{BOT_GROUND_OFFSET, yaw_facing},
        state::{LobbySession, MatchState},
    },
    ui::loading::{LoadingDestination, LoadingRequest},
    world::models::{ModelsAssets, spawn_animated_player},
};
use bevy::{mesh::skinning::SkinnedMeshInverseBindposes, picking::Pickable, prelude::*};

#[derive(Component)]
pub struct DormLobbyEntity;

#[derive(Component)]
pub struct DormLobbyCountdownText;

/// Spawn the 11 tournament contestants idling in the Winter Dorm waiting room + countdown HUD.
pub fn setup_dorm_lobby(
    mut commands: Commands,
    lobby: Res<LobbySession>,
    mut models: ResMut<ModelsAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut inv_binds: ResMut<Assets<SkinnedMeshInverseBindposes>>,
) {
    if !lobby.active_tournament {
        return;
    }

    // Ring of 11 contestants standing around the Dorm floor facing toward center
    let bots = lobby.alive_bots();
    let n = bots.len().max(1);
    for (i, rp) in bots.iter().enumerate() {
        let angle = (i as f32 / n as f32) * std::f32::consts::TAU + 0.35;
        let radius = 4.6 + (i % 2) as f32 * 1.4;
        let x = angle.cos() * radius;
        let z = angle.sin() * radius;
        let yaw = yaw_facing(-x, -z);
        let clip = if i % 3 == 0 { "Shuffling" } else { "Idle2" };
        let ent = spawn_animated_player(
            &mut commands,
            &mut models,
            &mut meshes,
            &mut materials,
            &mut images,
            &mut inv_binds,
            Vec3::new(x, 0.05 + BOT_GROUND_OFFSET, z),
            Quat::from_rotation_y(yaw),
            clip,
            &rp.hair_key,
            rp.outfit_color,
        );
        commands.entity(ent).insert(DormLobbyEntity);
    }

    let slot = lobby.current_slot();
    let round_label = slot
        .map(|s| {
            format!(
                "ROUND {}/{}: {} ({})",
                lobby.current_round + 1,
                lobby.schedule.len(),
                s.mode.title(),
                s.map_name
            )
        })
        .unwrap_or_else(|| "TOURNAMENT READY".into());

    // Clean Crab Game top-center Waiting Room banner
    commands
        .spawn((
            DormLobbyEntity,
            Pickable::IGNORE,
            GlobalZIndex(25),
            Node {
                position_type: PositionType::Absolute,
                left: percent(50),
                top: px(22.0),
                width: px(580.0),
                margin: UiRect::left(px(-290.0)),
                padding: UiRect::axes(px(22.0), px(14.0)),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(6.0),
                border_radius: BorderRadius::all(px(6.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.05, 0.07, 0.11, 0.80)),
        ))
        .with_children(|box_ui| {
            box_ui.spawn((
                Pickable::IGNORE,
                Text::new(format!(
                    "WAITING ROOM  |  {}/{} PLAYERS",
                    lobby.alive_count(),
                    lobby.roster.len()
                )),
                TextFont::from_font_size(20.0),
                TextColor(Color::srgb(0.32, 0.84, 1.0)),
            ));
            box_ui.spawn((
                Pickable::IGNORE,
                Text::new(round_label),
                TextFont::from_font_size(16.0),
                TextColor(Color::WHITE),
            ));
            box_ui.spawn((
                DormLobbyCountdownText,
                Pickable::IGNORE,
                Text::new("Starting in 6...  ([ENTER] Start Now  |  [ESC] Cancel)"),
                TextFont::from_font_size(15.0),
                TextColor(Color::srgb(0.95, 0.85, 0.35)),
            ));
        });
}

/// Tick the Waiting Room countdown and launch Round 1 via the 1:1 Loading Screen.
pub fn tick_dorm_lobby(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut lobby: ResMut<LobbySession>,
    mut match_state: ResMut<MatchState>,
    mut load_req: ResMut<LoadingRequest>,
    mut next_mode: ResMut<NextState<AppMode>>,
    mut txt_q: Query<&mut Text, With<DormLobbyCountdownText>>,
) {
    if !lobby.active_tournament {
        return;
    }

    lobby.waiting_countdown -= time.delta_secs().min(0.05);
    let secs = lobby.waiting_countdown.ceil().max(0.0) as u32;
    if let Ok(mut t) = txt_q.single_mut() {
        t.0 = format!("Starting in {}...  ([ENTER] Start Now)", secs);
    }

    let launch = lobby.waiting_countdown <= 0.0
        || keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::F5);
    if launch {
        if let Some(slot) = lobby.current_slot() {
            match_state.pending_auto_start = true;
            *load_req = LoadingRequest {
                map_name: slot.map_name.into(),
                mode_name: slot.mode.title().into(),
                destination: LoadingDestination::Map {
                    id: slot.level_id,
                    name: slot.map_name.into(),
                    category: slot.mode.title().into(),
                },
                duration_secs: 1.45,
                preview_frozen_pct: None,
            };
            next_mode.set(AppMode::Loading);
        }
    }
}

pub fn teardown_dorm_lobby(mut commands: Commands, entities: Query<Entity, With<DormLobbyEntity>>) {
    for ent in &entities {
        commands.entity(ent).despawn();
    }
}
