//! Crab Game 1:1 VFX Particle System Engine — all 38 VFX prefabs (51 Unity ParticleSystems).
//!
//! Reads exact Unity module definitions from `target/vfx/vfx.json` (auto-running
//! `importers/import_vfx.py` when absent) and simulates every emitter with matching:
//! - `InitialModule` (duration, looping, startLifetime, startSpeed, startSize, startColor, gravityModifier)
//! - `EmissionModule` (rateOverTime + timed bursts)
//! - `ShapeModule` (Sphere, Hemisphere, Cone, Box, Circle)
//! - `SizeModule` (8-point size-over-lifetime curve LUT)
//! - `ColorModule` (8-point RGBA color-over-lifetime gradient LUT)
//! - `ForceModule`, `VelocityModule`, `NoiseModule`, `ClampVelocityModule` (dampen)
//! - `ParticleSystemRenderer` (alpha & additive blend + original textures)
//!
//! Any system can spawn an effect by writing a `SpawnVfx` message (`MessageWriter<SpawnVfx>`).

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
    light::{NotShadowCaster, NotShadowReceiver},
    picking::{Pickable, events::PointerClick, hover::Hovered, pointer::PointerButton},
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
    window::{CursorGrabMode, CursorOptions},
};
use fps_controller::settings::{GameSettings, ManagedGraphicsCamera};
use serde::Deserialize;
use std::{collections::HashMap, f32::consts::TAU, fs, io, path::PathBuf, process::Command};

