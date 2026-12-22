//! 1:1 Red Light Green Light mode & authoritative match round controller.
//!
//! 1:1 Steam parity:
//! - Spawns Steam's actual `StatueFinal` 5-part skinned model (blue denim overalls `Pants` + `Denim`,
//!   white `Shirt`, white `Shoes`, `Hair0`, `_PlayerModel` + Dani's `Face`) from `target/gameplay/statue_meshes.bin`
//!   at Steam's exact `level3`/`level4` coordinates and `scale = 2.9325` (`1.0 / 0.341`), right in front of the tree.
//! - On Green Light (`doll_yaw = 0.0`), the doll faces `-Z` (away from players, toward the tree);
//!   on Red Light (`doll_yaw = PI`), the doll smoothly rotates 180 degrees (`StatueTurn` + `StatueAlarm` SFX)
//!   to stare straight down the field at the players.
//! - Renders live 1:1 3D digital countdown clocks (`00:00` cyan FreezeTime over `02:00` crisp white Timer)
//!   directly onto BOTH giant black wall `RoundTimer` scoreboards (matching `ss_01` and `ss_10`).
//! - Enforces 1:1 Red Light rules: horizontal movement OR camera turning during Red Light triggers instant
//!   sniper elimination unless hidden behind a rock/wall (line-of-sight raycast from the doll's eyes).

