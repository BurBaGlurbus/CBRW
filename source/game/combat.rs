//! First-person combat, hands/weapon viewmodel, world item pickups, fall/void damage, and spectator camera.

use crate::{
    effect::vfx::SpawnVfx,
    game::{
        bots::{BotContestant, GameMatchEntity, damage_bot, sample_ground_y, spawn_sniper_tracer},
        state::{
            GameplayAudio, GameplayManifest, InventoryState, MatchPhase, MatchState,
            PUNCH_COOLDOWN, PUNCH_DAMAGE, PUNCH_KNOCKBACK, PUNCH_RANGE, PlayerVitals,
            SpectatorState, StartMatchRequest, WeaponSpec,
        },
    },
    world::models::{ModelsAssets, build_static_bevy_mesh, make_pbr_material},
};
use avian3d::prelude::*;
use bevy::{
    input::mouse::AccumulatedMouseScroll,
    light::NotShadowCaster,
    prelude::*,
    window::{CursorGrabMode, CursorOptions},
};
use fps_controller::{
    player::controller::{FpsCamera, FpsController, Landed, damage_shake, gun_shake, push_shake},
    settings::GameSettings,
};

/// Floating world item pickup (`[E]` to pick up into one of the 4 hotbar slots).
#[derive(Component)]
pub struct WorldItemPickup {
    pub weapon_id: String,
    pub display_name: String,
    pub base_y: f32,
    pub phase: f32,
}

/// First-person right hand / weapon viewmodel container attached as a child of the FPS camera.
#[derive(Component)]
pub struct ViewmodelRoot {
    pub shown_weapon_id: Option<String>,
}

/// Helper: spawn a real imported weapon 3D mesh from `ModelsAssets::manifest.weapons` (fallback stylized box).
fn spawn_weapon_mesh_children(
    commands: &mut Commands,
    parent: Entity,
    mesh_hint: &str,
    scale: f32,
    models: &mut ModelsAssets,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) {
    let found = models
        .manifest
        .weapons
        .iter()
        .find(|w| w.name.eq_ignore_ascii_case(mesh_hint))
        .or_else(|| {
            let low = mesh_hint.to_ascii_lowercase();
            models
                .manifest
                .weapons
                .iter()
                .find(|w| w.name.to_ascii_lowercase().contains(&low))
        })
        .cloned();

    if let Some(wep) = found {
        let bin = models.static_bin.clone();
        // Auto-normalize raw Unity/Blender mesh extents to `scale` meters so giant raw meshes
        // (e.g. Bat = 21.7 raw units, Stick = 5.0, Pistol = 4.0) fit hand/pickup proportions cleanly.
        let mut min_p = Vec3::splat(f32::INFINITY);
        let mut max_p = Vec3::splat(f32::NEG_INFINITY);
        for sub in &wep.submeshes {
            let start = sub.byte_offset;
            let end = (start + sub.vert_count * 32).min(bin.len());
            for chunk in bin[start..end].chunks_exact(32) {
                let x = f32::from_le_bytes(chunk[0..4].try_into().unwrap());
                let y = f32::from_le_bytes(chunk[4..8].try_into().unwrap());
                let z = f32::from_le_bytes(chunk[8..12].try_into().unwrap());
                let v = Vec3::new(x, y, z);
                min_p = min_p.min(v);
                max_p = max_p.max(v);
            }
        }
        let extent = (max_p - min_p).max(Vec3::splat(0.01));
        let max_dim = extent.x.max(extent.y).max(extent.z);
        let norm_scale = (scale / max_dim).clamp(0.01, 2.0);
        let center_off = -((min_p + max_p) * 0.5) * norm_scale;

        for sub in &wep.submeshes {
            let mesh = build_static_bevy_mesh(&bin, sub);
            let mat = make_pbr_material(&sub.material, models, images, mats);
            let child = commands
                .spawn((
                    GameMatchEntity,
                    NotShadowCaster,
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(mat),
                    Transform::from_translation(center_off).with_scale(Vec3::splat(norm_scale)),
                ))
                .id();
            commands.entity(parent).add_child(child);
        }
    } else {
        let child = commands
            .spawn((
                GameMatchEntity,
                NotShadowCaster,
                Mesh3d(meshes.add(Cuboid::new(0.12, 0.12, 0.65))),
                MeshMaterial3d(mats.add(StandardMaterial {
                    base_color: Color::srgb(0.68, 0.52, 0.34),
                    ..default()
                })),
                Transform::from_scale(Vec3::splat(scale)),
            ))
            .id();
        commands.entity(parent).add_child(child);
    }
}