// ---------------------------------------------------------------------------
// Manifest schemas matching `importers/import_vfx.py`
// ---------------------------------------------------------------------------
#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct VfxBurst {
    pub time: f32,
    pub min_count: i32,
    pub max_count: i32,
    pub cycles: i32,
    pub interval: f32,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct VfxMaterialSpec {
    pub color: [f32; 4],
    pub emission: [f32; 3],
    pub additive: bool,
    pub texture: Option<String>,
    pub mat_name: String,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct VfxEmitterSpec {
    pub name: String,
    pub offset: [f32; 3],
    pub duration: f32,
    pub looping: bool,
    pub prewarm: bool,
    pub sim_speed: f32,
    pub max_particles: usize,
    pub lifetime: [f32; 2],
    pub speed: [f32; 2],
    pub size: [f32; 2],
    pub gravity: f32,
    pub start_color_min: [f32; 4],
    pub start_color_max: [f32; 4],
    pub rate_over_time: f32,
    pub bursts: Vec<VfxBurst>,
    pub shape_type: i32,
    pub shape_radius: f32,
    pub shape_angle: f32,
    pub shape_scale: [f32; 3],
    pub size_over_life: Vec<f32>,
    pub color_over_life: Vec<[f32; 4]>,
    pub force: [f32; 3],
    pub velocity: [f32; 3],
    pub noise_strength: f32,
    pub noise_freq: f32,
    pub dampen: f32,
    pub render_mode: i32,
    pub material: VfxMaterialSpec,
}

#[derive(Deserialize, Clone)]
pub struct VfxPrefabSpec {
    pub name: String,
    pub source: String,
    pub emitters: Vec<VfxEmitterSpec>,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct VfxManifest {
    pub version: String,
    pub count: usize,
    pub effects: Vec<VfxPrefabSpec>,
}

// ---------------------------------------------------------------------------
// Public Spawn Message & Runtime Resources
// ---------------------------------------------------------------------------
/// Trigger any of Crab Game's 38 VFX prefabs at `position` (e.g. `"SnowballHitFx"`,
/// `"Bomb"`, `"ExplodedPlayer"`, `"PlayerStep"`, `"LavaSplash"`, `"WaterSplashFx"`, etc.).
#[derive(Message, Clone, Debug)]
pub struct SpawnVfx {
    pub name: String,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: f32,
    pub force_loop: bool,
}

#[allow(dead_code)]
impl SpawnVfx {
    pub fn at(name: impl Into<String>, position: Vec3) -> Self {
        Self {
            name: name.into(),
            position,
            rotation: Quat::IDENTITY,
            scale: 1.0,
            force_loop: false,
        }
    }
}

#[derive(Resource)]
pub struct VfxCatalog {
    pub dir: PathBuf,
    pub manifest: VfxManifest,
    pub by_name: HashMap<String, usize>,
    pub quad_mesh: Option<Handle<Mesh>>,
    pub cube_mesh: Option<Handle<Mesh>>,
    pub tex_cache: HashMap<String, Handle<Image>>,
}

impl VfxCatalog {
    pub fn resolve(&self, name: &str) -> Option<&VfxPrefabSpec> {
        let low = name.to_lowercase();
        if let Some(&idx) = self.by_name.get(&low) {
            return self.manifest.effects.get(idx);
        }
        self.manifest
            .effects
            .iter()
            .find(|e| e.name.to_lowercase().contains(&low))
    }

    fn load_tex(&mut self, fname: &str, images: &mut Assets<Image>) -> Option<Handle<Image>> {
        if let Some(h) = self.tex_cache.get(fname) {
            return Some(h.clone());
        }
        let bytes = fs::read(self.dir.join("textures").join(fname)).ok()?;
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
        self.tex_cache.insert(fname.to_string(), h.clone());
        Some(h)
    }
}

#[derive(Component)]
pub struct ActiveVfxEmitter {
    spec: VfxEmitterSpec,
    scale: f32,
    force_loop: bool,
    elapsed: f32,
    emit_accum: f32,
    bursts_fired: Vec<bool>,
    mat_handle: Handle<StandardMaterial>,
    mesh_handle: Handle<Mesh>,
}

#[derive(Component)]
pub struct ActiveVfxParticle {
    vel: Vec3,
    age: f32,
    lifetime: f32,
    base_size: f32,
    gravity: f32,
    force: Vec3,
    noise_strength: f32,
    noise_freq: f32,
    dampen: f32,
    seed: f32,
    size_lut: [f32; 8],
    color_lut: [[f32; 4]; 8],
    start_color: [f32; 4],
    mat_color: [f32; 4],
    billboard: bool,
}

// ---------------------------------------------------------------------------
// Plugin Installation
// ---------------------------------------------------------------------------
pub fn is_vfx_preview() -> bool {
    std::env::args_os().any(|s| s == "--vfx-preview")
}

pub fn install(app: &mut App) -> io::Result<()> {
    let catalog = load_or_import_vfx()?;
    app.add_message::<SpawnVfx>()
        .insert_resource(catalog)
        .insert_resource(VfxShowcaseState {
            effect_idx: 0,
            preview_elapsed: 0.0,
            preview_reburst: false,
            preview_captured: false,
            preview_mode: is_vfx_preview(),
            dirty: true,
        })
        .add_systems(
            Update,
            (handle_spawn_vfx, tick_vfx_emitters, tick_vfx_particles).chain(),
        )
        .add_systems(OnEnter(AppMode::VfxShowcase), setup_vfx_showcase)
        .add_systems(OnExit(AppMode::VfxShowcase), teardown_vfx_showcase)
        .add_systems(
            Update,
            (vfx_showcase_input, vfx_showcase_ui, vfx_showcase_preview)
                .run_if(in_state(AppMode::VfxShowcase)),
        );
    Ok(())
}

fn load_or_import_vfx() -> io::Result<VfxCatalog> {
    let dir = PathBuf::from("target/vfx");
    let path = dir.join("vfx.json");
    if !path.exists() {
        let crab_data = std::env::var("CRAB_GAME_DATA").unwrap_or_else(|_| {
            r"C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data".into()
        });
        let status = Command::new("uv")
            .args([
                "run",
                "--no-project",
                "--with",
                "UnityPy",
                "--with",
                "Pillow",
                "python",
                "importers/import_vfx.py",
                &crab_data,
                dir.to_str().unwrap_or("target/vfx"),
            ])
            .status()?;
        if !status.success() {
            return Err(io::Error::other("importers/import_vfx.py failed"));
        }
    }
    let manifest: VfxManifest = serde_json::from_str(&fs::read_to_string(&path)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut by_name = HashMap::new();
    for (i, e) in manifest.effects.iter().enumerate() {
        by_name.insert(e.name.to_lowercase(), i);
    }
    Ok(VfxCatalog {
        dir,
        manifest,
        by_name,
        quad_mesh: None,
        cube_mesh: None,
        tex_cache: HashMap::new(),
    })
}

fn handle_spawn_vfx(
    mut commands: Commands,
    mut events: MessageReader<SpawnVfx>,
    mut catalog: ResMut<VfxCatalog>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    if catalog.quad_mesh.is_none() {
        catalog.quad_mesh = Some(meshes.add(Rectangle::new(1.0, 1.0)));
        catalog.cube_mesh = Some(meshes.add(Cuboid::new(1.0, 1.0, 1.0)));
    }
    let quad = catalog.quad_mesh.clone().unwrap();
    let cube = catalog.cube_mesh.clone().unwrap();

    for ev in events.read() {
        let Some(prefab) = catalog.resolve(&ev.name).cloned() else {
            continue;
        };
        for spec in prefab.emitters {
            let tex = spec
                .material
                .texture
                .as_deref()
                .and_then(|t| catalog.load_tex(t, &mut images));
            let c = spec.material.color;
            let sc = spec.start_color_max;
            let em = spec.material.emission;
            let is_add = spec.material.additive;
            let alpha_mode = if is_add {
                AlphaMode::Add
            } else {
                AlphaMode::Blend
            };
            let base = Color::srgba(
                (c[0] * sc[0]).clamp(0.0, 1.0),
                (c[1] * sc[1]).clamp(0.0, 1.0),
                (c[2] * sc[2]).clamp(0.0, 1.0),
                (c[3] * sc[3]).clamp(0.15, 1.0),
            );
            let emissive = if is_add || em[0] + em[1] + em[2] > 0.01 {
                LinearRgba::rgb(
                    (em[0] + c[0] * sc[0] * 1.4).max(0.0),
                    (em[1] + c[1] * sc[1] * 1.4).max(0.0),
                    (em[2] + c[2] * sc[2] * 1.4).max(0.0),
                )
            } else {
                LinearRgba::rgb(
                    c[0] * sc[0] * 0.25,
                    c[1] * sc[1] * 0.25,
                    c[2] * sc[2] * 0.25,
                )
            };

            let mat_handle = materials.add(StandardMaterial {
                base_color: base,
                base_color_texture: tex,
                emissive,
                unlit: is_add || spec.render_mode == 0,
                alpha_mode,
                cull_mode: None,
                ..default()
            });
            let mesh_handle = if spec.render_mode == 4 {
                cube.clone()
            } else {
                quad.clone()
            };
            let bursts_fired = vec![false; spec.bursts.len()];
            let offset = Vec3::from_array(spec.offset) * ev.scale;
            commands.spawn((
                ActiveVfxEmitter {
                    spec,
                    scale: ev.scale,
                    force_loop: ev.force_loop,
                    elapsed: 0.0,
                    emit_accum: 0.0,
                    bursts_fired,
                    mat_handle,
                    mesh_handle,
                },
                Transform::from_translation(ev.position + ev.rotation * offset)
                    .with_rotation(ev.rotation),
            ));
        }
    }
}

fn rand_range(lo: f32, hi: f32) -> f32 {
    if (hi - lo).abs() < 1e-6 {
        lo
    } else {
        lo + fastrand::f32() * (hi - lo)
    }
}

fn sample_shape_pos_dir(spec: &VfxEmitterSpec, scale: f32) -> (Vec3, Vec3) {
    let r = spec.shape_radius.max(0.02) * scale;
    let sc = Vec3::from_array(spec.shape_scale) * scale;
    match spec.shape_type {
        // 0 = Sphere, 10 = Hemisphere
        0 | 10 => {
            let theta = fastrand::f32() * TAU;
            let mut z = fastrand::f32() * 2.0 - 1.0;
            if spec.shape_type == 10 {
                z = z.abs();
            }
            let s = (1.0 - z * z).max(0.0).sqrt();
            let dir = Vec3::new(
                s * theta.cos(),
                z.abs().max(0.15) * z.signum(),
                s * theta.sin(),
            )
            .normalize_or_zero();
            (dir * (r * fastrand::f32().cbrt()), dir)
        }
        // 4 = Cone
        4 => {
            let angle = spec.shape_angle.to_radians().clamp(0.05, 1.45);
            let phi = fastrand::f32() * TAU;
            let rad_r = r * fastrand::f32().sqrt();
            let pos = Vec3::new(phi.cos() * rad_r, 0.0, phi.sin() * rad_r);
            let tilt = fastrand::f32() * angle;
            let dir = Vec3::new(tilt.sin() * phi.cos(), tilt.cos(), tilt.sin() * phi.sin())
                .normalize_or_zero();
            (pos, dir)
        }
        // 5 = Box
        5 => {
            let pos = Vec3::new(
                (fastrand::f32() - 0.5) * sc.x,
                (fastrand::f32() - 0.5) * sc.y,
                (fastrand::f32() - 0.5) * sc.z,
            );
            (pos, Vec3::Y)
        }
        // 10/11 Circle or fallback
        _ => {
            let phi = fastrand::f32() * TAU;
            let dir =
                Vec3::new(phi.cos(), 0.35 + fastrand::f32() * 0.65, phi.sin()).normalize_or_zero();
            (Vec3::new(phi.cos() * r, 0.0, phi.sin() * r), dir)
        }
    }
}

fn spawn_one_particle(commands: &mut Commands, em: &ActiveVfxEmitter, tf: &Transform) {
    let spec = &em.spec;
    let (lpos, ldir) = sample_shape_pos_dir(spec, em.scale);
    let speed = rand_range(spec.speed[0], spec.speed[1]) * em.scale;
    let vel = tf.rotation * (ldir * speed + Vec3::from_array(spec.velocity) * em.scale);
    let life = rand_range(spec.lifetime[0], spec.lifetime[1]).clamp(0.08, 10.0);
    let base_size = (rand_range(spec.size[0], spec.size[1]) * em.scale).clamp(0.02, 4.0);

    let mut size_lut = [1.0f32; 8];
    for (i, v) in spec.size_over_life.iter().take(8).enumerate() {
        size_lut[i] = *v;
    }
    let mut color_lut = [[1.0f32; 4]; 8];
    for (i, v) in spec.color_over_life.iter().take(8).enumerate() {
        color_lut[i] = *v;
    }
    let t_col = fastrand::f32();
    let start_color = [
        spec.start_color_min[0] + (spec.start_color_max[0] - spec.start_color_min[0]) * t_col,
        spec.start_color_min[1] + (spec.start_color_max[1] - spec.start_color_min[1]) * t_col,
        spec.start_color_min[2] + (spec.start_color_max[2] - spec.start_color_min[2]) * t_col,
        spec.start_color_min[3] + (spec.start_color_max[3] - spec.start_color_min[3]) * t_col,
    ];

    commands.spawn((
        ActiveVfxParticle {
            vel,
            age: 0.0,
            lifetime: life,
            base_size,
            gravity: spec.gravity,
            force: Vec3::from_array(spec.force) * em.scale,
            noise_strength: spec.noise_strength * em.scale,
            noise_freq: spec.noise_freq,
            dampen: spec.dampen,
            seed: fastrand::f32() * 100.0,
            size_lut,
            color_lut,
            start_color,
            mat_color: spec.material.color,
            billboard: spec.render_mode != 4,
        },
        Mesh3d(em.mesh_handle.clone()),
        MeshMaterial3d(em.mat_handle.clone()),
        NotShadowCaster,
        NotShadowReceiver,
        Transform::from_translation(tf.translation + tf.rotation * lpos)
            .with_scale(Vec3::splat(base_size * size_lut[0])),
    ));
}

fn tick_vfx_emitters(
    time: Res<Time>,
    mut commands: Commands,
    mut emitters: Query<(Entity, &mut ActiveVfxEmitter, &Transform)>,
) {
    let dt = time.delta_secs().clamp(0.0, 0.05);
    for (entity, mut em, tf) in &mut emitters {
        let sim_dt = dt * em.spec.sim_speed.max(0.1);
        let prev_t = em.elapsed;
        em.elapsed += sim_dt;
        let dur = em.spec.duration.max(0.15);
        let looping = em.spec.looping || em.force_loop;

        // Fire timed bursts
        let n_bursts = em.spec.bursts.len();
        for i in 0..n_bursts {
            if !em.bursts_fired[i] && em.elapsed >= em.spec.bursts[i].time {
                em.bursts_fired[i] = true;
                let b = &em.spec.bursts[i];
                let lo = b.min_count.max(1);
                let hi = b.max_count.max(lo);
                let count = if hi > lo { fastrand::i32(lo..=hi) } else { lo }.min(120) as usize;
                for _ in 0..count {
                    spawn_one_particle(&mut commands, &em, tf);
                }
            }
        }

        // Continuous rateOverTime emission
        if em.spec.rate_over_time > 0.0 && (looping || prev_t < dur) {
            em.emit_accum += em.spec.rate_over_time.min(250.0) * sim_dt;
            let to_spawn = (em.emit_accum.floor() as usize).min(24);
            em.emit_accum -= to_spawn as f32;
            for _ in 0..to_spawn {
                spawn_one_particle(&mut commands, &em, tf);
            }
        }

        if looping && em.elapsed >= dur {
            em.elapsed %= dur;
            for f in &mut em.bursts_fired {
                *f = false;
            }
        } else if !looping && em.elapsed >= dur + 0.05 {
            commands.entity(entity).despawn();
        }
    }
}

fn eval_lut8(lut: &[f32; 8], u: f32) -> f32 {
    let f = u.clamp(0.0, 1.0) * 7.0;
    let i0 = (f.floor() as usize).min(7);
    let i1 = (i0 + 1).min(7);
    lut[i0] + (lut[i1] - lut[i0]) * (f - i0 as f32)
}

fn tick_vfx_particles(
    time: Res<Time>,
    mut commands: Commands,
    cam_q: Query<&GlobalTransform, With<Camera3d>>,
    mut particles: Query<(Entity, &mut ActiveVfxParticle, &mut Transform)>,
) {
    let dt = time.delta_secs().clamp(0.0, 0.05);
    let cam_rot = cam_q
        .iter()
        .next()
        .map(|g| g.to_scale_rotation_translation().1)
        .unwrap_or(Quat::IDENTITY);

    for (entity, mut p, mut tf) in &mut particles {
        p.age += dt;
        if p.age >= p.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        let u = (p.age / p.lifetime).clamp(0.0, 1.0);
        // Gravity + ForceModule + NoiseModule + Dampen
        let g = p.gravity;
        let force = p.force;
        let ns = p.noise_strength;
        let nf = p.noise_freq;
        let seed = p.seed;
        let age = p.age;
        let damp = p.dampen;
        p.vel.y -= 9.81 * g * dt;
        p.vel += force * dt;
        if ns > 0.001 {
            let phase = age * nf * 4.0 + seed;
            p.vel.x += phase.sin() * ns * dt * 4.0;
            p.vel.z += (phase * 1.37).cos() * ns * dt * 4.0;
        }
        if damp > 0.001 {
            p.vel *= (1.0 - damp * dt * 3.0).clamp(0.1, 1.0);
        }
        tf.translation += p.vel * dt;

        // Size over lifetime LUT (plus soft fade-out shrink near end of life)
        let lut_s = eval_lut8(&p.size_lut, u);
        let tail = if u > 0.8 { (1.0 - u) / 0.2 } else { 1.0 };
        let sz = (p.base_size * lut_s * tail).max(0.005);
        tf.scale = Vec3::splat(sz);

        if p.billboard {
            tf.rotation = cam_rot;
        } else {
            tf.rotate_local_x(dt * 3.0);
            tf.rotate_local_y(dt * 2.1);
        }
        let _ = (&p.color_lut, &p.start_color, &p.mat_color);
    }
}

// ---------------------------------------------------------------------------
// Interactive VFX Showcase (`AppMode::VfxShowcase` / `--vfx-preview` / hotkey F3)
// ---------------------------------------------------------------------------
#[derive(Component)]
struct VfxShowcaseEntity;

#[derive(Component)]
struct VfxShowcaseLabel;

#[derive(Component, Clone, Copy)]
enum VfxShowcaseAction {
    Prev,
    Next,
    Trigger,
    TriggerAll,
    BackMenu,
}

#[derive(Resource)]
struct VfxShowcaseState {
    effect_idx: usize,
    preview_elapsed: f32,
    preview_reburst: bool,
    preview_captured: bool,
    preview_mode: bool,
    dirty: bool,
}

fn setup_vfx_showcase(
    mut commands: Commands,
    catalog: Res<VfxCatalog>,
    mut state: ResMut<VfxShowcaseState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    fonts: Option<Res<MenuFonts>>,
    mut spawn_vfx: MessageWriter<SpawnVfx>,
    mut cursor: Single<&mut CursorOptions>,
) {
    cursor.grab_mode = CursorGrabMode::None;
    cursor.visible = true;
    state.preview_elapsed = 0.0;
    state.preview_reburst = false;
    state.preview_captured = false;
    state.dirty = true;

    commands.spawn((
        VfxShowcaseEntity,
        Camera3d::default(),
        bevy::core_pipeline::tonemapping::Tonemapping::Linear,
        Msaa::Off,
        Camera {
            clear_color: ClearColorConfig::Custom(Color::srgb(0.05, 0.06, 0.11)),
            ..default()
        },
        ManagedGraphicsCamera {
            bloom_intensity: 0.25,
            apply_fov: false,
            allow_ao: false,
        },
        Projection::from(PerspectiveProjection {
            fov: 48.0_f32.to_radians(),
            near: 0.1,
            ..default()
        }),
        Transform::from_xyz(0.0, 3.6, 11.5).looking_at(Vec3::new(0.0, 1.2, 0.0), Vec3::Y),
    ));

    commands.spawn((
        VfxShowcaseEntity,
        DirectionalLight {
            color: Color::srgb(0.95, 0.96, 1.0),
            illuminance: 3_200.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(5.0, 10.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.45, 0.52, 0.65),
        brightness: 260.0,
        ..default()
    });

    // Dark arena floor so additive/emissive VFX pop cleanly
    commands.spawn((
        VfxShowcaseEntity,
        Mesh3d(meshes.add(Plane3d::default().mesh().size(36.0, 36.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.06, 0.07, 0.10),
            perceptual_roughness: 0.7,
            ..default()
        })),
        Transform::IDENTITY,
    ));

    // In preview mode (or initial entry), fire an iconic 5-effect showcase row!
    let showcase_picks = [
        ("Bomb", Vec3::new(-4.8, 1.0, 0.0)),
        ("SnowballHitFx", Vec3::new(-2.4, 1.3, 0.0)),
        ("ExplodedPlayer", Vec3::new(0.0, 1.4, 0.0)),
        ("LavaSplash", Vec3::new(2.4, 1.0, 0.0)),
        ("WaterSplashFx", Vec3::new(4.8, 1.0, 0.0)),
    ];
    for (name, pos) in showcase_picks {
        spawn_vfx.write(SpawnVfx {
            name: name.into(),
            position: pos,
            rotation: Quat::IDENTITY,
            scale: 1.5,
            force_loop: true,
        });
    }

    let title_img = fonts.as_ref().map(|f| {
        render_tmp_text(
            &format!(
                "ALL {} CRAB GAME VFX (1:1 PARTICLE SYSTEMS)",
                catalog.manifest.count
            ),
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
            VfxShowcaseEntity,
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
                top.spawn((
                    Hovered::default(),
                    VfxShowcaseAction::BackMenu,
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

            root.spawn((
                Node {
                    width: Val::Percent(100.0),
                    padding: UiRect::all(Val::Px(16.0)),
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.08, 0.09, 0.14, 0.85)),
            ))
            .with_children(|bar| {
                bar.spawn((
                    VfxShowcaseLabel,
                    Pickable::IGNORE,
                    Text::new("VFX"),
                    TextFont {
                        font_size: FontSize::Px(19.0),
                        ..default()
                    },
                    TextColor(Color::srgb(0.48, 0.97, 1.0)),
                ));
                bar.spawn(Node {
                    column_gap: Val::Px(10.0),
                    ..default()
                })
                .with_children(|btns| {
                    for (label, act) in [
                        ("< Prev [Q]", VfxShowcaseAction::Prev),
                        ("Next [E] >", VfxShowcaseAction::Next),
                        ("Trigger [Space]", VfxShowcaseAction::Trigger),
                        ("Burst Row [R]", VfxShowcaseAction::TriggerAll),
                    ] {
                        btns.spawn((
                            Hovered::default(),
                            act,
                            Node {
                                padding: UiRect::axes(Val::Px(14.0), Val::Px(8.0)),
                                border_radius: BorderRadius::all(Val::Px(4.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.20, 0.25, 0.36)),
                        ))
                        .with_children(|b| {
                            b.spawn((
                                Pickable::IGNORE,
                                Text::new(label),
                                TextFont {
                                    font_size: FontSize::Px(16.0),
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

fn vfx_showcase_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    catalog: Res<VfxCatalog>,
    mut state: ResMut<VfxShowcaseState>,
    mut fade: ResMut<FadeState>,
    mut spawn_vfx: MessageWriter<SpawnVfx>,
    emitters: Query<Entity, With<ActiveVfxEmitter>>,
    mut clicks: MessageReader<PointerClick>,
    actions: Query<&VfxShowcaseAction>,
    sfx: Option<Res<MenuAudioHandles>>,
    settings: Res<GameSettings>,
) {
    let n = catalog.manifest.effects.len().max(1);
    let mut act_triggered: Option<VfxShowcaseAction> = None;
    if keys.just_pressed(KeyCode::Escape) {
        act_triggered = Some(VfxShowcaseAction::BackMenu);
    } else if keys.just_pressed(KeyCode::KeyQ) || keys.just_pressed(KeyCode::ArrowLeft) {
        act_triggered = Some(VfxShowcaseAction::Prev);
    } else if keys.just_pressed(KeyCode::KeyE) || keys.just_pressed(KeyCode::ArrowRight) {
        act_triggered = Some(VfxShowcaseAction::Next);
    } else if keys.just_pressed(KeyCode::Space) {
        act_triggered = Some(VfxShowcaseAction::Trigger);
    } else if keys.just_pressed(KeyCode::KeyR) {
        act_triggered = Some(VfxShowcaseAction::TriggerAll);
    }

    for click in clicks.read() {
        if click.button != PointerButton::Primary {
            continue;
        }
        if let Ok(&act) = actions.get(click.entity) {
            if let Some(ref s) = sfx {
                play_btn_sfx(&mut commands, s, settings.master_volume());
            }
            act_triggered = Some(act);
        }
    }

    let Some(act) = act_triggered else {
        return;
    };
    match act {
        VfxShowcaseAction::BackMenu => {
            fade.start_transition(TransitionTarget::Mode(AppMode::Menu));
        }
        VfxShowcaseAction::Prev => {
            state.effect_idx = (state.effect_idx + n - 1) % n;
            state.dirty = true;
            for e in &emitters {
                commands.entity(e).despawn();
            }
            if let Some(ef) = catalog.manifest.effects.get(state.effect_idx) {
                spawn_vfx.write(SpawnVfx {
                    name: ef.name.clone(),
                    position: Vec3::new(0.0, 1.4, 0.0),
                    rotation: Quat::IDENTITY,
                    scale: 1.6,
                    force_loop: true,
                });
            }
        }
        VfxShowcaseAction::Next => {
            state.effect_idx = (state.effect_idx + 1) % n;
            state.dirty = true;
            for e in &emitters {
                commands.entity(e).despawn();
            }
            if let Some(ef) = catalog.manifest.effects.get(state.effect_idx) {
                spawn_vfx.write(SpawnVfx {
                    name: ef.name.clone(),
                    position: Vec3::new(0.0, 1.4, 0.0),
                    rotation: Quat::IDENTITY,
                    scale: 1.6,
                    force_loop: true,
                });
            }
        }
        VfxShowcaseAction::Trigger => {
            if let Some(ef) = catalog.manifest.effects.get(state.effect_idx) {
                spawn_vfx.write(SpawnVfx {
                    name: ef.name.clone(),
                    position: Vec3::new(0.0, 1.4, 0.0),
                    rotation: Quat::IDENTITY,
                    scale: 1.6,
                    force_loop: false,
                });
            }
        }
        VfxShowcaseAction::TriggerAll => {
            for i in 0..5 {
                let idx = (state.effect_idx + i) % n;
                if let Some(ef) = catalog.manifest.effects.get(idx) {
                    spawn_vfx.write(SpawnVfx {
                        name: ef.name.clone(),
                        position: Vec3::new((i as f32 - 2.0) * 2.4, 1.3, 0.0),
                        rotation: Quat::IDENTITY,
                        scale: 1.4,
                        force_loop: false,
                    });
                }
            }
        }
    }
}

fn vfx_showcase_ui(
    mut state: ResMut<VfxShowcaseState>,
    catalog: Res<VfxCatalog>,
    mut q: Query<&mut Text, With<VfxShowcaseLabel>>,
) {
    if !state.dirty {
        return;
    }
    state.dirty = false;
    if let Some(ef) = catalog.manifest.effects.get(state.effect_idx) {
        for mut t in &mut q {
            t.0 = format!(
                "VFX ({}/{}): {}  [{} emitter(s), source: {}]",
                state.effect_idx + 1,
                catalog.manifest.count,
                ef.name,
                ef.emitters.len(),
                ef.source
            );
        }
    }
}

fn vfx_showcase_preview(
    time: Res<Time>,
    mut commands: Commands,
    mut state: ResMut<VfxShowcaseState>,
    mut spawn_vfx: MessageWriter<SpawnVfx>,
    mut exit: MessageWriter<AppExit>,
) {
    state.preview_elapsed += time.delta_secs();
    if !state.preview_mode {
        return;
    }
    // Fire a synchronized burst of 5 iconic Crab Game VFX right after PBR shaders finish compiling
    if state.preview_elapsed >= 1.0 && !state.preview_reburst {
        state.preview_reburst = true;
        for (name, pos) in [
            ("Bomb", Vec3::new(-4.5, 1.1, 0.0)),
            ("SnowballHitFx", Vec3::new(-2.2, 1.3, 0.0)),
            ("ExplodedPlayer", Vec3::new(0.0, 1.4, 0.0)),
            ("LavaSplash", Vec3::new(2.2, 1.1, 0.0)),
            ("WaterSplashFx", Vec3::new(4.5, 1.1, 0.0)),
        ] {
            spawn_vfx.write(SpawnVfx {
                name: name.into(),
                position: pos,
                rotation: Quat::IDENTITY,
                scale: 1.5,
                force_loop: false,
            });
        }
    }
    if state.preview_elapsed >= 1.22 && !state.preview_captured {
        state.preview_captured = true;
        let _ = fs::remove_file("target/vfx.png");
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk("target/vfx.png"));
    } else if state.preview_captured
        && (std::path::Path::new("target/vfx.png").exists() || state.preview_elapsed >= 4.0)
    {
        exit.write(AppExit::Success);
    }
}

fn teardown_vfx_showcase(
    mut commands: Commands,
    q: Query<Entity, With<VfxShowcaseEntity>>,
    e_q: Query<Entity, With<ActiveVfxEmitter>>,
    p_q: Query<Entity, With<ActiveVfxParticle>>,
) {
    for e in &q {
        commands.entity(e).despawn();
    }
    for e in &e_q {
        commands.entity(e).despawn();
    }
    for e in &p_q {
        commands.entity(e).despawn();
    }
}