use crate::{
    AppMode,
    effect::vfx::SpawnVfx,
    game::{
        bots::{
            BOT_GROUND_OFFSET, BotContestant, GameMatchEntity, has_doll_line_of_sight,
            sample_ground_y, spawn_sniper_tracer,
        },
        state::{
            ActiveModeRules, GameplayAudio, GameplayManifest, GameplayVisualAssets, LobbySession,
            MatchPhase, MatchState, PlayerVitals, RlglArenaSpec, RlglTransition, SpectatorState,
            is_red_light_violation, step_red_light_cycle,
        },
    },
    ui::{
        fade::{FadeState, TransitionTarget},
        loading::{LoadingDestination, LoadingRequest},
        win_screen::WinBannerConfig,
    },
    world::models::{HumanoidAnimPlayer, ModelsAssets, spawn_animated_player},
};
use avian3d::prelude::*;
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    light::NotShadowCaster,
    mesh::{
        Indices, PrimitiveTopology, VertexAttributeValues,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use fps_controller::{
    player::controller::{FpsController, FpsInput, FpsLook, damage_shake},
    settings::GameSettings,
};

/// Marker for the Giant Red Light Green Light Doll (`StatueFinal`).
#[derive(Component)]
pub struct GiantStatueDoll;

/// Marker + dynamic texture handle for the two giant 3D wall `RoundTimer` scoreboards.
#[derive(Component)]
pub struct WallScoreboardDisplay {
    pub image_handle: Handle<Image>,
    pub last_rendered: (u32, u32),
}

/// Build a Bevy skinned `Mesh` from a slice of `target/gameplay/statue_meshes.bin` (56-byte stride).
fn build_statue_skinned_mesh(bin: &[u8], byte_offset: usize, vert_count: usize) -> Mesh {
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(vert_count);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(vert_count);
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(vert_count);
    let mut joints: Vec<[u16; 4]> = Vec::with_capacity(vert_count);
    let mut weights: Vec<[f32; 4]> = Vec::with_capacity(vert_count);

    let end = (byte_offset + vert_count * 56).min(bin.len());
    for chunk in bin[byte_offset..end].chunks_exact(56) {
        let px = f32::from_le_bytes(chunk[0..4].try_into().unwrap());
        let py = f32::from_le_bytes(chunk[4..8].try_into().unwrap());
        let pz = f32::from_le_bytes(chunk[8..12].try_into().unwrap());
        let nx = f32::from_le_bytes(chunk[12..16].try_into().unwrap());
        let ny = f32::from_le_bytes(chunk[16..20].try_into().unwrap());
        let nz = f32::from_le_bytes(chunk[20..24].try_into().unwrap());
        let u = f32::from_le_bytes(chunk[24..28].try_into().unwrap());
        let v = f32::from_le_bytes(chunk[28..32].try_into().unwrap());
        let j0 = u16::from_le_bytes(chunk[32..34].try_into().unwrap());
        let j1 = u16::from_le_bytes(chunk[34..36].try_into().unwrap());
        let j2 = u16::from_le_bytes(chunk[36..38].try_into().unwrap());
        let j3 = u16::from_le_bytes(chunk[38..40].try_into().unwrap());
        let w0 = f32::from_le_bytes(chunk[40..44].try_into().unwrap());
        let w1 = f32::from_le_bytes(chunk[44..48].try_into().unwrap());
        let w2 = f32::from_le_bytes(chunk[48..52].try_into().unwrap());
        let w3 = f32::from_le_bytes(chunk[52..56].try_into().unwrap());

        positions.push([px, py, pz]);
        normals.push([nx, ny, nz]);
        uvs.push([u, v]);
        joints.push([j0, j1, j2, j3]);
        weights.push([w0, w1, w2, w3]);
    }

    let indices: Vec<u32> = (0..positions.len() as u32).collect();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_JOINT_INDEX,
        VertexAttributeValues::Uint16x4(joints),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Spawn Steam's real 1:1 `StatueFinal` overalls doll at exact `level3`/`level4` coordinates!
#[allow(clippy::too_many_arguments)]
pub fn spawn_giant_doll(
    commands: &mut Commands,
    manifest: &GameplayManifest,
    visuals: &GameplayVisualAssets,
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
    // Feet sit cleanly on the hilltop ground (`BOT_GROUND_OFFSET * statue_scale`)
    let base_pos = Vec3::new(
        raw_pos.x,
        ground_y + BOT_GROUND_OFFSET * arena.statue_scale,
        raw_pos.z,
    );
    // Green Light rest facing: local `-Z` points toward world `-Z` (away from players, facing the tree!)
    let body_rot = Quat::IDENTITY;

    if !manifest.statue_meshes.is_empty() && !visuals.statue_bin.is_empty() {
        let inv_bind_handle = models.ensure_inv_bind(inv_binds);
        let rig = models.manifest.rig.clone();
        let clip_idx = models.find_anim("Idle2").unwrap_or(0);

        let root = commands
            .spawn((
                GameMatchEntity,
                GiantStatueDoll,
                Transform::from_translation(base_pos)
                    .with_rotation(body_rot)
                    .with_scale(Vec3::splat(arena.statue_scale)),
                Visibility::default(),
            ))
            .id();

        let model_root = commands
            .spawn((
                Transform::from_translation(Vec3::new(0.0, 0.39, 0.0))
                    .with_scale(Vec3::splat(rig.player_model_scale)),
                Visibility::default(),
            ))
            .id();
        commands.entity(root).add_child(model_root);

        let arm_tf = Transform {
            translation: Vec3::from_array(rig.armature_pos),
            rotation: Quat::from_xyzw(
                rig.armature_rot[0],
                rig.armature_rot[1],
                rig.armature_rot[2],
                rig.armature_rot[3],
            )
            .normalize(),
            scale: Vec3::from_array(rig.armature_scl),
        };
        let armature = commands.spawn((arm_tf, Visibility::default())).id();
        commands.entity(model_root).add_child(armature);

        let mut joints: Vec<Entity> = Vec::with_capacity(rig.bones.len());
        for b in &rig.bones {
            let tf = Transform {
                translation: Vec3::from_array(b.pos),
                rotation: Quat::from_xyzw(b.rot[0], b.rot[1], b.rot[2], b.rot[3]).normalize(),
                scale: Vec3::from_array(b.scl),
            };
            joints.push(commands.spawn((tf, Visibility::default())).id());
        }
        for (i, b) in rig.bones.iter().enumerate() {
            if b.parent >= 0 && (b.parent as usize) < joints.len() {
                commands
                    .entity(joints[b.parent as usize])
                    .add_child(joints[i]);
            } else {
                commands.entity(armature).add_child(joints[i]);
            }
        }
        let head_joint = joints.get(5).copied().unwrap_or(joints[0]);

        for part in &manifest.statue_meshes {
            for sub in &part.submeshes {
                let mesh_h = meshes.add(build_statue_skinned_mesh(
                    &visuals.statue_bin,
                    sub.byte_offset,
                    sub.vert_count,
                ));
                let tex = match sub.texture.as_deref() {
                    Some("ui/StatueFace.png") => visuals.statue_face.clone(),
                    Some("ui/StatueDenim.png") => visuals.statue_denim.clone(),
                    _ => None,
                };
                let mat_h = materials.add(StandardMaterial {
                    base_color: Color::srgb(sub.color[0], sub.color[1], sub.color[2]),
                    base_color_texture: tex,
                    perceptual_roughness: 0.78,
                    metallic: 0.0,
                    ..default()
                });
                let child = commands
                    .spawn((
                        Mesh3d(mesh_h),
                        MeshMaterial3d(mat_h),
                        SkinnedMesh {
                            inverse_bindposes: inv_bind_handle.clone(),
                            joints: joints.clone(),
                        },
                        NoFrustumCulling,
                        Transform::IDENTITY,
                    ))
                    .id();
                commands.entity(model_root).add_child(child);
            }
        }

        commands.entity(root).insert(HumanoidAnimPlayer {
            clip_index: clip_idx,
            time: 0.0,
            speed: 0.65,
            looping: true,
            joints,
            head_joint,
        });
        return;
    }

    // Fallback if statue_meshes.bin is absent
    let root = spawn_animated_player(
        commands, models, meshes, materials, images, inv_binds, base_pos, body_rot, "Idle2",
        "Hair0", None,
    );
    commands.entity(root).insert((
        GameMatchEntity,
        GiantStatueDoll,
        Transform::from_translation(base_pos)
            .with_rotation(body_rot)
            .with_scale(Vec3::splat(arena.statue_scale)),
    ));
}

/// Spawn live 1:1 3D wall `RoundTimer` displays on both giant black screens behind the Giant Doll!
pub fn spawn_wall_scoreboards(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    arena: &RlglArenaSpec,
) {
    if arena.timer_boards.is_empty() {
        return;
    }
    let init_img = render_scoreboard_image(0, arena.round_seconds as u32);
    let img_handle = images.add(init_img);
    let quad_mesh = meshes.add(Rectangle::new(25.2, 14.6));
    let mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        base_color_texture: Some(img_handle.clone()),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });

    for (idx, pos) in arena.timer_boards.iter().enumerate() {
        let mut ent = commands.spawn((
            GameMatchEntity,
            NotShadowCaster,
            Mesh3d(quad_mesh.clone()),
            MeshMaterial3d(mat.clone()),
            // Face +Z toward players looking at the back wall (`z = -150.7`)
            Transform::from_translation(Vec3::from_array(*pos)),
        ));
        // Only the first board needs the controller component since both share `img_handle`
        if idx == 0 {
            ent.insert(WallScoreboardDisplay {
                image_handle: img_handle.clone(),
                last_rendered: (u32::MAX, u32::MAX),
            });
        }
    }
}