/// Spawn world item pickups (`Stick`, `Bat`, `Knife`, `Pistol`) near the arena spawn area.
#[allow(clippy::too_many_arguments)]
pub fn spawn_arena_pickups(
    commands: &mut Commands,
    manifest: &GameplayManifest,
    models: &mut ModelsAssets,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    spatial: &SpatialQuery,
    spawn_center: Vec3,
    is_rlgl: bool,
) {
    let offsets = if is_rlgl {
        [
            Vec3::new(-4.5, 0.0, -5.5),
            Vec3::new(4.5, 0.0, -5.5),
            Vec3::new(-8.0, 0.0, -16.0),
            Vec3::new(8.0, 0.0, -16.0),
        ]
    } else {
        [
            Vec3::new(-3.5, 0.0, -3.5),
            Vec3::new(3.5, 0.0, -3.5),
            Vec3::new(-3.5, 0.0, 3.5),
            Vec3::new(3.5, 0.0, 3.5),
        ]
    };

    for (idx, spec) in manifest.weapons.iter().take(offsets.len()).enumerate() {
        let p = spawn_center + offsets[idx];
        let gy = sample_ground_y(spatial, p.x, spawn_center.y, p.z);
        let root = commands
            .spawn((
                GameMatchEntity,
                WorldItemPickup {
                    weapon_id: spec.id.clone(),
                    display_name: spec.name.clone(),
                    base_y: gy + 0.95,
                    phase: idx as f32 * 1.4,
                },
                Transform::from_xyz(p.x, gy + 0.95, p.z),
                Visibility::default(),
            ))
            .id();
        spawn_weapon_mesh_children(
            commands,
            root,
            &spec.mesh_hint,
            spec.viewmodel_scale * 1.25,
            models,
            meshes,
            mats,
            images,
        );
    }
}

