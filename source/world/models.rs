//! Crab Game 3D Models, 26-Bone GPU-Skinned Character Rig, All 39 Decoded Animations,
//! 86 Cosmetics, 106 Weapons/Props, CrabBoss, and Interactive Model/Animation Showcase.
//!
//! Reads cached exports from `target/models/` (auto-generating them via `importers/import_models.py`
//! when missing). Uses Bevy's native `SkinnedMesh` GPU skinning so animated characters run at
//! 300+ FPS with zero per-frame CPU vertex buffer copies.

use crate::{
    AppMode,
    sound::{MenuAudioHandles, play_btn_sfx},
    ui::{
        fade::{FadeState, TransitionTarget},
        menu::{MenuFonts, render_sdf_text as render_tmp_text},
    },
};
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    mesh::{
        Indices, PrimitiveTopology, VertexAttributeValues,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    picking::{Pickable, events::PointerClick, hover::Hovered, pointer::PointerButton},
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
    window::{CursorGrabMode, CursorOptions},
};
use fps_controller::settings::{GameSettings, ManagedGraphicsCamera};
use serde::Deserialize;
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

// ---------------------------------------------------------------------------
// Manifest schemas matching `importers/import_models.py`
// ---------------------------------------------------------------------------
#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct BoneRest {
    pub name: String,
    pub parent: i32,
    pub pos: [f32; 3],
    pub rot: [f32; 4], // xyzw
    pub scl: [f32; 3],
}