/// Crisp 5x7 monospace bitmap glyphs for `0-9` and `:` (matching Steam's `RoundTimer` LCD clock!).
fn digit_bitmap(ch: char) -> [u8; 7] {
    match ch {
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        ':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
        _ => [0; 7],
    }
}

fn draw_text_px(
    rgba: &mut [u8],
    w: usize,
    h: usize,
    text: &str,
    center_x: usize,
    top_y: usize,
    scale: usize,
    color: [u8; 4],
) {
    let char_w = 5 * scale;
    let gap = 2 * scale;
    let total_w = text.len() * char_w + text.len().saturating_sub(1) * gap;
    let start_x = center_x.saturating_sub(total_w / 2);
    for (ci, ch) in text.chars().enumerate() {
        let bm = digit_bitmap(ch);
        let gx = start_x + ci * (char_w + gap);
        for (row, &bits) in bm.iter().enumerate() {
            for col in 0..5 {
                if (bits & (1 << (4 - col))) != 0 {
                    for sy in 0..scale {
                        let py = top_y + row * scale + sy;
                        if py >= h {
                            continue;
                        }
                        for sx in 0..scale {
                            let px = gx + col * scale + sx;
                            if px >= w {
                                continue;
                            }
                            let idx = (py * w + px) * 4;
                            rgba[idx..idx + 4].copy_from_slice(&color);
                        }
                    }
                }
            }
        }
    }
}