/// Ensure the FPS camera has a first-person right-hand/weapon `ViewmodelRoot` during active play.
pub fn sync_viewmodel(
    time: Res<Time>,
    mut commands: Commands,
    manifest: Res<GameplayManifest>,
    mut models: ResMut<ModelsAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    match_state: Res<MatchState>,
    vitals: Res<PlayerVitals>,
    inv: Res<InventoryState>,
    cam_q: Query<Entity, With<FpsCamera>>,
    player_vel_q: Query<&LinearVelocity, With<FpsController>>,
    mut vm_q: Query<(
        Entity,
        &mut ViewmodelRoot,
        &mut Transform,
        &mut Visibility,
        Option<&Children>,
    )>,
) {
    if !match_state.is_active() {
        return;
    }

    let Ok(cam_ent) = cam_q.single() else {
        return;
    };

    // Spawn root viewmodel node on the FPS camera if missing
    if vm_q.is_empty() {
        let vm = commands
            .spawn((
                GameMatchEntity,
                ViewmodelRoot {
                    shown_weapon_id: Some("__init__".into()),
                },
                Transform::from_xyz(0.32, -0.32, -0.55),
                Visibility::Visible,
            ))
            .id();
        commands.entity(cam_ent).add_child(vm);
        return;
    }

    let wanted_id = inv.active_slot().map(|s| s.weapon_id.clone());
    let speed = player_vel_q
        .single()
        .map(|v| Vec2::new(v.x, v.z).length())
        .unwrap_or(0.0);
    let t = time.elapsed_secs();

    for (vm_ent, mut vm, mut tf, mut vis, children) in &mut vm_q {
        *vis = if vitals.alive {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };

        // Rebuild viewmodel child mesh whenever equipped slot changes
        if vm.shown_weapon_id != wanted_id {
            vm.shown_weapon_id = wanted_id.clone();
            if let Some(kids) = children {
                for child in kids.iter() {
                    commands.entity(child).despawn();
                }
            }
            if let Some(wid) = &wanted_id {
                if let Some(spec) = manifest.weapon_by_id(wid) {
                    spawn_weapon_mesh_children(
                        &mut commands,
                        vm_ent,
                        &spec.mesh_hint,
                        spec.viewmodel_scale,
                        &mut models,
                        &mut meshes,
                        &mut mats,
                        &mut images,
                    );
                }
            } else {
                // Default stylized Crab Game right fist + blue tracksuit sleeve!
                let sleeve = commands
                    .spawn((
                        GameMatchEntity,
                        NotShadowCaster,
                        Mesh3d(meshes.add(Cuboid::new(0.11, 0.11, 0.34))),
                        MeshMaterial3d(mats.add(StandardMaterial {
                            base_color: Color::srgb(0.15, 0.56, 0.94),
                            ..default()
                        })),
                        Transform::from_xyz(0.0, -0.02, 0.14),
                    ))
                    .id();
                let fist = commands
                    .spawn((
                        GameMatchEntity,
                        NotShadowCaster,
                        Mesh3d(meshes.add(Cuboid::new(0.105, 0.105, 0.12))),
                        MeshMaterial3d(mats.add(StandardMaterial {
                            base_color: Color::srgb(0.92, 0.76, 0.62),
                            ..default()
                        })),
                        Transform::from_xyz(0.0, 0.0, -0.06),
                    ))
                    .id();
                commands.entity(vm_ent).add_children(&[sleeve, fist]);
            }
        }

        // Smooth walk bob + melee swing / gun recoil pose
        let base_off = wanted_id
            .as_deref()
            .and_then(|id| manifest.weapon_by_id(id))
            .map(|w| Vec3::from_array(w.viewmodel_offset))
            .unwrap_or(Vec3::new(0.30, -0.28, -0.48));
        let bob_amp = (speed / 13.0).clamp(0.0, 1.0);
        let bob = Vec3::new(
            (t * 7.5).cos() * 0.016 * bob_amp,
            (t * 15.0).sin().abs() * 0.018 * bob_amp,
            0.0,
        );
        let swing = (inv.swing_anim * std::f32::consts::PI).sin();
        let recoil = inv.recoil_anim;
        tf.translation =
            base_off + bob + Vec3::new(-swing * 0.18, swing * 0.06, -swing * 0.24 + recoil * 0.10);
        tf.rotation = Quat::from_euler(
            EulerRot::YXZ,
            swing * 0.55,
            -swing * 0.65 + recoil * 0.35,
            swing * 0.35,
        );
    }
}

/// Handle hotbar switching (`1..4` / mouse wheel), cooldown/animation decay, and pistol reload (`R`).
pub fn tick_inventory_slots(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    scroll: Res<AccumulatedMouseScroll>,
    manifest: Res<GameplayManifest>,
    match_state: Res<MatchState>,
    vitals: Res<PlayerVitals>,
    mut inv: ResMut<InventoryState>,
) {
    if !match_state.is_active() {
        return;
    }
    let dt = time.delta_secs().min(0.05);
    inv.attack_cooldown = (inv.attack_cooldown - dt).max(0.0);
    inv.swing_anim = (inv.swing_anim - dt * 3.8).max(0.0);
    inv.recoil_anim = (inv.recoil_anim - dt * 6.5).max(0.0);
    inv.tick_reload(dt, &manifest);

    if !vitals.alive {
        inv.nearby_pickup_label = None;
        return;
    }

    for (idx, code) in [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
    ]
    .iter()
    .enumerate()
    {
        if keys.just_pressed(*code) {
            inv.selected = idx;
            inv.reload_timer = 0.0;
        }
    }
    if scroll.delta.y.abs() > 0.01 {
        let dir = if scroll.delta.y > 0.0 { 3 } else { 1 };
        inv.selected = (inv.selected + dir) % 4;
        inv.reload_timer = 0.0;
    }

    if keys.just_pressed(KeyCode::KeyR) {
        if let Some(wid) = inv.active_slot().map(|s| s.weapon_id.clone()) {
            if let Some(spec) = manifest.weapon_by_id(&wid) {
                inv.start_reload(spec);
            }
        }
    }
}