#[derive(Deserialize, Clone)]
pub struct RigData {
    pub armature_pos: [f32; 3],
    pub armature_rot: [f32; 4],
    pub armature_scl: [f32; 3],
    pub player_model_scale: f32,
    pub bones: Vec<BoneRest>,
    pub inv_bind_poses: Vec<[f32; 16]>,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct ModelMaterial {
    pub name: String,
    pub color: [f32; 3],
    pub glow: [f32; 3],
    pub gloss: f32,
    pub metallic: f32,
    pub texture: Option<String>,
}

#[derive(Deserialize, Clone)]
pub struct SubmeshEntry {
    pub byte_offset: usize,
    pub vert_count: usize,
    pub material: ModelMaterial,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct SkinnedMeshEntry {
    pub name: String,
    pub is_skinned: bool,
    pub submeshes: Vec<SubmeshEntry>,
}

#[derive(Deserialize, Clone)]
pub struct StaticMeshEntry {
    pub name: String,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub submeshes: Vec<SubmeshEntry>,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct AnimClipMeta {
    pub name: String,
    pub kind: String, // "humanoid" | "crab_boss" | "crate"
    pub duration: f32,
    pub fps: f32,
    pub frame_count: usize,
    pub looping: bool,
    pub byte_offset: usize,
}

#[derive(Deserialize, Clone)]
#[serde(untagged)]
pub enum CosmeticMesh {
    Skinned(SkinnedMeshEntry),
    Static(StaticMeshEntry),
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct CosmeticEntry {
    pub id: i32,
    pub name: String,
    pub slot: String,
    pub is_skinned: bool,
    pub icon: Option<String>,
    pub mesh: Option<CosmeticMesh>,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct ModelsManifest {
    pub version: String,
    pub rig: RigData,
    pub player_meshes: HashMap<String, SkinnedMeshEntry>,
    pub animations: Vec<AnimClipMeta>,
    pub cosmetics: Vec<CosmeticEntry>,
    pub weapons: Vec<StaticMeshEntry>,
    pub boss_models: Vec<StaticMeshEntry>,
}

// ---------------------------------------------------------------------------
// Loaded Runtime Assets & Resources
// ---------------------------------------------------------------------------
#[derive(Resource)]
pub struct ModelsAssets {
    pub dir: PathBuf,
    pub manifest: ModelsManifest,
    pub skinned_bin: Vec<u8>,
    pub static_bin: Vec<u8>,
    pub anims_bin: Vec<u8>,
    pub inv_bind_handle: Option<Handle<SkinnedMeshInverseBindposes>>,
    pub tex_cache: HashMap<String, Handle<Image>>,
}

impl ModelsAssets {
    pub fn find_anim(&self, name: &str) -> Option<usize> {
        self.manifest
            .animations
            .iter()
            .position(|a| a.name.eq_ignore_ascii_case(name))
            .or_else(|| {
                self.manifest
                    .animations
                    .iter()
                    .position(|a| a.name.to_lowercase().contains(&name.to_lowercase()))
            })
    }

    pub fn load_texture(
        &mut self,
        file: &str,
        sub: &str,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let key = format!("{sub}/{file}");
        if let Some(h) = self.tex_cache.get(&key) {
            return Some(h.clone());
        }
        let path = self.dir.join(sub).join(file);
        let bytes = fs::read(&path).ok()?;
        let img = Image::from_buffer(
            &bytes,
            bevy::image::ImageType::Extension("png"),
            bevy::image::CompressedImageFormats::NONE,
            true,
            bevy::image::ImageSampler::Default,
            RenderAssetUsages::RENDER_WORLD,
        )
        .ok()?;
        let h = images.add(img);
        self.tex_cache.insert(key, h.clone());
        Some(h)
    }

    pub fn ensure_inv_bind(
        &mut self,
        inv_binds: &mut Assets<SkinnedMeshInverseBindposes>,
    ) -> Handle<SkinnedMeshInverseBindposes> {
        if let Some(h) = &self.inv_bind_handle {
            return h.clone();
        }
        let mats: Vec<Mat4> = self
            .manifest
            .rig
            .inv_bind_poses
            .iter()
            .map(|a| Mat4::from_cols_array(a))
            .collect();
        let h = inv_binds.add(SkinnedMeshInverseBindposes::from(mats));
        self.inv_bind_handle = Some(h.clone());
        h
    }
}

/// Active skeletal animation player attached to a spawned 26-bone humanoid character root.
#[derive(Component)]
pub struct HumanoidAnimPlayer {
    pub clip_index: usize,
    pub time: f32,
    pub speed: f32,
    pub looping: bool,
    pub joints: Vec<Entity>,
    pub head_joint: Entity,
}

/// Active generic transform animation player (CrabBoss / Crate).
#[derive(Component)]
pub struct GenericAnimPlayer {
    pub clip_index: usize,
    pub time: f32,
    pub speed: f32,
    pub base_pos: Vec3,
    pub base_rot: Quat,
    pub base_scale: Vec3,
}

/// Marker on equipped cosmetic attachment entities so they can be swapped cleanly.
#[derive(Component)]
pub struct EquippedCosmeticMesh;

// ---------------------------------------------------------------------------
// Public Spawning API (used by Main Menu, Victory Screen, and Model Showcase)
// ---------------------------------------------------------------------------

/// Build a Bevy `Mesh` from a packed 56-byte/vert skinned submesh in `skinned_meshes.bin`.
pub fn build_skinned_bevy_mesh(bin: &[u8], sub: &SubmeshEntry) -> Mesh {
    let stride = 56usize;
    let start = sub.byte_offset;
    let end = (start + sub.vert_count * stride).min(bin.len());
    let n = (end.saturating_sub(start)) / stride;
    let mut pos = Vec::with_capacity(n);
    let mut norm = Vec::with_capacity(n);
    let mut uv = Vec::with_capacity(n);
    let mut joints: Vec<[u16; 4]> = Vec::with_capacity(n);
    let mut weights: Vec<[f32; 4]> = Vec::with_capacity(n);

    for chunk in bin[start..start + n * stride].chunks_exact(stride) {
        let f = |i: usize| f32::from_le_bytes(chunk[i..i + 4].try_into().unwrap());
        let u = |i: usize| u16::from_le_bytes(chunk[i..i + 2].try_into().unwrap());
        pos.push([f(0), f(4), f(8)]);
        norm.push([f(12), f(16), f(20)]);
        uv.push([f(24), f(28)]);
        joints.push([u(32), u(34), u(36), u(38)]);
        weights.push([f(40), f(44), f(48), f(52)]);
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, norm);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_JOINT_INDEX,
        VertexAttributeValues::Uint16x4(joints),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
    mesh.insert_indices(Indices::U32((0..n as u32).collect()));
    mesh
}

/// Build a Bevy `Mesh` from a packed 32-byte/vert static submesh in `static_meshes.bin`.
pub fn build_static_bevy_mesh(bin: &[u8], sub: &SubmeshEntry) -> Mesh {
    let stride = 32usize;
    let start = sub.byte_offset;
    let end = (start + sub.vert_count * stride).min(bin.len());
    let n = (end.saturating_sub(start)) / stride;
    let mut pos = Vec::with_capacity(n);
    let mut norm = Vec::with_capacity(n);
    let mut uv = Vec::with_capacity(n);

    for chunk in bin[start..start + n * stride].chunks_exact(stride) {
        let f = |i: usize| f32::from_le_bytes(chunk[i..i + 4].try_into().unwrap());
        pos.push([f(0), f(4), f(8)]);
        norm.push([f(12), f(16), f(20)]);
        uv.push([f(24), f(28)]);
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, norm);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
    mesh.insert_indices(Indices::U32((0..n as u32).collect()));
    mesh
}

pub fn make_pbr_material(
    mat: &ModelMaterial,
    models: &mut ModelsAssets,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
) -> Handle<StandardMaterial> {
    let base_tex = mat
        .texture
        .as_deref()
        .and_then(|t| models.load_texture(t, "textures", images));
    materials.add(StandardMaterial {
        base_color: Color::srgb(mat.color[0], mat.color[1], mat.color[2]),
        base_color_texture: base_tex,
        emissive: LinearRgba::rgb(mat.glow[0], mat.glow[1], mat.glow[2]),
        perceptual_roughness: (1.0 - mat.gloss.clamp(0.0, 0.95)).clamp(0.08, 1.0),
        metallic: mat.metallic.clamp(0.0, 1.0),
        cull_mode: None,
        ..default()
    })
}

/// Spawn a live 26-bone GPU-skinned Crab Game player character playing `clip_name`
/// (e.g. `"Idle2"`, `"Shuffling"`, `"Running"`, `"Melee Attack"`).
/// Returns `(root_entity, joints, head_joint)`.
pub fn spawn_animated_player(
    commands: &mut Commands,
    models: &mut ModelsAssets,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    inv_binds: &mut Assets<SkinnedMeshInverseBindposes>,
    world_pos: Vec3,
    world_rot: Quat,
    clip_name: &str,
    hair_key: &str,
    outfit_color: Option<[f32; 3]>,
) -> Entity {
    let inv_bind_handle = models.ensure_inv_bind(inv_binds);
    let rig = models.manifest.rig.clone();
    let clip_idx = models.find_anim(clip_name).unwrap_or(0);

    // Spawn root at `world_pos` + `world_rot`
    let root = commands
        .spawn((
            Transform::from_translation(world_pos).with_rotation(world_rot),
            Visibility::default(),
        ))
        .id();

    // PlayerModel child scaled by Crab Game's exact `0.341` factor and raised slightly so feet sit on floor
    let model_root = commands
        .spawn((
            Transform::from_translation(Vec3::new(0.0, 0.39, 0.0))
                .with_scale(Vec3::splat(rig.player_model_scale)),
            Visibility::default(),
        ))
        .id();
    commands.entity(root).add_child(model_root);

    // Armature transform matching `level0` (`Armature`)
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

    // Spawn all 26 joint entities in hierarchy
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

    // Attach skinned character meshes (`_PlayerModel`, `Sweater`, `Pants`, optional `Hair*`)
    let parts = ["_PlayerModel", "Sweater", "Pants", hair_key];
    for part_name in parts {
        let Some(entry) = models.manifest.player_meshes.get(part_name).cloned() else {
            continue;
        };
        for sub in &entry.submeshes {
            let mut mdata = sub.material.clone();
            if part_name == "Sweater" {
                if let Some(c) = outfit_color {
                    mdata.color = c;
                } else if mdata.texture.is_some() {
                    // Keep exact SweaterTexturePSD (bright blue tracksuit with crisp white stripes!)
                    mdata.color = [1.0, 1.0, 1.0];
                } else {
                    mdata.color = [0.22, 0.55, 0.92];
                }
            } else if part_name == "Pants" {
                if mdata.texture.is_some() {
                    // Keep exact PantsTexture (matching bright blue with white leg stripes!)
                    mdata.color = [1.0, 1.0, 1.0];
                } else {
                    mdata.color = [0.20, 0.48, 0.85];
                }
            } else if part_name == "_PlayerModel" {
                // Keep exact Steam `FacePSD` (`sa0_facepsd_212.png`, tan skin) and white `Eye` sclera untinted;
                // only apply fallback skin tone when an untextured skin submesh has plain white color.
                if mdata.texture.is_none()
                    && !mdata.name.eq_ignore_ascii_case("Eye")
                    && mdata.color[0] > 0.78
                    && mdata.color[1] > 0.78
                    && mdata.color[2] > 0.78
                {
                    mdata.color = [0.77, 0.68, 0.49];
                }
            } else if part_name.starts_with("Hair") {
                // Clear Unity emissive placeholder tint while preserving exact exported Steam hair albedo
                mdata.glow = [0.0, 0.0, 0.0];
                if mdata.color[0] > 0.75 && mdata.color[1] > 0.75 && mdata.color[2] > 0.75 {
                    mdata.color = [0.153, 0.106, 0.086];
                }
            }
            let mesh_h = meshes.add(build_skinned_bevy_mesh(&models.skinned_bin, sub));
            let mat_h = make_pbr_material(&mdata, models, images, materials);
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
        speed: 1.0,
        looping: true,
        joints,
        head_joint,
    });
    root
}

/// Equip any of Crab Game's 86 `CosmeticEntry` 3D items onto a spawned `HumanoidAnimPlayer`!
pub fn attach_cosmetic_to_player(
    commands: &mut Commands,
    player_root: Entity,
    anim: &HumanoidAnimPlayer,
    cosmetic: &CosmeticEntry,
    models: &mut ModelsAssets,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    inv_binds: &mut Assets<SkinnedMeshInverseBindposes>,
) {
    let Some(cmesh) = &cosmetic.mesh else {
        return;
    };
    let inv_bind_handle = models.ensure_inv_bind(inv_binds);
    match cmesh {
        CosmeticMesh::Skinned(sk) => {
            // Skinned cosmetics (Backpacks, Shoes, Hair, Outfits) share the exact 26 bones!
            let rig_scale = models.manifest.rig.player_model_scale;
            for sub in &sk.submeshes {
                let mesh_h = meshes.add(build_skinned_bevy_mesh(&models.skinned_bin, sub));
                let mat_h = make_pbr_material(&sub.material, models, images, materials);
                let e = commands
                    .spawn((
                        EquippedCosmeticMesh,
                        Mesh3d(mesh_h),
                        MeshMaterial3d(mat_h),
                        SkinnedMesh {
                            inverse_bindposes: inv_bind_handle.clone(),
                            joints: anim.joints.clone(),
                        },
                        NoFrustumCulling,
                        Transform::from_translation(Vec3::new(0.0, 0.39, 0.0))
                            .with_scale(Vec3::splat(rig_scale)),
                    ))
                    .id();
                commands.entity(player_root).add_child(e);
            }
        }
        CosmeticMesh::Static(st) => {
            // Rigid cosmetics (Hats, Crowns, Masks, Glasses) mount onto the `Head` joint!
            let mount_offset = if cosmetic.slot == "Face" {
                Vec3::new(0.0, 0.78, -0.52)
            } else {
                Vec3::new(0.0, 1.32, 0.0)
            };
            for sub in &st.submeshes {
                let mesh_h = meshes.add(build_static_bevy_mesh(&models.static_bin, sub));
                let mat_h = make_pbr_material(&sub.material, models, images, materials);
                let e = commands
                    .spawn((
                        EquippedCosmeticMesh,
                        Mesh3d(mesh_h),
                        MeshMaterial3d(mat_h),
                        Transform::from_translation(mount_offset).with_scale(Vec3::splat(0.95)),
                    ))
                    .id();
                commands.entity(anim.head_joint).add_child(e);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Real-time Animation Playback Systems (runs globally across Menu, Win, Showcase)
// ---------------------------------------------------------------------------
pub fn tick_humanoid_animations(
    time: Res<Time>,
    models: Option<Res<ModelsAssets>>,
    mut players: Query<&mut HumanoidAnimPlayer>,
    mut transforms: Query<&mut Transform>,
) {
    let Some(models) = models else {
        return;
    };
    let dt = time.delta_secs().clamp(0.0, 0.05);
    for mut p in &mut players {
        let Some(clip) = models.manifest.animations.get(p.clip_index) else {
            continue;
        };
        if clip.kind != "humanoid" || clip.frame_count < 2 {
            continue;
        }
        p.time += dt * p.speed;
        let dur = clip.duration.max(0.05);
        if p.looping {
            p.time %= dur;
        } else {
            p.time = p.time.min(dur);
        }
        let fpos = (p.time / dur) * (clip.frame_count - 1) as f32;
        let f0 = (fpos.floor() as usize).min(clip.frame_count - 1);
        let f1 = (f0 + 1).min(clip.frame_count - 1);
        let alpha = (fpos - f0 as f32).clamp(0.0, 1.0);

        let frame_bytes = 26 * 7 * 4;
        let off0 = clip.byte_offset + f0 * frame_bytes;
        let off1 = clip.byte_offset + f1 * frame_bytes;
        if off1 + frame_bytes > models.anims_bin.len() {
            continue;
        }

        for (bi, &joint_entity) in p.joints.iter().enumerate().take(26) {
            let Ok(mut tf) = transforms.get_mut(joint_entity) else {
                continue;
            };
            let b0 = off0 + bi * 28;
            let b1 = off1 + bi * 28;
            let read7 = |off: usize| -> (Vec3, Quat) {
                let s = &models.anims_bin[off..off + 28];
                let f = |i: usize| f32::from_le_bytes(s[i..i + 4].try_into().unwrap());
                (
                    Vec3::new(f(0), f(4), f(8)),
                    Quat::from_xyzw(f(12), f(16), f(20), f(24)).normalize(),
                )
            };
            let (p0, q0) = read7(b0);
            let (p1, q1) = read7(b1);
            tf.translation = p0.lerp(p1, alpha);
            tf.rotation = q0.slerp(q1, alpha);
        }
    }
}

pub fn tick_generic_animations(
    time: Res<Time>,
    models: Option<Res<ModelsAssets>>,
    mut players: Query<(&mut GenericAnimPlayer, &mut Transform)>,
) {
    let Some(models) = models else {
        return;
    };
    let dt = time.delta_secs().clamp(0.0, 0.05);
    for (mut p, mut tf) in &mut players {
        let Some(clip) = models.manifest.animations.get(p.clip_index) else {
            continue;
        };
        if clip.kind == "humanoid" || clip.frame_count < 2 {
            continue;
        }
        p.time = (p.time + dt * p.speed) % clip.duration.max(0.05);
        let fpos = (p.time / clip.duration.max(0.05)) * (clip.frame_count - 1) as f32;
        let f0 = (fpos.floor() as usize).min(clip.frame_count - 1);
        let f1 = (f0 + 1).min(clip.frame_count - 1);
        let alpha = (fpos - f0 as f32).clamp(0.0, 1.0);
        let stride = 10 * 4;
        let off0 = clip.byte_offset + f0 * stride;
        let off1 = clip.byte_offset + f1 * stride;
        if off1 + stride > models.anims_bin.len() {
            continue;
        }
        let read10 = |off: usize| -> (Vec3, Quat, Vec3) {
            let s = &models.anims_bin[off..off + 40];
            let f = |i: usize| f32::from_le_bytes(s[i..i + 4].try_into().unwrap());
            (
                Vec3::new(f(0), f(4), f(8)),
                Quat::from_xyzw(f(12), f(16), f(20), f(24)).normalize(),
                Vec3::new(f(28), f(32), f(36)),
            )
        };
        let (p0, q0, s0) = read10(off0);
        let (p1, q1, s1) = read10(off1);
        tf.translation = p.base_pos + p0.lerp(p1, alpha) * 0.25;
        tf.rotation = p.base_rot * q0.slerp(q1, alpha);
        tf.scale = p.base_scale * s0.lerp(s1, alpha);
    }
}

// ---------------------------------------------------------------------------
// Interactive 3D Models & Animation Showcase (`AppMode::ModelShowcase` / `--models-preview`)
// ---------------------------------------------------------------------------
#[derive(Component)]
struct ShowcaseEntity;

#[derive(Component)]
struct ShowcasePlayerRoot;

#[derive(Component)]
struct ShowcaseWeaponRoot;

#[derive(Component)]
struct ShowcaseBossRoot;

#[derive(Component)]
struct ShowcaseLabelNode;

#[derive(Resource)]
struct ShowcaseState {
    anim_idx: usize,
    cosmetic_idx: usize,
    weapon_idx: usize,
    boss_anim_idx: usize,
    yaw: f32,
    preview_elapsed: f32,
    preview_captured: bool,
    preview_mode: bool,
    dirty_label: bool,
}

#[derive(Component, Clone, Copy)]
enum ShowcaseAction {
    PrevAnim,
    NextAnim,
    PrevCosmetic,
    NextCosmetic,
    PrevWeapon,
    NextWeapon,
    BackMenu,
}

pub fn is_models_preview() -> bool {
    std::env::args_os().any(|s| s == "--models-preview")
}

pub fn install(app: &mut App) -> io::Result<()> {
    let assets = load_or_import_models()?;
    let default_anim = assets.find_anim("Shuffling").unwrap_or(0);
    let default_boss_anim = assets.find_anim("CrabSpawn").unwrap_or(0);
    let default_cosmetic = assets
        .manifest
        .cosmetics
        .iter()
        .position(|c| c.name.to_lowercase().contains("crown"))
        .unwrap_or(0);
    let default_weapon = assets
        .manifest
        .weapons
        .iter()
        .position(|w| {
            w.name.to_lowercase().contains("katana") || w.name.to_lowercase().contains("bat")
        })
        .unwrap_or(0);

    app.insert_resource(assets)
        .insert_resource(ShowcaseState {
            anim_idx: default_anim,
            cosmetic_idx: default_cosmetic,
            weapon_idx: default_weapon,
            boss_anim_idx: default_boss_anim,
            yaw: std::f32::consts::PI - 0.28,
            preview_elapsed: 0.0,
            preview_captured: false,
            preview_mode: is_models_preview(),
            dirty_label: true,
        })
        .add_systems(Update, (tick_humanoid_animations, tick_generic_animations))
        .add_systems(OnEnter(AppMode::ModelShowcase), setup_showcase)
        .add_systems(OnExit(AppMode::ModelShowcase), teardown_showcase)
        .add_systems(
            Update,
            (showcase_input, showcase_ui_update, showcase_preview_capture)
                .run_if(in_state(AppMode::ModelShowcase)),
        );
    Ok(())
}

fn load_or_import_models() -> io::Result<ModelsAssets> {
    let dir = PathBuf::from("target/models");
    let manifest_path = dir.join("models.json");
    if !manifest_path.exists() {
        let crab_data = find_crab_data();
        let status = Command::new("uv")
            .args([
                "run",
                "--no-project",
                "--with",
                "UnityPy",
                "--with",
                "numpy",
                "--with",
                "Pillow",
                "python",
                "importers/import_models.py",
                crab_data.to_str().unwrap_or(""),
                dir.to_str().unwrap_or("target/models"),
            ])
            .status()?;
        if !status.success() {
            return Err(io::Error::other("importers/import_models.py failed"));
        }
    }
    let manifest: ModelsManifest = serde_json::from_str(&fs::read_to_string(&manifest_path)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(ModelsAssets {
        skinned_bin: fs::read(dir.join("skinned_meshes.bin"))?,
        static_bin: fs::read(dir.join("static_meshes.bin"))?,
        anims_bin: fs::read(dir.join("anims.bin"))?,
        dir,
        manifest,
        inv_bind_handle: None,
        tex_cache: HashMap::new(),
    })
}

fn find_crab_data() -> PathBuf {
    if let Ok(p) = std::env::var("CRAB_GAME_DATA") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return pb;
        }
    }
    Path::new(r"C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data")
        .to_path_buf()
}

fn setup_showcase(
    mut commands: Commands,
    mut models: ResMut<ModelsAssets>,
    mut state: ResMut<ShowcaseState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut inv_binds: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    fonts: Option<Res<MenuFonts>>,
    mut cursor: Single<&mut CursorOptions>,
) {
    cursor.grab_mode = CursorGrabMode::None;
    cursor.visible = true;
    state.preview_elapsed = 0.0;
    state.preview_captured = false;
    state.dirty_label = true;

    // Studio camera
    commands.spawn((
        ShowcaseEntity,
        Camera3d::default(),
        bevy::core_pipeline::tonemapping::Tonemapping::Linear,
        Msaa::Off,
        Camera {
            clear_color: ClearColorConfig::Custom(Color::srgb(0.11, 0.14, 0.21)),
            ..default()
        },
        ManagedGraphicsCamera {
            bloom_intensity: 0.10,
            apply_fov: false,
            allow_ao: false,
        },
        Projection::from(PerspectiveProjection {
            fov: 45.0_f32.to_radians(),
            near: 0.1,
            ..default()
        }),
        Transform::from_xyz(0.0, 2.6, 10.5).looking_at(Vec3::new(0.0, 1.9, 0.0), Vec3::Y),
    ));

    // Clean studio lighting + podium floor
    commands.spawn((
        ShowcaseEntity,
        DirectionalLight {
            color: Color::srgb(1.0, 0.97, 0.92),
            illuminance: 4_200.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(6.0, 10.0, 8.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        ShowcaseEntity,
        PointLight {
            color: Color::srgb(0.35, 0.78, 1.0),
            intensity: 18_000.0,
            range: 25.0,
            ..default()
        },
        Transform::from_xyz(-5.0, 3.5, 4.0),
    ));
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.65, 0.75, 0.9),
        brightness: 340.0,
        ..default()
    });

    // Dark reflective studio stage
    commands.spawn((
        ShowcaseEntity,
        Mesh3d(meshes.add(Cylinder::new(6.8, 0.2))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.14, 0.17, 0.24),
            perceptual_roughness: 0.45,
            metallic: 0.15,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.1, 0.0),
    ));

    // 1. Center: Live GPU-Skinned Animated Player (feet flush at y = 0.0!)
    let anim_name = models
        .manifest
        .animations
        .get(state.anim_idx)
        .map(|a| a.name.clone())
        .unwrap_or_else(|| "Shuffling".into());
    let player_root = spawn_animated_player(
        &mut commands,
        &mut models,
        &mut meshes,
        &mut materials,
        &mut images,
        &mut inv_binds,
        Vec3::new(0.0, 1.94, 0.0),
        Quat::from_rotation_y(state.yaw),
        &anim_name,
        "Hair1",
        None,
    );
    commands
        .entity(player_root)
        .insert((ShowcaseEntity, ShowcasePlayerRoot));

    // 2. Left pedestal: Rotating 3D Weapon / Item Showcase
    let weapon_root = commands
        .spawn((
            ShowcaseEntity,
            ShowcaseWeaponRoot,
            Transform::from_xyz(-3.2, 1.8, 0.5),
            Visibility::default(),
        ))
        .id();
    spawn_weapon_child(
        &mut commands,
        weapon_root,
        state.weapon_idx,
        &mut models,
        &mut meshes,
        &mut materials,
        &mut images,
    );

    // 3. Right pedestal: Animated CrabBoss!
    let boss_root = commands
        .spawn((
            ShowcaseEntity,
            ShowcaseBossRoot,
            GenericAnimPlayer {
                clip_index: state.boss_anim_idx,
                time: 0.0,
                speed: 1.0,
                base_pos: Vec3::new(3.3, 1.4, -0.2),
                base_rot: Quat::from_rotation_y(-0.4),
                base_scale: Vec3::splat(0.35),
            },
            Transform::from_xyz(3.3, 1.4, -0.2).with_scale(Vec3::splat(0.35)),
            Visibility::default(),
        ))
        .id();
    if let Some(boss) = models.manifest.boss_models.first().cloned() {
        for sub in &boss.submeshes {
            let mesh_h = meshes.add(build_static_bevy_mesh(&models.static_bin, sub));
            let mat_h = make_pbr_material(&sub.material, &mut models, &mut images, &mut materials);
            let c = commands
                .spawn((Mesh3d(mesh_h), MeshMaterial3d(mat_h), Transform::IDENTITY))
                .id();
            commands.entity(boss_root).add_child(c);
        }
    }

    // Minimal clean HUD overlay (top title + bottom controls bar)
    let title_img = fonts.as_ref().map(|f| {
        render_tmp_text(
            "3D MODELS, COSMETICS & ALL 39 ANIMATIONS",
            &f.bold,
            &f.bold_atlas,
            34.0,
            [255, 255, 255],
            true,
            &mut images,
        )
    });
    commands
        .spawn((
            ShowcaseEntity,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceBetween,
                padding: UiRect::all(Val::Px(24.0)),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|root| {
            // Top bar
            root.spawn((
                Node {
                    width: Val::Percent(100.0),
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|top| {
                if let Some((img, w, h)) = title_img {
                    top.spawn((
                        Node {
                            width: Val::Px(w),
                            height: Val::Px(h),
                            ..default()
                        },
                        ImageNode::new(img),
                        Pickable::IGNORE,
                    ));
                }
                // Back button
                top.spawn((
                    Hovered::default(),
                    ShowcaseAction::BackMenu,
                    Node {
                        padding: UiRect::axes(Val::Px(18.0), Val::Px(8.0)),
                        border_radius: BorderRadius::all(Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.81, 0.11, 0.0, 0.95)),
                ))
                .with_children(|b| {
                    b.spawn((
                        Pickable::IGNORE,
                        Text::new("Back [Esc]"),
                        TextFont {
                            font_size: FontSize::Px(20.0),
                            ..default()
                        },
                        TextColor(Color::WHITE),
                    ));
                });
            });

            // Bottom control bar
            root.spawn((
                Node {
                    width: Val::Percent(100.0),
                    padding: UiRect::all(Val::Px(16.0)),
                    column_gap: Val::Px(14.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.08, 0.09, 0.14, 0.85)),
            ))
            .with_children(|bar| {
                bar.spawn((
                    ShowcaseLabelNode,
                    Pickable::IGNORE,
                    Text::new("Loading model info..."),
                    TextFont {
                        font_size: FontSize::Px(18.0),
                        ..default()
                    },
                    TextColor(Color::srgb(0.86, 0.96, 1.0)),
                ));
                bar.spawn(Node {
                    column_gap: Val::Px(8.0),
                    ..default()
                })
                .with_children(|btns| {
                    for (label, act) in [
                        ("< Anim [Q]", ShowcaseAction::PrevAnim),
                        ("Anim [E] >", ShowcaseAction::NextAnim),
                        ("< Hat [Z]", ShowcaseAction::PrevCosmetic),
                        ("Hat [X] >", ShowcaseAction::NextCosmetic),
                        ("< Weapon [1]", ShowcaseAction::PrevWeapon),
                        ("Weapon [2] >", ShowcaseAction::NextWeapon),
                    ] {
                        btns.spawn((
                            Hovered::default(),
                            act,
                            Node {
                                padding: UiRect::axes(Val::Px(12.0), Val::Px(7.0)),
                                border_radius: BorderRadius::all(Val::Px(4.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.20, 0.24, 0.34)),
                        ))
                        .with_children(|b| {
                            b.spawn((
                                Pickable::IGNORE,
                                Text::new(label),
                                TextFont {
                                    font_size: FontSize::Px(15.0),
                                    ..default()
                                },
                                TextColor(Color::WHITE),
                            ));
                        });
                    }
                });
            });
        });
}

fn spawn_weapon_child(
    commands: &mut Commands,
    parent: Entity,
    weapon_idx: usize,
    models: &mut ModelsAssets,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) {
    let Some(w) = models.manifest.weapons.get(weapon_idx).cloned() else {
        return;
    };
    let size = Vec3::from_array(w.bounds_max) - Vec3::from_array(w.bounds_min);
    let max_dim = size.max_element().max(0.05);
    let scale = 1.4 / max_dim;
    let center = (Vec3::from_array(w.bounds_max) + Vec3::from_array(w.bounds_min)) * 0.5;
    for sub in &w.submeshes {
        let mesh_h = meshes.add(build_static_bevy_mesh(&models.static_bin, sub));
        let mat_h = make_pbr_material(&sub.material, models, images, materials);
        let c = commands
            .spawn((
                Mesh3d(mesh_h),
                MeshMaterial3d(mat_h),
                Transform::from_translation(-center * scale).with_scale(Vec3::splat(scale)),
            ))
            .id();
        commands.entity(parent).add_child(c);
    }
}

fn showcase_input(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    (mut state, mut models, mut fade): (
        ResMut<ShowcaseState>,
        ResMut<ModelsAssets>,
        ResMut<FadeState>,
    ),
    (mut meshes, mut materials, mut images, mut inv_binds): (
        ResMut<Assets<Mesh>>,
        ResMut<Assets<StandardMaterial>>,
        ResMut<Assets<Image>>,
        ResMut<Assets<SkinnedMeshInverseBindposes>>,
    ),
    mut player_q: Query<
        (Entity, &mut HumanoidAnimPlayer, &mut Transform),
        With<ShowcasePlayerRoot>,
    >,
    mut weapon_q: Query<
        (Entity, Option<&Children>, &mut Transform),
        (With<ShowcaseWeaponRoot>, Without<ShowcasePlayerRoot>),
    >,
    equipped_q: Query<Entity, With<EquippedCosmeticMesh>>,
    mut clicks: MessageReader<PointerClick>,
    actions: Query<&ShowcaseAction>,
    sfx: Option<Res<MenuAudioHandles>>,
    settings: Res<GameSettings>,
) {
    let dt = time.delta_secs();
    let humanoid_indices: Vec<usize> = models
        .manifest
        .animations
        .iter()
        .enumerate()
        .filter(|(_, a)| a.kind == "humanoid")
        .map(|(i, _)| i)
        .collect();
    if humanoid_indices.is_empty() {
        return;
    }

    let mut delta_anim: i32 = 0;
    let mut delta_cos: i32 = 0;
    let mut delta_wep: i32 = 0;
    let mut go_back = keys.just_pressed(KeyCode::Escape);

    if keys.just_pressed(KeyCode::KeyQ) {
        delta_anim = -1;
    }
    if keys.just_pressed(KeyCode::KeyE) {
        delta_anim = 1;
    }
    if keys.just_pressed(KeyCode::KeyZ) {
        delta_cos = -1;
    }
    if keys.just_pressed(KeyCode::KeyX) {
        delta_cos = 1;
    }
    if keys.just_pressed(KeyCode::Digit1) {
        delta_wep = -1;
    }
    if keys.just_pressed(KeyCode::Digit2) {
        delta_wep = 1;
    }

    for click in clicks.read() {
        if click.button != PointerButton::Primary {
            continue;
        }
        if let Ok(&act) = actions.get(click.entity) {
            if let Some(ref s) = sfx {
                play_btn_sfx(&mut commands, s, settings.master_volume());
            }
            match act {
                ShowcaseAction::PrevAnim => delta_anim = -1,
                ShowcaseAction::NextAnim => delta_anim = 1,
                ShowcaseAction::PrevCosmetic => delta_cos = -1,
                ShowcaseAction::NextCosmetic => delta_cos = 1,
                ShowcaseAction::PrevWeapon => delta_wep = -1,
                ShowcaseAction::NextWeapon => delta_wep = 1,
                ShowcaseAction::BackMenu => go_back = true,
            }
        }
    }

    if go_back {
        fade.start_transition(TransitionTarget::Mode(AppMode::Menu));
        return;
    }

    // Slow turntable rotation on weapon & player
    if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
        state.yaw -= dt * 1.8;
    }
    if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
        state.yaw += dt * 1.8;
    }

    if let Ok((proot, mut anim, mut ptf)) = player_q.single_mut() {
        ptf.rotation = Quat::from_rotation_y(state.yaw);
        if delta_anim != 0 {
            let cur_pos = humanoid_indices
                .iter()
                .position(|&i| i == state.anim_idx)
                .unwrap_or(0);
            let next_pos =
                (cur_pos as i32 + delta_anim).rem_euclid(humanoid_indices.len() as i32) as usize;
            state.anim_idx = humanoid_indices[next_pos];
            anim.clip_index = state.anim_idx;
            anim.time = 0.0;
            state.dirty_label = true;
        }
        if delta_cos != 0 || (state.preview_elapsed < 0.05 && equipped_q.is_empty()) {
            if delta_cos != 0 {
                let n = models.manifest.cosmetics.len().max(1);
                state.cosmetic_idx =
                    (state.cosmetic_idx as i32 + delta_cos).rem_euclid(n as i32) as usize;
                state.dirty_label = true;
            }
            for e in &equipped_q {
                commands.entity(e).despawn();
            }
            if let Some(cos) = models.manifest.cosmetics.get(state.cosmetic_idx).cloned() {
                attach_cosmetic_to_player(
                    &mut commands,
                    proot,
                    &anim,
                    &cos,
                    &mut models,
                    &mut meshes,
                    &mut materials,
                    &mut images,
                    &mut inv_binds,
                );
            }
        }
    }

    if let Ok((wroot, children, mut wtf)) = weapon_q.single_mut() {
        wtf.rotate_y(dt * 0.9);
        if delta_wep != 0 {
            let n = models.manifest.weapons.len().max(1);
            state.weapon_idx = (state.weapon_idx as i32 + delta_wep).rem_euclid(n as i32) as usize;
            if let Some(ch) = children {
                for c in ch.iter() {
                    commands.entity(c).despawn();
                }
            }
            spawn_weapon_child(
                &mut commands,
                wroot,
                state.weapon_idx,
                &mut models,
                &mut meshes,
                &mut materials,
                &mut images,
            );
            state.dirty_label = true;
        }
    }
}

fn showcase_ui_update(
    mut state: ResMut<ShowcaseState>,
    models: Res<ModelsAssets>,
    mut label_q: Query<&mut Text, With<ShowcaseLabelNode>>,
) {
    if !state.dirty_label {
        return;
    }
    state.dirty_label = false;
    let aname = models
        .manifest
        .animations
        .get(state.anim_idx)
        .map(|a| a.name.as_str())
        .unwrap_or("?");
    let cname = models
        .manifest
        .cosmetics
        .get(state.cosmetic_idx)
        .map(|c| format!("{} [{}]", c.name, c.slot))
        .unwrap_or_else(|| "None".into());
    let wname = models
        .manifest
        .weapons
        .get(state.weapon_idx)
        .map(|w| w.name.as_str())
        .unwrap_or("?");
    for mut t in &mut label_q {
        t.0 = format!(
            "Anim ({}/{}): {}   |   Cosmetic ({}/{}): {}   |   Weapon ({}/{}): {}",
            state.anim_idx + 1,
            models.manifest.animations.len(),
            aname,
            state.cosmetic_idx + 1,
            models.manifest.cosmetics.len(),
            cname,
            state.weapon_idx + 1,
            models.manifest.weapons.len(),
            wname
        );
    }
}

fn showcase_preview_capture(
    time: Res<Time>,
    mut commands: Commands,
    mut state: ResMut<ShowcaseState>,
    mut exit: MessageWriter<AppExit>,
) {
    state.preview_elapsed += time.delta_secs();
    if !state.preview_mode {
        return;
    }
    if state.preview_elapsed >= 1.3 && !state.preview_captured {
        state.preview_captured = true;
        let _ = fs::remove_file("target/models.png");
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk("target/models.png"));
    } else if state.preview_captured
        && (std::path::Path::new("target/models.png").exists() || state.preview_elapsed >= 4.0)
    {
        exit.write(AppExit::Success);
    }
}

fn teardown_showcase(mut commands: Commands, q: Query<Entity, With<ShowcaseEntity>>) {
    for e in &q {
        commands.entity(e).despawn();
    }
}