fn render_scoreboard_image(freeze_secs: u32, round_secs: u32) -> Image {
    let w = 512usize;
    let h = 256usize;
    let mut rgba = vec![0u8; w * h * 4]; // Transparent background so the real ScreenMaterial board shows behind!

    let freeze_str = format!("{:02}:{:02}", freeze_secs / 60, freeze_secs % 60);
    let round_str = format!("{:02}:{:02}", round_secs / 60, round_secs % 60);

    // Top smaller cyan-blue `FreezeTime` (`00:00` / `00:05`), matching `ss_10`!
    draw_text_px(
        &mut rgba,
        w,
        h,
        &freeze_str,
        w / 2,
        40,
        5,
        [48, 152, 255, 255],
    );
    // Main crisp bold white `Timer` (`02:00`, `01:58`, etc.), matching `ss_01` & `ss_10`!
    draw_text_px(
        &mut rgba,
        w,
        h,
        &round_str,
        w / 2,
        102,
        13,
        [252, 252, 252, 255],
    );

    Image::new(
        Extent3d {
            width: w as u32,
            height: h as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    )
}

/// Update the 3D wall `RoundTimer` scoreboard textures whenever the displayed second changes.
pub fn update_wall_scoreboards(
    match_state: Res<MatchState>,
    mut images: ResMut<Assets<Image>>,
    mut boards: Query<&mut WallScoreboardDisplay>,
) {
    if !match_state.is_active() {
        return;
    }
    let freeze_s = match_state.freeze_remaining().ceil() as u32;
    let round_s = match match_state.phase {
        MatchPhase::Freeze { .. } => 120,
        _ => match_state.time_remaining().ceil() as u32,
    };
    for mut board in &mut boards {
        if board.last_rendered != (freeze_s, round_s) {
            board.last_rendered = (freeze_s, round_s);
            if let Some(mut img) = images.get_mut(&board.image_handle) {
                *img = render_scoreboard_image(freeze_s, round_s);
            }
        }
    }
}

/// Smoothly rotate the Giant Doll's `StatueFinal` root 180 degrees between Green Light (`0`) and Red Light (`PI`).
pub fn animate_giant_doll(
    match_state: Res<MatchState>,
    mut dolls: Query<&mut Transform, With<GiantStatueDoll>>,
) {
    let ActiveModeRules::RedLightGreenLight(rl) = &match_state.rules else {
        return;
    };
    for mut tf in &mut dolls {
        // 0.0 = facing -Z (away from players toward the tree); PI = facing +Z (staring at players!)
        tf.rotation = Quat::from_rotation_y(rl.doll_yaw);
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct RoundTransitionRes<'w> {
    pub lobby: ResMut<'w, LobbySession>,
    pub load_req: ResMut<'w, LoadingRequest>,
    pub winner_res: ResMut<'w, WinBannerConfig>,
    pub fade: ResMut<'w, FadeState>,
}

/// Authoritative match state machine tick: Freeze countdown -> Active Play -> Mode rules -> RoundOver -> Next Round / WinScreen.
#[allow(clippy::too_many_arguments)]
pub fn tick_match_loop(
    time: Res<Time>,
    spatial: SpatialQuery,
    mut commands: Commands,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut vitals: ResMut<PlayerVitals>,
    mut spectator: ResMut<SpectatorState>,
    mut tr: RoundTransitionRes,
    mut vfx: MessageWriter<SpawnVfx>,
    mut player_q: Query<(
        &Transform,
        &LinearVelocity,
        &FpsLook,
        &mut FpsController,
        &mut FpsInput,
    )>,
    mut bots_q: Query<(&Transform, &mut BotContestant)>,
) {
    if !match_state.is_active() {
        return;
    }
    let dt = time.delta_secs().min(0.05);

    if let Some(alert) = &mut match_state.alert {
        alert.remaining -= dt;
        if alert.remaining <= 0.0 {
            match_state.alert = None;
        }
    }
    for entry in &mut match_state.chat_log {
        entry.age += dt;
    }
    match_state.chat_log.retain(|e| e.age < 9.5);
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
            for (_, _, look, _, mut inp) in &mut player_q {
                inp.frozen = true;
                vitals.last_look_yaw = look.yaw;
                vitals.last_look_pitch = look.pitch;
            }
            let next = remaining - dt;
            if next <= 0.0 {
                for (_, _, _, _, mut inp) in &mut player_q {
                    inp.frozen = false;
                }
                match_state.intro_dismissed = true;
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
                }
            } else {
                match_state.phase = MatchPhase::Freeze { remaining: next };
            }
        }
        MatchPhase::Playing { remaining } => {
            for (_, _, _, _, mut inp) in &mut player_q {
                inp.frozen = !vitals.alive;
            }
            let next_rem = (remaining - dt).max(0.0);

            let mut rl_transition = None;
            let mut rl_snapshot = None;
            if let ActiveModeRules::RedLightGreenLight(rl) = &mut match_state.rules {
                let next_g = 2.8 + fastrand::f32() * 2.8;
                let next_r = 2.1 + fastrand::f32() * 1.8;
                rl_transition = step_red_light_cycle(rl, dt, next_g, next_r);
                rl_snapshot = Some(rl.clone());
            }

            // 1:1 Steam audio cues (`StatueTurn`, `RedLight`, `StatueAlarm`, `GreenLight`) — no fake banner clutter!
            if let Some(tr) = rl_transition {
                match tr {
                    RlglTransition::TurnToRed => {
                        audio.play(&mut commands, "statue_turn", 0.60, vol);
                        audio.play(&mut commands, "statue_alarm", 0.42, vol);
                    }
                    RlglTransition::RedActive => {
                        audio.play(&mut commands, "red_light", 0.78, vol);
                    }
                    RlglTransition::TurnToGreen => {
                        audio.play(&mut commands, "statue_turn", 0.48, vol);
                    }
                    RlglTransition::GreenActive => {
                        audio.play(&mut commands, "green_light", 0.72, vol);
                    }
                }
            }

            // Local player SafeZone + Red Light violation check (movement OR camera turn + LOS rock cover!)
            if let Some(rl) = &rl_snapshot {
                if vitals.alive {
                    if let Ok((ptf, pvel, plook, mut pctrl, _)) = player_q.single_mut() {
                        let dyaw = (plook.yaw - vitals.last_look_yaw).abs();
                        let dpitch = (plook.pitch - vitals.last_look_pitch).abs();
                        let look_speed_deg = (dyaw + dpitch) / dt.max(0.001);
                        vitals.last_look_yaw = plook.yaw;
                        vitals.last_look_pitch = plook.pitch;

                        if !pctrl.noclip {
                            if rl.is_pos_safe(ptf.translation) && !vitals.safe {
                                vitals.safe = true;
                                vfx.write(SpawnVfx::at(
                                    "ScoreVisuals",
                                    ptf.translation + Vec3::Y * 1.4,
                                ));
                                match_state.push_alert(
                                    "SAFE!",
                                    "You crossed the finish line",
                                    [0.24, 0.96, 0.56],
                                    2.8,
                                );
                                match_state
                                    .push_chat("You reached the finish line!", [0.32, 0.98, 0.56]);
                            } else {
                                let hspeed = Vec2::new(pvel.x, pvel.z).length();
                                if is_red_light_violation(
                                    rl,
                                    hspeed,
                                    look_speed_deg,
                                    ptf.translation,
                                ) {
                                    let doll_eye = rl.statue_pos + Vec3::new(0.0, 6.4, 0.0);
                                    if has_doll_line_of_sight(
                                        &spatial,
                                        doll_eye,
                                        ptf.translation + Vec3::Y * 0.6,
                                    ) {
                                        spawn_sniper_tracer(
                                            &mut commands,
                                            doll_eye,
                                            ptf.translation + Vec3::Y * 0.8,
                                        );
                                        audio.play(&mut commands, "ar_shot", 0.62, vol);
                                        audio.play(&mut commands, "bullet_hit", 0.75, vol);
                                        damage_shake(&mut pctrl, 1.0);
                                        vfx.write(SpawnVfx::at("ExplodedPlayer", ptf.translation));
                                        vitals.apply_damage(999.0, "Caught moving on Red Light");
                                        spectator.active = true;
                                        match_state.push_alert(
                                            "ELIMINATED!",
                                            "You moved during Red Light",
                                            [1.0, 0.22, 0.22],
                                            3.2,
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
            }

            let is_race_mode = matches!(
                match_state.rules,
                ActiveModeRules::RedLightGreenLight(_) | ActiveModeRules::SteppingStones(_)
            );
            let mut end_round = false;
            if next_rem <= 0.0 {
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
                } else if let ActiveModeRules::SteppingStones(ss) = &match_state.rules {
                    if vitals.alive && !vitals.safe {
                        vitals.apply_damage(999.0, "Ran out of time");
                        spectator.active = true;
                    }
                    for (btf, mut bot) in &mut bots_q {
                        if bot.alive && !bot.safe && !ss.is_pos_safe(btf.translation) {
                            bot.alive = false;
                            bot.death_collapse = 0.01;
                        }
                    }
                }
                end_round = true;
            } else if is_race_mode {
                if alive_total == 0 || (alive_total > 0 && safe_total == alive_total) {
                    end_round = true;
                }
            } else if alive_total <= 1 {
                end_round = true;
            }

            if end_round {
                // Sync final round eliminations back into authoritative `LobbySession` roster
                if !vitals.alive {
                    tr.lobby.mark_eliminated(0);
                }
                for (_, bot) in &bots_q {
                    if !bot.alive {
                        tr.lobby.mark_eliminated(bot.roster_id);
                    }
                }

                audio.play(&mut commands, "round_end", 0.72, vol);
                let local_won = vitals.alive && (!is_race_mode || vitals.safe);
                let winner_name = if local_won {
                    "You".to_string()
                } else if !surviving_name.is_empty() {
                    surviving_name
                } else {
                    "Nobody".to_string()
                };
                tr.winner_res.winner_name = winner_name.clone();
                tr.winner_res.prize_text = if local_won {
                    "Won $1,000,000!".to_string()
                } else {
                    format!("{} won the match!", winner_name)
                };
                let rem_survivors = tr.lobby.alive_count();
                let sub = if tr.lobby.active_tournament && rem_survivors >= 2 {
                    format!("{} survivors advance to the next round!", rem_survivors)
                } else {
                    format!("Winner: {}", winner_name)
                };
                match_state.push_alert(
                    if local_won {
                        "ROUND SURVIVED!"
                    } else {
                        "ROUND OVER!"
                    },
                    sub,
                    if local_won {
                        [1.0, 0.88, 0.24]
                    } else {
                        [0.95, 0.38, 0.32]
                    },
                    4.2,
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
                if tr.lobby.active_tournament {
                    if let Some(next_slot) = tr.lobby.advance_after_round() {
                        match_state.pending_auto_start = true;
                        *tr.load_req = LoadingRequest {
                            map_name: next_slot.map_name.into(),
                            mode_name: next_slot.mode.title().into(),
                            destination: LoadingDestination::Map {
                                id: next_slot.level_id,
                                name: next_slot.map_name.into(),
                                category: next_slot.mode.title().into(),
                            },
                            duration_secs: 1.45,
                            preview_frozen_pct: None,
                        };
                        tr.fade
                            .start_transition(TransitionTarget::Mode(AppMode::Loading));
                    } else {
                        tr.winner_res.winner_name = tr.lobby.winner_name.clone();
                        tr.winner_res.prize_text = if tr.lobby.winner_name == "You" {
                            "Won $1,000,000!".to_string()
                        } else {
                            format!("{} won the tournament!", tr.lobby.winner_name)
                        };
                        tr.fade
                            .start_transition(TransitionTarget::Mode(AppMode::WinScreen));
                    }
                } else {
                    tr.fade
                        .start_transition(TransitionTarget::Mode(AppMode::WinScreen));
                }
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