/// Animate floating world pickups and handle `[E]` pick-up and `[Q]` drop.
#[allow(clippy::too_many_arguments)]
pub fn tick_world_pickups(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    manifest: Res<GameplayManifest>,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut models: ResMut<ModelsAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    spatial: SpatialQuery,
    mut match_state: ResMut<MatchState>,
    vitals: Res<PlayerVitals>,
    mut inv: ResMut<InventoryState>,
    player_q: Query<&Transform, With<FpsController>>,
    mut pickups: Query<(Entity, &mut Transform, &mut WorldItemPickup), Without<FpsController>>,
) {
    if !match_state.is_active() {
        return;
    }
    let dt = time.delta_secs().min(0.05);

    for (_, mut tf, mut item) in &mut pickups {
        item.phase += dt * 2.2;
        tf.translation.y = item.base_y + item.phase.sin() * 0.14;
        tf.rotate_y(dt * 1.4);
    }

    if !vitals.alive {
        return;
    }
    let Ok(ptf) = player_q.single() else {
        return;
    };

    if keys.just_pressed(KeyCode::KeyQ) {
        if let Some(dropped) = inv.drop_selected() {
            if let Some(spec) = manifest.weapon_by_id(&dropped.weapon_id) {
                let drop_p = ptf.translation + Vec3::new(0.0, 0.4, -1.6);
                let gy = sample_ground_y(&spatial, drop_p.x, ptf.translation.y, drop_p.z);
                let root = commands
                    .spawn((
                        GameMatchEntity,
                        WorldItemPickup {
                            weapon_id: spec.id.clone(),
                            display_name: spec.name.clone(),
                            base_y: gy + 0.85,
                            phase: 0.0,
                        },
                        Transform::from_xyz(drop_p.x, gy + 0.85, drop_p.z),
                        Visibility::default(),
                    ))
                    .id();
                spawn_weapon_mesh_children(
                    &mut commands,
                    root,
                    &spec.mesh_hint,
                    spec.viewmodel_scale * 1.25,
                    &mut models,
                    &mut meshes,
                    &mut mats,
                    &mut images,
                );
            }
        }
    }

    let mut best: Option<(Entity, f32, String, String)> = None;
    for (ent, tf, item) in &pickups {
        let d = tf.translation.distance(ptf.translation);
        if d <= 3.2 && best.as_ref().map(|b| d < b.1).unwrap_or(true) {
            best = Some((ent, d, item.weapon_id.clone(), item.display_name.clone()));
        }
    }
    inv.nearby_pickup_label = best.as_ref().map(|b| format!("[E] Pick up {}", b.3));

    if keys.just_pressed(KeyCode::KeyE) {
        if let Some((ent, _, wid, name)) = best {
            if let Some(spec) = manifest.weapon_by_id(&wid) {
                if inv.pickup(spec).is_some() {
                    commands.entity(ent).despawn();
                    audio.play(&mut commands, "equip_bat", 0.55, settings.master_volume());
                    match_state.push_chat(format!("Picked up {}", name), [0.85, 0.92, 1.0]);
                }
            }
        }
    }
}

/// Handle Left-Click punch/shove, melee weapon swings, and ranged pistol shots against bots!
#[allow(clippy::too_many_arguments)]
pub fn tick_player_combat(
    mouse: Res<ButtonInput<MouseButton>>,
    cursor_q: Query<&CursorOptions>,
    mut commands: Commands,
    manifest: Res<GameplayManifest>,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut vitals: ResMut<PlayerVitals>,
    mut inv: ResMut<InventoryState>,
    mut vfx: MessageWriter<SpawnVfx>,
    cam_q: Query<&GlobalTransform, With<FpsCamera>>,
    mut player_ctrl_q: Query<&mut FpsController>,
    mut bots_q: Query<(&Transform, &mut BotContestant)>,
) {
    if !matches!(match_state.phase, MatchPhase::Playing { .. }) || !vitals.alive {
        return;
    }
    if cursor_q
        .single()
        .map(|c| c.grab_mode != CursorGrabMode::Locked)
        .unwrap_or(true)
    {
        return;
    }
    if !mouse.just_pressed(MouseButton::Left) || inv.attack_cooldown > 0.0 || inv.reload_timer > 0.0
    {
        return;
    }

    let Ok(cam_gtf) = cam_q.single() else {
        return;
    };
    let origin = cam_gtf.translation();
    let forward = cam_gtf.forward().as_vec3();
    let vol = settings.master_volume();

    let equipped_spec: Option<WeaponSpec> = inv
        .active_slot()
        .and_then(|s| manifest.weapon_by_id(&s.weapon_id))
        .cloned();

    // Check ranged ammo before firing
    if let Some(spec) = &equipped_spec {
        if spec.kind == "ranged" {
            let Some(slot) = inv.active_slot_mut() else {
                return;
            };
            if slot.ammo == 0 {
                inv.start_reload(spec);
                return;
            }
            slot.ammo -= 1;
            inv.recoil_anim = 1.0;
            inv.attack_cooldown = spec.cooldown;
            audio.play(&mut commands, "pistol_shot", 0.65, vol);
            if let Ok(mut ctrl) = player_ctrl_q.single_mut() {
                gun_shake(&mut ctrl, 0.85);
            }
            vfx.write(SpawnVfx::at(
                "MuzzlePrefab",
                origin + forward * 0.75 + Vec3::NEG_Y * 0.14,
            ));

            // Ray-capsule intersection against living bots
            let mut hit_bot: Option<(f32, usize)> = None;
            let mut best_dist = spec.range;
            for (idx, (btf, bot)) in bots_q.iter().enumerate() {
                if !bot.alive {
                    continue;
                }
                let center = btf.translation + Vec3::Y * 1.15;
                let to_c = center - origin;
                let proj = to_c.dot(forward);
                if proj > 0.2 && proj < best_dist {
                    let perp = (to_c - forward * proj).length();
                    if perp < 0.85 {
                        best_dist = proj;
                        hit_bot = Some((proj, idx));
                    }
                }
            }
            let end_pt = origin + forward * best_dist.min(120.0);
            spawn_sniper_tracer(
                &mut commands,
                origin + forward * 0.65 + Vec3::NEG_Y * 0.12,
                end_pt,
            );
            if let Some((_, target_idx)) = hit_bot {
                if let Some((btf, mut bot)) = bots_q.iter_mut().nth(target_idx) {
                    let pos = btf.translation;
                    let killed = damage_bot(
                        &mut bot,
                        spec.damage,
                        forward * spec.knockback + Vec3::Y * 3.0,
                        &format!("You ({})", spec.name),
                        &mut match_state,
                        pos,
                        &mut vfx,
                    );
                    if killed {
                        vitals.kills += 1;
                    }
                    vitals.hitmarker_flash = 1.0;
                    audio.play(&mut commands, "hitmarker", 0.65, vol);
                    audio.play(&mut commands, "bullet_hit", 0.55, vol);
                }
            }
            return;
        }
    }

    // Empty-hand Punch/Shove OR Melee Weapon Swing
    let (damage, knockback, cooldown, reach, swing_sfx, hit_sfx, label) = match &equipped_spec {
        Some(spec) => (
            spec.damage,
            spec.knockback,
            spec.cooldown,
            spec.range,
            "swing",
            "bat_hit",
            spec.name.as_str(),
        ),
        None => (
            PUNCH_DAMAGE,
            PUNCH_KNOCKBACK,
            PUNCH_COOLDOWN,
            PUNCH_RANGE,
            if fastrand::bool() { "punch1" } else { "punch2" },
            "hit1",
            "Punch",
        ),
    };

    inv.attack_cooldown = cooldown;
    inv.swing_anim = 1.0;
    audio.play(&mut commands, swing_sfx, 0.55, vol);

    // Cone reach check against living bots
    let mut best_target: Option<(f32, usize)> = None;
    for (idx, (btf, bot)) in bots_q.iter().enumerate() {
        if !bot.alive {
            continue;
        }
        let center = btf.translation + Vec3::Y * 1.1;
        let to = center - origin;
        let dist = to.length();
        if dist <= reach {
            let align = (to / dist.max(0.01)).dot(forward);
            if align > 0.55 && best_target.map(|b| dist < b.0).unwrap_or(true) {
                best_target = Some((dist, idx));
            }
        }
    }

    if let Some((_, target_idx)) = best_target {
        if let Some((btf, mut bot)) = bots_q.iter_mut().nth(target_idx) {
            let pos = btf.translation;
            let impulse = (forward * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero() * knockback
                + Vec3::Y * 4.8;
            let killed = damage_bot(
                &mut bot,
                damage,
                impulse,
                &format!("You ({})", label),
                &mut match_state,
                pos,
                &mut vfx,
            );
            if killed {
                vitals.kills += 1;
            }
            vitals.hitmarker_flash = 1.0;
            vfx.write(SpawnVfx::at("MeleeHitObject", pos + Vec3::Y * 1.1));
            audio.play(&mut commands, hit_sfx, 0.65, vol);
            audio.play(&mut commands, "hitmarker", 0.65, vol);
            if let Ok(mut ctrl) = player_ctrl_q.single_mut() {
                push_shake(&mut ctrl);
            }
        }
    }
}

/// Apply real `FpsController` fall damage (`Landed.damage`) & void out-of-bounds death.
pub fn tick_player_hazards(
    mut commands: Commands,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut vitals: ResMut<PlayerVitals>,
    mut spectator: ResMut<SpectatorState>,
    mut landed: MessageReader<Landed>,
    mut vfx: MessageWriter<SpawnVfx>,
    mut player_q: Query<(&Transform, &mut FpsController)>,
) {
    if !match_state.is_active() || !vitals.alive {
        landed.clear();
        return;
    }
    let Ok((ptf, mut ctrl)) = player_q.single_mut() else {
        landed.clear();
        return;
    };
    if ctrl.noclip {
        landed.clear();
        return;
    }

    let vol = settings.master_volume();
    for ev in landed.read() {
        if let Some(dmg) = ev.damage {
            if dmg > 0 {
                damage_shake(&mut ctrl, (dmg as f32 / 60.0).clamp(0.25, 1.0));
                audio.play(&mut commands, "hit1", 0.60, vol);
                if vitals.apply_damage(dmg as f32, "Fall damage") {
                    spectator.active = true;
                    vfx.write(SpawnVfx::at("ExplodedPlayer", ptf.translation));
                    match_state.push_alert(
                        "ELIMINATED!",
                        "Fell too hard - Spectating",
                        [1.0, 0.22, 0.22],
                        3.5,
                    );
                    match_state.push_chat("You died from fall damage!", [1.0, 0.35, 0.35]);
                }
            }
        }
    }

    if vitals.alive && ptf.translation.y < -45.0 {
        vitals.apply_damage(999.0, "Fell into the void");
        spectator.active = true;
        match_state.push_alert(
            "ELIMINATED!",
            "Fell out of bounds - Spectating",
            [1.0, 0.22, 0.22],
            3.5,
        );
        match_state.push_chat("You fell into the void!", [1.0, 0.35, 0.35]);
    }
}

/// Smooth third-person Spectator camera when the local player is eliminated (`LMB/RMB` cycles bots, `R` restarts).
pub fn tick_spectator_camera(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    match_state: Res<MatchState>,
    vitals: Res<PlayerVitals>,
    mut spectator: ResMut<SpectatorState>,
    mut start_req: MessageWriter<StartMatchRequest>,
    bots_q: Query<(&Transform, &BotContestant), Without<FpsCamera>>,
    mut cam_q: Query<&mut Transform, With<FpsCamera>>,
) {
    if !match_state.is_active() || vitals.alive || !spectator.active {
        return;
    }

    if keys.just_pressed(KeyCode::KeyR) {
        start_req.write(StartMatchRequest {
            immediate_play: false,
        });
        return;
    }

    let living: Vec<(Vec3, f32, &str)> = bots_q
        .iter()
        .filter(|(_, b)| b.alive)
        .map(|(t, b)| (t.translation, b.yaw, b.name.as_str()))
        .collect();
    if living.is_empty() {
        spectator.target_name = "Arena Overview".into();
        return;
    }

    if mouse.just_pressed(MouseButton::Left) || keys.just_pressed(KeyCode::Space) {
        spectator.target_index = (spectator.target_index + 1) % living.len();
    } else if mouse.just_pressed(MouseButton::Right) {
        spectator.target_index = (spectator.target_index + living.len() - 1) % living.len();
    }
    spectator.target_index %= living.len();
    let (target_pos, target_yaw, target_name) = living[spectator.target_index];
    spectator.target_name = target_name.to_string();
    spectator.orbit_yaw += time.delta_secs() * 0.18;

    if let Ok(mut cam_tf) = cam_q.single_mut() {
        let back = Vec3::new(-target_yaw.sin(), 0.0, -target_yaw.cos());
        let desired = target_pos + back * 5.8 + Vec3::Y * 3.1;
        cam_tf.translation = cam_tf
            .translation
            .lerp(desired, (time.delta_secs() * 6.5).min(1.0));
        cam_tf.look_at(target_pos + Vec3::Y * 1.4, Vec3::Y);
    }
}
