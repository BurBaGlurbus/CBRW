//! Crab Game Main Menu (`level0`), ported from `GameAssembly.dll` + UnityPy measurements.
//!
//! See `NOTES.md` ("Main Menu reverse engineering") for every recovered RVA, constant,
//! asset path ID, and Unity-to-Bevy conversion rule.

use crate::{
    AppMode,
    lobby::{MenuStage, Panel, kit::NeedsPointer},
    map::MapPickerState,
    settings::ui::{SettingsTab, SettingsUiState, open_settings},
    sound::{
        MenuAudioHandles, PcmClip, UiSfxCooldown, decode_pcm_chunk, derive_hover_clip, play_btn_sfx,
    },
    ui::{
        fade::{FadeState, UiFadeIn},
        hover::{HoverBgTint, HoverChildImageTint, HoverScale, HoverSfx},
    },
};
use avian3d::prelude::{Physics, PhysicsTime};
use bevy::{
    asset::{RenderAssetUsages, embedded_asset},
    audio::Volume,
    camera::visibility::NoFrustumCulling,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::{Indices, PrimitiveTopology},
    picking::{Pickable, events::PointerClick, hover::Hovered, pointer::PointerButton},
    post_process::dof::{DepthOfField, DepthOfFieldMode},
    prelude::*,
    render::{
        render_resource::{AsBindGroup, Extent3d, TextureDimension, TextureFormat},
        view::screenshot::{Screenshot, save_to_disk},
    },
    shader::ShaderRef,
    window::{CursorGrabMode, CursorOptions},
};
use fps_controller::{
    settings::{GameSettings, ManagedGraphicsCamera},
    shake::{ShakePreset, Shaker},
};
use serde::Deserialize;
use std::{collections::HashMap, f32::consts::PI, fs, io, path::PathBuf, process::Command};

// Measured from level0 Camera (#226) and MenuCamera (#4739), Z-mirrored into Bevy.
const MENU_CAM_POS: Vec3 = Vec3::new(0.0, 1.38, 13.5);
const MENU_CAM_PITCH_DEG: f32 = -8.0; // Unity localRot.x = 0.069756 -> +8 deg down -> Bevy -8 deg X
const MENU_CAM_FOV_DEG: f32 = 60.0;
const COSMETICS_CAM_POS: Vec3 = Vec3::new(-0.02, -1.69, 13.62);
const COSMETICS_CAM_EULER_UNITY: Vec3 = Vec3::new(0.072, -11.803, -0.962);
const COSMETICS_CAM_FOV_DEG: f32 = 27.15;
const MENU_CAM_LERP_RATE: f32 = 3.0; // DAT_1818b2f2c in MenuCamera.Update (0x16F2820)
const MENU_SHAKE_STOP_FADE: f32 = 0.3; // DAT_1818c6e14 in CameraShakeWrap.StopShake (0xBCF9D0)

// CosmeticsPlayer (#1197) world position, Z-mirrored from (0, -2.057, -1.0).
const PLAYER_POS: Vec3 = Vec3::new(0.0, -2.057, 1.0);

// CosmeticsPlayer2.Update (0xD4F730) drag-rotation constants.
const DRAG_MAX_VEL: f32 = 300.0; // DAT_1818c6ca8 / DAT_181a346d0
const DRAG_SPEED_MULT: f32 = 4.0; // DAT_1818c0c10
const DRAG_MIN_SPEED: f32 = 40.0; // DAT_1818c0c90
const DRAG_MAX_SPEED: f32 = 1500.0; // DAT_181a337e4
const DRAG_STOP_EPS: f32 = 0.1; // DAT_1818b3030

// Snow ParticleSystem (#1684) measured constants (Z-mirrored origin).
const SNOW_ORIGIN: Vec3 = Vec3::new(8.718, 8.0, 5.5);
const SNOW_BOX: Vec3 = Vec3::new(75.0, 15.0, 100.0);
const SNOW_RATE: f32 = 75.0;
const SNOW_MAX: usize = 1000;
const SNOW_LIFETIME: f32 = 7.0;
const SNOW_SIZE_MIN: f32 = 0.15;
const SNOW_SIZE_MAX: f32 = 0.30;
const SNOW_FORCE_Y: f32 = -2.0;
const SNOW_NOISE_STRENGTH: f32 = 0.5;
const SNOW_NOISE_FREQ: f32 = 0.5;

// MusicController (0x13ADFB0 / 0x13A9DC0 / 0x13AABB0) & ===AMBIENCE=== (#1648) constants.
// MusicController.Start overwrites the 0.2 ctor default with CurrentSettings.music (0..1).
const MUSIC_VOL_SCALE: f32 = 0.75;
const MUSIC_START_VOL: f32 = 0.02;
const MUSIC_MENU_FADE_SECS: f32 = 1.0; // MenuUI.Start (0x12A47D0) -> PlaySong(2, 1.0)
const AMBIENCE_VOL: f32 = 0.22; // AudioSource #1648 balanced beneath MainTheme

#[derive(Deserialize)]
struct MenuBatch {
    name: String,
    color: [f32; 3],
    glow: [f32; 3],
    count: usize,
    texture: Option<[u32; 3]>,
    normal: Option<[u32; 3]>,
    occlusion: Option<[u32; 3]>,
    gloss: f32,
    metallic: f32,
    bump: f32,
    ao: f32,
    specular: f32,
}

#[derive(Deserialize, Clone)]
pub(super) struct GlyphInfo {
    pub(super) bx: f32,
    pub(super) by: f32,
    pub(super) adv: f32,
    pub(super) rx: i32,
    pub(super) ry: i32,
    pub(super) rw: i32,
    pub(super) rh: i32,
    pub(super) scale: f32,
    pub(super) cscale: f32,
}

#[derive(Deserialize, Clone)]
pub struct FontData {
    pub(super) point_size: i32,
    pub(super) line_height: f32,
    pub(super) ascent: f32,
    pub(super) descent: f32,
    pub(super) atlas_size: usize,
    pub(super) padding: i32,
    chars: HashMap<String, GlyphInfo>,
}

impl FontData {
    pub(super) fn glyph(&self, letter: char) -> Option<&GlyphInfo> {
        self.chars.get(&u32::from(letter).to_string())
    }
}

#[derive(Deserialize)]
struct MenuScene {
    version: String,
    env_batches: Vec<MenuBatch>,
    player_batches: Vec<MenuBatch>,
    ui_textures: HashMap<String, [u32; 2]>,
    fonts: HashMap<String, FontData>,
}

#[derive(Resource)]
struct MenuAssets {
    dir: PathBuf,
    scene: MenuScene,
    vertices: Vec<u8>,
    clips: [PcmClip; 3], // 0 = BtnPress, 1 = Lobby, 2 = MainTheme
}

#[derive(Resource)]
pub struct MenuFonts {
    pub bold: FontData,
    pub bold_atlas: Vec<u8>,
    pub italic: FontData,
    pub italic_atlas: Vec<u8>,
}

#[derive(Component)]
struct MenuEntity;

#[derive(Component)]
struct MenuCameraCtrl {
    menu_pos: Vec3,
    menu_rot: Quat,
    menu_fov: f32,
    current_pos: Vec3,
    current_rot: Quat,
    desired_pos: Vec3,
    desired_rot: Quat,
    desired_fov: f32,
    shaker: Shaker,
    cosmetics_mode: bool,
}

impl MenuCameraCtrl {
    fn new() -> Self {
        let menu_rot = Quat::from_rotation_x(MENU_CAM_PITCH_DEG.to_radians());
        let mut shaker = Shaker::default();
        shaker.shake(ShakePreset::MENU);
        Self {
            menu_pos: MENU_CAM_POS,
            menu_rot,
            menu_fov: MENU_CAM_FOV_DEG,
            current_pos: MENU_CAM_POS,
            current_rot: menu_rot,
            desired_pos: MENU_CAM_POS,
            desired_rot: menu_rot,
            desired_fov: MENU_CAM_FOV_DEG,
            shaker,
            cosmetics_mode: false,
        }
    }

    fn set_cosmetics(&mut self) {
        self.cosmetics_mode = true;
        self.desired_fov = COSMETICS_CAM_FOV_DEG;
        self.desired_pos = COSMETICS_CAM_POS;
        self.desired_rot = unity_euler_to_bevy_quat(COSMETICS_CAM_EULER_UNITY);
        for inst in &mut self.shaker.instances {
            inst.stop(MENU_SHAKE_STOP_FADE, true);
        }
    }

    fn set_menu(&mut self) {
        self.cosmetics_mode = false;
        self.desired_fov = self.menu_fov;
        self.desired_pos = self.menu_pos;
        self.desired_rot = self.menu_rot;
        if self.shaker.instances.is_empty() {
            self.shaker.shake(ShakePreset::MENU);
        }
    }

    fn step(&mut self, current_fov: &mut f32, tf: &mut Transform, dt: f32, shake_enabled: bool) {
        let t = (dt * MENU_CAM_LERP_RATE).clamp(0.0, 1.0);
        *current_fov = *current_fov + (self.desired_fov - *current_fov) * t;
        self.current_rot = self.current_rot.slerp(self.desired_rot, t);
        self.current_pos = self.current_pos.lerp(self.desired_pos, t);
        let (shake_pos, shake_rot) = if shake_enabled {
            self.shaker.update_bevy(dt)
        } else {
            self.shaker.update_bevy(dt);
            (Vec3::ZERO, Quat::IDENTITY)
        };
        tf.rotation = self.current_rot * shake_rot;
        tf.translation = self.current_pos + tf.rotation * shake_pos;
    }
}

#[derive(Component, Default)]
struct DragRotate {
    rot_vel: f32,
    prev_mouse: Vec2,
    dragging: bool,
}

impl DragRotate {
    fn step_vel(&mut self, dt: f32) -> f32 {
        if self.rot_vel.abs() <= 0.0 {
            return 0.0;
        }
        let scaled = self.rot_vel * DRAG_SPEED_MULT;
        let speed = scaled.abs().clamp(DRAG_MIN_SPEED, DRAG_MAX_SPEED);
        let raw_step = dt * speed * scaled.signum();
        let step = if raw_step.abs() >= self.rot_vel.abs() {
            let rem = self.rot_vel;
            self.rot_vel = 0.0;
            rem
        } else {
            self.rot_vel -= raw_step;
            if self.rot_vel.abs() <= DRAG_STOP_EPS {
                self.rot_vel = 0.0;
            }
            raw_step
        };
        step
    }

    fn add_drag(&mut self, dx: f32) {
        self.rot_vel = (self.rot_vel - dx).clamp(-DRAG_MAX_VEL, DRAG_MAX_VEL);
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum MenuAction {
    StartGame,
    FindGame,
    Inventory,
    Crafting,
    Settings,
    About,
    Exit,
    CloseOverlay,
}

#[derive(Resource, Default, PartialEq, Eq, Clone, Copy)]
enum ActiveOverlay {
    #[default]
    None,
    Inventory,
    Crafting,
    About,
}

#[derive(Component)]
struct MainMenuRoot;

#[derive(Component)]
struct OverlayRoot;

/// GPU-animated snow billboard material (static vertex buffer, zero per-frame CPU uploads).
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
struct SnowMaterial {
    #[texture(0)]
    #[sampler(1)]
    texture: Handle<Image>,
    /// `(lifetime, force_y, noise_strength, noise_freq)`
    #[uniform(2)]
    params: Vec4,
}

impl Material for SnowMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://CBRW/ui/snow.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/ui/snow.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
}

#[derive(Component)]
struct MenuMusic {
    timer: f32,
    fade_secs: f32,
    start_vol: f32,
}

#[derive(Component)]
struct MenuAmbience;

fn unity_euler_to_bevy_quat(euler_deg: Vec3) -> Quat {
    // Unity Quaternion.Euler(x, y, z) is intrinsic YXZ; mirroring Z flips X and Y rotations.
    Quat::from_euler(
        EulerRot::YXZ,
        -euler_deg.y.to_radians(),
        -euler_deg.x.to_radians(),
        euler_deg.z.to_radians(),
    )
}

/// Measured Snow ParticleSystem (#1684) SizeOverLifetime Hermite curve:
/// (0, 0) -> (0.089725, 1) -> (1, 0, inSlope = -0.333655).
#[cfg(test)]
fn snow_size_curve(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let keys = [
        (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32),
        (0.08972502, 1.0, 0.0, 0.0),
        (1.0, 0.0, -0.33365482, -0.33365482),
    ];
    for pair in keys.windows(2) {
        let (a, v, _, out_m) = pair[0];
        let (b, w, in_n, _) = pair[1];
        if t <= b {
            let x = (t - a) / (b - a);
            let h00 = 1.0 - x * x * (3.0 - 2.0 * x);
            let h10 = x * (1.0 - x) * (1.0 - x);
            let h01 = x * x * (3.0 - 2.0 * x);
            let h11 = x * x * (x - 1.0);
            return (h00 * v + h10 * (b - a) * out_m + h01 * w + h11 * (b - a) * in_n).max(0.0);
        }
    }
    0.0
}

fn decode_audio(mut bytes: &[u8]) -> io::Result<[PcmClip; 3]> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid menu audio cache");
    bytes = bytes.strip_prefix(b"MA01").ok_or_else(invalid)?;
    let mut clips = Vec::with_capacity(3);
    for _ in 0..3 {
        clips.push(decode_pcm_chunk(&mut bytes, "Invalid menu audio cache")?);
    }
    clips.try_into().map_err(|_| invalid())
}

pub fn install(app: &mut App) -> io::Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dest = root.join("target/menu");
    let data = crate::effect::game_data();
    let script = root.join("importers/import_menu.py");
    let mut changed = script.metadata()?.modified()?;
    for file in [
        "level0",
        "level0.resS",
        "sharedassets0.assets",
        "sharedassets0.assets.resS",
        "sharedassets0.resource",
        "globalgamemanagers",
    ] {
        let path = data.join(file);
        if path.exists() {
            changed = changed.max(path.metadata()?.modified()?);
        }
    }
    let manifest = dest.join("scene.json");
    let required = [
        "vertices.bin",
        "audio.bin",
        "logo.rgba",
        "gradient_left.rgba",
        "vignette.rgba",
        "square_shadow.rgba",
        "snow_circle.rgba",
        "roboto_bold.rgba",
        "roboto_italic.rgba",
    ];
    if !manifest
        .metadata()
        .and_then(|m| m.modified())
        .is_ok_and(|t| t >= changed)
        || required.iter().any(|name| !dest.join(name).exists())
    {
        let status = Command::new("uv")
            .args([
                "run",
                "--no-project",
                "--with",
                "UnityPy==1.25.4",
                "--with",
                "numpy",
                "python",
            ])
            .arg(&script)
            .arg(&data)
            .arg(&dest)
            .status()?;
        if !status.success() {
            return Err(io::Error::other("Menu import failed"));
        }
    }
    let scene: MenuScene = serde_json::from_slice(&fs::read(&manifest)?)?;
    let vertices = fs::read(dest.join("vertices.bin"))?;
    let expected_verts: usize = scene
        .env_batches
        .iter()
        .chain(scene.player_batches.iter())
        .map(|b| b.count * 32)
        .sum();
    if vertices.len() != expected_verts {
        return Err(io::Error::other("Incomplete menu cache"));
    }
    let clips = decode_audio(&fs::read(dest.join("audio.bin"))?)?;
    let bold_atlas = fs::read(dest.join("roboto_bold.rgba"))?;
    let italic_atlas = fs::read(dest.join("roboto_italic.rgba"))?;
    let fonts = MenuFonts {
        bold: scene.fonts["roboto_bold"].clone(),
        bold_atlas,
        italic: scene.fonts["roboto_italic"].clone(),
        italic_atlas,
    };

    embedded_asset!(app, "source", "snow.wesl");
    app.add_plugins(MaterialPlugin::<SnowMaterial>::default())
        .init_resource::<ActiveOverlay>()
        .insert_resource(fonts)
        .insert_resource(MenuAssets {
            dir: dest,
            scene,
            vertices,
            clips,
        })
        .add_systems(Startup, init_menu_audio)
        .add_systems(OnEnter(AppMode::Menu), spawn_menu)
        .add_systems(OnExit(AppMode::Menu), despawn_menu)
        .add_systems(
            Update,
            (
                update_menu_camera,
                update_drag_rotate,
                update_music,
                sync_main_menu_visibility,
                handle_button_clicks,
                handle_escape_close,
            )
                .run_if(in_state(AppMode::Menu)),
        );
    if std::env::args_os().any(|s| s == "--menu-preview") {
        app.add_systems(Update, menu_preview.run_if(in_state(AppMode::Menu)));
    }
    if std::env::args_os().any(|s| s == "--settings-preview") {
        app.add_systems(Update, settings_preview.run_if(in_state(AppMode::Menu)));
    }
    Ok(())
}

/// Register the three decoded menu audio clips once at startup so `BtnPress` is
/// available in every mode (Main Menu, Dorm, Map pause/settings/picker) and
/// re-entering the Main Menu never duplicates clip allocations.
fn init_menu_audio(
    mut commands: Commands,
    assets: Res<MenuAssets>,
    existing: Option<Res<MenuAudioHandles>>,
    mut audio: ResMut<Assets<PcmClip>>,
) {
    if existing.is_some() {
        return;
    }
    let hover_clip = derive_hover_clip(&assets.clips[0]);
    let handles = MenuAudioHandles {
        btn_press: audio.add(assets.clips[0].clone()),
        btn_hover: audio.add(hover_clip),
        lobby: audio.add(assets.clips[1].clone()),
        main_theme: audio.add(assets.clips[2].clone()),
    };
    commands.insert_resource(handles);
}

// 1920x1080 height-matched UI scaling (CanvasScaler matchWidthOrHeight = 1.0).
pub fn unit(px: f32) -> Val {
    vh(px / 10.8)
}

fn load_ui_image(
    dir: &PathBuf,
    name: &str,
    size: [u32; 2],
    images: &mut Assets<Image>,
) -> Handle<Image> {
    let data = fs::read(dir.join(format!("{name}.rgba"))).expect("Missing menu UI texture");
    images.add(Image::new(
        Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ))
}

pub(super) fn sample_sdf(atlas: &[u8], atlas_size: usize, u: f32, v: f32) -> f32 {
    let x = u.clamp(0.0, (atlas_size - 1) as f32);
    let y = v.clamp(0.0, (atlas_size - 1) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(atlas_size - 1);
    let y1 = (y0 + 1).min(atlas_size - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let a = |px, py| atlas[(py * atlas_size + px) * 4 + 3] as f32 / 255.0;
    let top = a(x0, y0) * (1.0 - fx) + a(x1, y0) * fx;
    let bot = a(x0, y1) * (1.0 - fx) + a(x1, y1) * fx;
    top * (1.0 - fy) + bot * fy
}

/// Rasterize text using the exact imported TMP SDF font atlas and glyph metrics.
/// `underlay` applies `Roboto-Bold SDF_UNDERLAY` (`sa0#121`) black drop shadow at (+0.7, -0.7).
pub fn render_sdf_text(
    text: &str,
    font: &FontData,
    atlas: &[u8],
    font_px: f32,
    color: [u8; 3],
    underlay: bool,
    images: &mut Assets<Image>,
) -> (Handle<Image>, f32, f32) {
    let scale = font_px / font.point_size as f32;
    let pad = 6.0_f32;
    let mut pen_x = pad;
    let mut glyphs_draw = Vec::new();
    for ch in text.chars() {
        let code = ch as u32;
        if let Some(g) = font.chars.get(&code.to_string()) {
            let gs = scale * g.scale * g.cscale;
            glyphs_draw.push((pen_x, g, gs));
            pen_x += g.adv * gs;
        } else {
            pen_x += font_px * 0.35;
        }
    }
    let width = (pen_x + pad + 4.0).ceil().max(4.0) as usize;
    let ascent_px = font.ascent * scale;
    let descent_px = (-font.descent) * scale;
    let baseline_y = pad + ascent_px;
    let height = (baseline_y + descent_px + pad + 4.0).ceil().max(4.0) as usize;
    let mut out = vec![0u8; width * height * 4];

    // Underlay offset in atlas SDF units (sa0#121: _UnderlayOffsetX = 0.7, _UnderlayOffsetY = -0.7, padding = 5).
    let shadow_dx = 0.7 * font.padding as f32;
    let shadow_dy = -0.7 * font.padding as f32;
    let atlas_f = font.atlas_size as f32;

    for (gx_origin, g, gs) in glyphs_draw {
        if g.rw <= 0 || g.rh <= 0 {
            continue;
        }
        let p_pad = font.padding as f32;
        let x_start = gx_origin + (g.bx - p_pad) * gs;
        let y_start = baseline_y - (g.by + p_pad) * gs;
        let gw_px = (g.rw as f32 + 2.0 * p_pad) * gs;
        let gh_px = (g.rh as f32 + 2.0 * p_pad) * gs;

        let px0 = (x_start.floor() as isize - 3).max(0) as usize;
        let py0 = (y_start.floor() as isize - 3).max(0) as usize;
        let px1 = ((x_start + gw_px).ceil() as usize + 4).min(width);
        let py1 = ((y_start + gh_px).ceil() as usize + 4).min(height);

        // Unity Texture2D ry=0 is bottom; PIL image row=0 is top.
        let atlas_x0 = g.rx as f32 - p_pad;
        let atlas_y_top = atlas_f - (g.ry as f32 + g.rh as f32) - p_pad;
        let edge_w = (0.08 / gs.max(0.25)).clamp(0.03, 0.14);

        for py in py0..py1 {
            for px in px0..px1 {
                let lx = (px as f32 + 0.5 - x_start) / gs;
                let ly = (py as f32 + 0.5 - y_start) / gs;
                if lx < -2.0
                    || ly < -2.0
                    || lx > g.rw as f32 + 2.0 * p_pad + 2.0
                    || ly > g.rh as f32 + 2.0 * p_pad + 2.0
                {
                    continue;
                }
                let u = atlas_x0 + lx;
                let v = atlas_y_top + ly;
                let d = sample_sdf(atlas, font.atlas_size, u, v);
                let face_a = ((d - 0.5) / edge_w + 0.5).clamp(0.0, 1.0);

                let shadow_a = if underlay {
                    let ds = sample_sdf(atlas, font.atlas_size, u - shadow_dx, v + shadow_dy);
                    ((ds - 0.5) / (edge_w * 1.3) + 0.5).clamp(0.0, 1.0)
                } else {
                    0.0
                };

                let dst_i = (py * width + px) * 4;
                // Composite face over shadow over existing pixel (straight alpha).
                let out_a = face_a + shadow_a * (1.0 - face_a);
                if out_a > 0.001 {
                    let fg_r = (color[0] as f32 * face_a) / out_a;
                    let fg_g = (color[1] as f32 * face_a) / out_a;
                    let fg_b = (color[2] as f32 * face_a) / out_a;

                    let prev_a = out[dst_i + 3] as f32 / 255.0;
                    let comb_a = out_a + prev_a * (1.0 - out_a);
                    if comb_a > 0.001 {
                        out[dst_i] = ((fg_r * out_a + out[dst_i] as f32 * prev_a * (1.0 - out_a))
                            / comb_a)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        out[dst_i + 1] = ((fg_g * out_a
                            + out[dst_i + 1] as f32 * prev_a * (1.0 - out_a))
                            / comb_a)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        out[dst_i + 2] = ((fg_b * out_a
                            + out[dst_i + 2] as f32 * prev_a * (1.0 - out_a))
                            / comb_a)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        out[dst_i + 3] = (comb_a * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }

    let handle = images.add(Image::new(
        Extent3d {
            width: width as u32,
            height: height as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        out,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ));
    (handle, width as f32, height as f32)
}

fn load_batch_texture(
    dir: &PathBuf,
    [id, width, height]: [u32; 3],
    normal: bool,
    ao: bool,
    bump_scale: f32,
    ao_strength: f32,
    images: &mut Assets<Image>,
) -> Handle<Image> {
    let mut img = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        if normal || ao || id == 214 {
            TextureFormat::Rgba8Unorm
        } else {
            TextureFormat::Rgba8UnormSrgb
        },
        RenderAssetUsages::RENDER_WORLD,
    );
    let mut bytes = fs::read(dir.join(format!("{id}.rgba"))).expect("Missing menu 3D texture");
    if normal {
        for p in bytes.chunks_exact_mut(4) {
            let x = (p[3] as f32 / 127.5 - 1.0) * bump_scale;
            let y = (p[1] as f32 / 127.5 - 1.0) * bump_scale;
            let z = (1.0 - x * x - y * y).max(0.0).sqrt();
            p.copy_from_slice(&[
                (127.5 * (1.0 + x)) as u8,
                (127.5 * (1.0 + y)) as u8,
                (127.5 * (1.0 + z)) as u8,
                255,
            ]);
        }
    } else if ao {
        for p in bytes.chunks_exact_mut(4) {
            p[0] = (255.0 - ao_strength * (255.0 - p[1] as f32)).round() as u8;
        }
    }
    img.data = Some(bytes);
    img.texture_descriptor.mip_level_count = width.max(height).ilog2() + 1;
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        anisotropy_clamp: 8,
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    images.add(img)
}

fn build_batch_mesh_and_mat(
    b: &MenuBatch,
    floats: &mut impl Iterator<Item = f32>,
    dir: &PathBuf,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> (Handle<Mesh>, Handle<StandardMaterial>) {
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(b.count);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(b.count);
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(b.count);
    for _ in 0..b.count {
        positions.push(std::array::from_fn(|_| floats.next().unwrap()));
        normals.push(std::array::from_fn(|_| floats.next().unwrap()));
        uvs.push(std::array::from_fn(|_| floats.next().unwrap()));
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_indices(bevy::mesh::Indices::U32((0..b.count as u32).collect()));
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);

    let base_color_texture = b
        .texture
        .map(|tex| load_batch_texture(dir, tex, false, false, b.bump, b.ao, images));
    let normal_map_texture = b.normal.map(|tex| {
        let _ = mesh.generate_tangents();
        load_batch_texture(dir, tex, true, false, b.bump, b.ao, images)
    });
    let occlusion_texture = b
        .occlusion
        .map(|tex| load_batch_texture(dir, tex, false, true, b.bump, b.ao, images));

    let [r, g, blue] = b.color;
    let [er, eg, eb] = b.glow;
    let mat = StandardMaterial {
        base_color: Color::srgb(r, g, blue),
        base_color_texture,
        normal_map_texture,
        flip_normal_map_y: true,
        occlusion_texture,
        emissive: LinearRgba::rgb(er, eg, eb),
        perceptual_roughness: (1.0 - b.gloss).clamp(0.45, 1.0),
        reflectance: 0.25 * b.specular,
        metallic: b.metallic,
        ..default()
    };
    (meshes.add(mesh), mats.add(mat))
}

fn spawn_menu(
    mut commands: Commands,
    assets: Res<MenuAssets>,
    fonts: Res<MenuFonts>,
    settings: Res<GameSettings>,
    existing_audio: Option<Res<MenuAudioHandles>>,
    mut physics_time: ResMut<Time<Physics>>,
    mut cursor: Single<&mut CursorOptions>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut snow_mats: ResMut<Assets<SnowMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut audio: ResMut<Assets<PcmClip>>,
    mut overlay: ResMut<ActiveOverlay>,
) {
    // Pause Avian3D physics while on the static Main Menu scene.
    physics_time.pause();
    // MenuUI.Awake (0x12A4320): cursor visible and unlocked.
    cursor.visible = true;
    cursor.grab_mode = CursorGrabMode::None;
    *overlay = ActiveOverlay::None;

    let mut floats = assets
        .vertices
        .chunks_exact(4)
        .map(|x| f32::from_le_bytes(x.try_into().unwrap()));

    // 1. Static playground environment batches
    for b in &assets.scene.env_batches {
        let (mesh, mat) = build_batch_mesh_and_mat(
            b,
            &mut floats,
            &assets.dir,
            &mut meshes,
            &mut mats,
            &mut images,
        );
        commands.spawn((
            MenuEntity,
            Name::new(format!("MenuEnv:{}", b.name)),
            Mesh3d(mesh),
            MeshMaterial3d(mat),
        ));
    }

    // 2. CosmeticsPlayer default character with drag-rotation pivot (faces +Z toward camera).
    // The batches only stand in for the figure of `lobby::figures::menu`.
    let player_root = commands
        .spawn((
            MenuEntity,
            Name::new("CosmeticsPlayer"),
            MenuStage::default(),
            DragRotate::default(),
            Transform::from_translation(PLAYER_POS).with_rotation(Quat::from_rotation_y(PI)),
            Visibility::Visible,
        ))
        .id();
    for b in &assets.scene.player_batches {
        let (mesh, mat) = build_batch_mesh_and_mat(
            b,
            &mut floats,
            &assets.dir,
            &mut meshes,
            &mut mats,
            &mut images,
        );
        let child = commands
            .spawn((
                MenuEntity,
                Name::new(format!("MenuPlayer:{}", b.name)),
                Mesh3d(mesh),
                MeshMaterial3d(mat),
            ))
            .id();
        commands.entity(player_root).add_child(child);
    }

    // 3. Lighting from level0 RenderSettings & Directional Light (#1661).
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.594, 0.645, 0.745),
        brightness: 340.0,
        ..default()
    });
    // Unity forward (-0.3214, -0.766, 0.5567) mirrored on Z -> (-0.3214, -0.766, -0.5567)
    let sun_dir = Vec3::new(-0.3214, -0.766, -0.5567).normalize();
    commands.spawn((
        MenuEntity,
        DirectionalLight {
            color: Color::srgb(1.0, 0.957, 0.839),
            illuminance: 4200.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_translation(-sun_dir * 30.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    // 4. Main Camera (#1570) + MenuCamera (#4739) + MenuShake + LobbyPP DepthOfField (#1093).
    let cam_ctrl = MenuCameraCtrl::new();
    commands.spawn((
        MenuEntity,
        Camera3d::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(Color::srgb(0.184, 0.661, 1.0)),
            ..default()
        },
        Projection::from(PerspectiveProjection {
            fov: MENU_CAM_FOV_DEG.to_radians(),
            near: 0.3,
            far: 1000.0,
            ..default()
        }),
        Transform::from_translation(cam_ctrl.menu_pos).with_rotation(cam_ctrl.menu_rot),
        cam_ctrl,
        DepthOfField {
            mode: DepthOfFieldMode::Gaussian,
            focal_distance: 12.8, // LobbyPP sa0#1093 focusDistance = 12.8 m
            // Match Unity PostProcessing v2 CoC scale f^2/(H*N) = 0.046^2/(0.024*0.5) = 0.17633
            // at 60 deg FOV where Bevy derives f = sensor_height / (2 * tan(30 deg)).
            sensor_height: 0.0531,
            aperture_f_stops: 0.226,
            max_circle_of_confusion_diameter: 18.0,
            max_depth: 50.0,
        },
        ManagedGraphicsCamera {
            bloom_intensity: 0.15,
            apply_fov: false,
            allow_ao: false, // LobbyPP (sa0#902) does not run SSAO
        },
        bevy::core_pipeline::tonemapping::Tonemapping::Linear,
        Msaa::Off,
    ));

    // 5. Snow ParticleSystem (#1684): static GPU-animated billboard Mesh (1 draw call, zero CPU uploads).
    let snow_tex = load_ui_image(
        &assets.dir,
        "snow_circle",
        assets.scene.ui_textures["snow_circle"],
        &mut images,
    );
    let count = ((SNOW_RATE * SNOW_LIFETIME) as usize).min(SNOW_MAX);
    let mut positions = Vec::with_capacity(count * 4);
    let mut normals = Vec::with_capacity(count * 4);
    let mut uvs = Vec::with_capacity(count * 4);
    let mut colors = Vec::with_capacity(count * 4);
    let mut indices = Vec::with_capacity(count * 6);
    for i in 0..count {
        let rx = (fastrand::f32() - 0.5) * SNOW_BOX.x;
        let ry = (fastrand::f32() - 0.5) * SNOW_BOX.y;
        let rz = (fastrand::f32() - 0.5) * SNOW_BOX.z;
        let origin = (SNOW_ORIGIN + Vec3::new(rx, ry, rz)).to_array();
        let size = SNOW_SIZE_MIN + fastrand::f32() * (SNOW_SIZE_MAX - SNOW_SIZE_MIN);
        let phase = i as f32 / count as f32;
        let seed = fastrand::f32() * 256.0;
        let base = (i * 4) as u32;
        positions.extend([origin, origin, origin, origin]);
        normals.extend([
            [-0.5, -0.5, size],
            [0.5, -0.5, size],
            [0.5, 0.5, size],
            [-0.5, 0.5, size],
        ]);
        uvs.extend([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        let color = [phase, seed, 0.0, 1.0];
        colors.extend([color, color, color, color]);
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_indices(Indices::U32(indices));
    let snow_mesh = meshes.add(mesh);
    let snow_mat = snow_mats.add(SnowMaterial {
        texture: snow_tex,
        params: Vec4::new(
            SNOW_LIFETIME,
            SNOW_FORCE_Y,
            SNOW_NOISE_STRENGTH,
            SNOW_NOISE_FREQ,
        ),
    });
    commands.spawn((
        MenuEntity,
        Name::new("MenuSnowBatch"),
        Mesh3d(snow_mesh),
        MeshMaterial3d(snow_mat),
        Transform::IDENTITY,
        NotShadowCaster,
        NotShadowReceiver,
        NoFrustumCulling,
    ));

    // 6. Audio: ===AMBIENCE=== (Lobby) + MusicController (MainTheme fade-in 1.0 s -> CurrentSettings.music)
    let (lobby_handle, theme_handle) = if let Some(h) = existing_audio {
        (h.lobby.clone(), h.main_theme.clone())
    } else {
        let hover_clip = derive_hover_clip(&assets.clips[0]);
        let handles = MenuAudioHandles {
            btn_press: audio.add(assets.clips[0].clone()),
            btn_hover: audio.add(hover_clip),
            lobby: audio.add(assets.clips[1].clone()),
            main_theme: audio.add(assets.clips[2].clone()),
        };
        let pair = (handles.lobby.clone(), handles.main_theme.clone());
        commands.insert_resource(handles);
        pair
    };
    commands.spawn((
        MenuEntity,
        MenuAmbience,
        AudioPlayer(lobby_handle),
        PlaybackSettings::LOOP.with_volume(Volume::Linear(AMBIENCE_VOL)),
    ));
    let start_vol = if settings.music_volume() > 0.0 {
        MUSIC_START_VOL.min(settings.music_volume() * MUSIC_VOL_SCALE)
    } else {
        0.0
    };
    commands.spawn((
        MenuEntity,
        MenuMusic {
            timer: 0.0,
            fade_secs: MUSIC_MENU_FADE_SECS,
            start_vol,
        },
        AudioPlayer(theme_handle),
        PlaybackSettings::LOOP.with_volume(Volume::Linear(start_vol)),
    ));

    // 7. Main Menu UI (1920x1080 height-matched canvas)
    spawn_menu_ui(&mut commands, &assets, &fonts, &mut images);
}

fn spawn_menu_ui(
    commands: &mut Commands,
    assets: &MenuAssets,
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
) {
    let dir = &assets.dir;
    let tex_sizes = &assets.scene.ui_textures;
    let vignette = load_ui_image(dir, "vignette", tex_sizes["vignette"], images);
    let left_grad = load_ui_image(dir, "gradient_left", tex_sizes["gradient_left"], images);
    let logo = load_ui_image(dir, "logo", tex_sizes["logo"], images);
    let shadow = load_ui_image(dir, "square_shadow", tex_sizes["square_shadow"], images);

    let (ver_img, ver_w, ver_h) = render_sdf_text(
        &assets.scene.version,
        &fonts.italic,
        &fonts.italic_atlas,
        28.0,
        [255, 255, 255],
        false,
        images,
    );
    let (feat_img, feat_w, feat_h) = render_sdf_text(
        "Featured Items",
        &fonts.bold,
        &fonts.bold_atlas,
        28.0,
        [255, 255, 255],
        false,
        images,
    );
    let (quest_img, quest_w, quest_h) = render_sdf_text(
        "Daily Quest",
        &fonts.bold,
        &fonts.bold_atlas,
        28.0,
        [255, 255, 255],
        false,
        images,
    );
    let (buy_img, buy_w, buy_h) = render_sdf_text(
        "Buy Item",
        &fonts.bold,
        &fonts.bold_atlas,
        20.0,
        [255, 255, 255],
        false,
        images,
    );
    let (all_img, all_w, all_h) = render_sdf_text(
        "All Items",
        &fonts.bold,
        &fonts.bold_atlas,
        20.0,
        [255, 255, 255],
        false,
        images,
    );
    let (offline_store_img, os_w, os_h) = render_sdf_text(
        "Offline Sandbox",
        &fonts.bold,
        &fonts.bold_atlas,
        18.0,
        [200, 205, 220],
        false,
        images,
    );
    let (offline_quest_img, oq_w, oq_h) = render_sdf_text(
        "Steam quests unavailable offline",
        &fonts.bold,
        &fonts.bold_atlas,
        17.0,
        [210, 214, 225],
        false,
        images,
    );

    // Fullscreen Vignette (#4946, alpha 0.251) and LeftVignette (#4586, alpha 0.894)
    commands.spawn((
        MenuEntity,
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        ImageNode {
            color: Color::srgba(0.0, 0.0, 0.0, 0.251),
            image_mode: NodeImageMode::Stretch,
            ..ImageNode::new(vignette)
        },
    ));
    commands.spawn((
        MenuEntity,
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        ImageNode {
            color: Color::srgba(0.0, 0.0, 0.0, 0.894),
            image_mode: NodeImageMode::Stretch,
            ..ImageNode::new(left_grad)
        },
    ));

    // Top-left Version (#4145): pos (10, 10), Roboto-Italic 28px
    commands.spawn((
        MenuEntity,
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            left: unit(8.0),
            top: unit(6.0),
            width: unit(ver_w),
            height: unit(ver_h),
            ..default()
        },
        ImageNode::new(ver_img),
    ));

    // Main Menu root container (hidden while an overlay is open)
    commands
        .spawn((
            MenuEntity,
            MainMenuRoot,
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
        ))
        .with_children(|root| {
            // Logo (#4619): top-left (100, 60), 300x300
            root.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: unit(96.0),
                    top: unit(74.0),
                    width: unit(304.0),
                    height: unit(304.0),
                    ..default()
                },
                ImageNode::new(logo),
            ));

            // BtnsPanel (#4931): left-center, pos=(0, -50 -> +50px down in top-down), VLG padding=(100,30,30,30), spacing=10
            root.spawn(Node {
                position_type: PositionType::Absolute,
                left: unit(0.0),
                top: unit(394.0),
                width: unit(500.0),
                padding: UiRect {
                    left: unit(94.0),
                    right: unit(30.0),
                    top: unit(10.0),
                    bottom: unit(10.0),
                },
                flex_direction: FlexDirection::Column,
                row_gap: unit(8.0),
                align_items: AlignItems::FlexStart,
                ..default()
            })
            .with_children(|panel| {
                let items: [Option<(&str, MenuAction)>; 9] = [
                    Some(("Start Game", MenuAction::StartGame)),
                    Some(("Find Game", MenuAction::FindGame)),
                    None, // Space (16px)
                    Some(("Inventory", MenuAction::Inventory)),
                    Some(("Crafting", MenuAction::Crafting)),
                    None, // Space (1) (16px)
                    Some(("Settings", MenuAction::Settings)),
                    Some(("About", MenuAction::About)),
                    Some(("Exit", MenuAction::Exit)),
                ];
                for entry in items {
                    if let Some((label, action)) = entry {
                        let (img, w, h) = render_sdf_text(
                            label,
                            &fonts.bold,
                            &fonts.bold_atlas,
                            56.0,
                            [255, 255, 255],
                            true,
                            images,
                        );
                        panel
                            .spawn((
                                Hovered::default(),
                                action,
                                HoverScale::default(),
                                HoverChildImageTint::menu_text(),
                                HoverSfx::default(),
                                Node {
                                    height: unit(60.0),
                                    padding: UiRect::right(unit(18.0)),
                                    align_items: AlignItems::Center,
                                    justify_content: JustifyContent::FlexStart,
                                    ..default()
                                },
                                UiTransform::default(),
                            ))
                            .with_children(|btn| {
                                btn.spawn((
                                    Pickable::IGNORE,
                                    Node {
                                        width: unit(w),
                                        height: unit(h),
                                        ..default()
                                    },
                                    ImageNode::new(img),
                                ));
                            });
                    } else {
                        panel.spawn(Node {
                            width: unit(400.0),
                            height: unit(26.0),
                            ..default()
                        });
                    }
                }
            });

            // Top-right Featured Items panel (#4889): anchor (1,1), pos (-10, -10), size (300, 300)
            root.spawn((
                Hovered::default(),
                Node {
                    position_type: PositionType::Absolute,
                    right: unit(10.0),
                    top: unit(10.0),
                    width: unit(300.0),
                    height: unit(325.0),
                    ..default()
                },
            ))
            .with_children(|box_root| {
                box_root.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: unit(-22.0),
                        top: unit(-22.0),
                        width: unit(344.0),
                        height: unit(369.0),
                        ..default()
                    },
                    ImageNode {
                        color: Color::srgba(1.0, 1.0, 1.0, 0.808),
                        image_mode: NodeImageMode::Stretch,
                        ..ImageNode::new(shadow.clone())
                    },
                ));
                box_root
                    .spawn((
                        Node {
                            width: percent(100),
                            height: percent(100),
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.239, 0.239, 0.322)),
                    ))
                    .with_children(|card| {
                        // Header
                        card.spawn(Node {
                            width: percent(100),
                            height: unit(54.0),
                            padding: UiRect::horizontal(unit(16.0)),
                            align_items: AlignItems::Center,
                            ..default()
                        })
                        .with_children(|hdr| {
                            hdr.spawn((
                                Node {
                                    width: unit(feat_w),
                                    height: unit(feat_h),
                                    ..default()
                                },
                                ImageNode::new(feat_img),
                            ));
                        });
                        // Dark container (#5447: rgba(0, 0, 0, 0.2))
                        card.spawn((
                            Node {
                                width: percent(100),
                                flex_grow: 1.0,
                                align_items: AlignItems::Center,
                                justify_content: JustifyContent::Center,
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.2)),
                        ))
                        .with_children(|inner| {
                            inner.spawn((
                                Node {
                                    width: unit(os_w),
                                    height: unit(os_h),
                                    ..default()
                                },
                                ImageNode::new(offline_store_img),
                            ));
                        });
                        // Footer buttons (Buy Item blue #5332, All Items green #5293)
                        card.spawn(Node {
                            width: percent(100),
                            height: unit(52.0),
                            padding: UiRect::all(unit(8.0)),
                            column_gap: unit(10.0),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        })
                        .with_children(|ftr| {
                            ftr.spawn((
                                Node {
                                    padding: UiRect::axes(unit(14.0), unit(4.0)),
                                    border_radius: BorderRadius::all(unit(4.0)),
                                    align_items: AlignItems::Center,
                                    justify_content: JustifyContent::Center,
                                    ..default()
                                },
                                BackgroundColor(Color::srgb(0.090, 0.475, 1.0)),
                            ))
                            .with_children(|b| {
                                b.spawn((
                                    Node {
                                        width: unit(buy_w),
                                        height: unit(buy_h),
                                        ..default()
                                    },
                                    ImageNode::new(buy_img),
                                ));
                            });
                            ftr.spawn((
                                Node {
                                    padding: UiRect::axes(unit(14.0), unit(4.0)),
                                    border_radius: BorderRadius::all(unit(4.0)),
                                    align_items: AlignItems::Center,
                                    justify_content: JustifyContent::Center,
                                    ..default()
                                },
                                BackgroundColor(Color::srgb(0.312, 0.764, 0.213)),
                            ))
                            .with_children(|b| {
                                b.spawn((
                                    Node {
                                        width: unit(all_w),
                                        height: unit(all_h),
                                        ..default()
                                    },
                                    ImageNode::new(all_img),
                                ));
                            });
                        });
                    });
            });

            // Top-right Daily Quest panel (#4557): anchor (1,1), pos (-10, -374), size (397.9, 152)
            root.spawn((
                Hovered::default(),
                Node {
                    position_type: PositionType::Absolute,
                    right: unit(10.0),
                    top: unit(374.0),
                    width: unit(397.9),
                    height: unit(150.0),
                    ..default()
                },
            ))
            .with_children(|box_root| {
                box_root.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: unit(-22.0),
                        top: unit(-22.0),
                        width: unit(441.9),
                        height: unit(194.0),
                        ..default()
                    },
                    ImageNode {
                        color: Color::srgba(1.0, 1.0, 1.0, 0.624),
                        image_mode: NodeImageMode::Stretch,
                        ..ImageNode::new(shadow)
                    },
                ));
                box_root
                    .spawn((
                        Node {
                            width: percent(100),
                            height: percent(100),
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.239, 0.239, 0.322)),
                    ))
                    .with_children(|card| {
                        card.spawn(Node {
                            width: percent(100),
                            height: unit(54.0),
                            padding: UiRect::horizontal(unit(16.0)),
                            align_items: AlignItems::Center,
                            ..default()
                        })
                        .with_children(|hdr| {
                            hdr.spawn((
                                Node {
                                    width: unit(quest_w),
                                    height: unit(quest_h),
                                    ..default()
                                },
                                ImageNode::new(quest_img),
                            ));
                        });
                        card.spawn((
                            Node {
                                width: percent(100),
                                flex_grow: 1.0,
                                padding: UiRect::horizontal(unit(16.0)),
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.2)),
                        ))
                        .with_children(|inner| {
                            inner.spawn((
                                Node {
                                    width: unit(oq_w),
                                    height: unit(oq_h),
                                    ..default()
                                },
                                ImageNode::new(offline_quest_img),
                            ));
                        });
                    });
            });
        });
}

fn spawn_overlay(
    commands: &mut Commands,
    kind: ActiveOverlay,
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
) {
    if kind == ActiveOverlay::None {
        return;
    }

    // Inventory mode leaves the center unobstructed so the Cosmetics() close-up + drag-rotate shines.
    if kind == ActiveOverlay::Inventory {
        let (title_img, tw, th) = render_sdf_text(
            "Inventory (Drag to rotate)",
            &fonts.bold,
            &fonts.bold_atlas,
            32.0,
            [255, 255, 255],
            true,
            images,
        );
        let (back_img, bw, bh) = render_sdf_text(
            "Back (Esc)",
            &fonts.bold,
            &fonts.bold_atlas,
            36.0,
            [255, 255, 255],
            true,
            images,
        );
        commands
            .spawn((
                MenuEntity,
                OverlayRoot,
                Node {
                    position_type: PositionType::Absolute,
                    left: unit(60.0),
                    top: unit(60.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: unit(20.0),
                    ..default()
                },
            ))
            .with_children(|p| {
                p.spawn((
                    Node {
                        width: unit(tw),
                        height: unit(th),
                        ..default()
                    },
                    ImageNode::new(title_img),
                ));
                p.spawn((
                    Hovered::default(),
                    MenuAction::CloseOverlay,
                    HoverScale::with_offset(0.05),
                    HoverBgTint::auto(Color::srgb(0.239, 0.239, 0.322)),
                    HoverChildImageTint::menu_text(),
                    HoverSfx::default(),
                    Node {
                        padding: UiRect::axes(unit(18.0), unit(8.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgb(0.239, 0.239, 0.322)),
                    UiTransform::default(),
                ))
                .with_children(|b| {
                    b.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: unit(bw),
                            height: unit(bh),
                            ..default()
                        },
                        ImageNode::new(back_img),
                    ));
                });
            });
        return;
    }

    let title = match kind {
        ActiveOverlay::Crafting => "Crafting",
        ActiveOverlay::About => "About CBRW",
        _ => "",
    };
    let (title_img, tw, th) = render_sdf_text(
        title,
        &fonts.bold,
        &fonts.bold_atlas,
        34.0,
        [255, 255, 255],
        false,
        images,
    );
    let (close_img, cw, ch) = render_sdf_text(
        "X",
        &fonts.bold,
        &fonts.bold_atlas,
        28.0,
        [255, 255, 255],
        false,
        images,
    );

    commands
        .spawn((
            MenuEntity,
            OverlayRoot,
            Hovered::default(),
            UiFadeIn::backdrop(0.45),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.0)),
        ))
        .with_children(|backdrop| {
            backdrop
                .spawn((
                    Node {
                        width: unit(760.0),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::all(unit(24.0)),
                        row_gap: unit(14.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgb(0.239, 0.239, 0.322)),
                ))
                .with_children(|win| {
                    win.spawn(Node {
                        width: percent(100),
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|hdr| {
                        hdr.spawn((
                            Node {
                                width: unit(tw),
                                height: unit(th),
                                ..default()
                            },
                            ImageNode::new(title_img),
                        ));
                        hdr.spawn((
                            Hovered::default(),
                            MenuAction::CloseOverlay,
                            HoverBgTint::new(
                                Color::srgba(0.0, 0.0, 0.0, 0.3),
                                Color::srgba(0.85, 0.14, 0.14, 0.85),
                                Color::srgba(0.65, 0.08, 0.08, 0.95),
                            ),
                            HoverSfx::default(),
                            Node {
                                width: unit(44.0),
                                height: unit(44.0),
                                align_items: AlignItems::Center,
                                justify_content: JustifyContent::Center,
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.3)),
                        ))
                        .with_children(|b| {
                            b.spawn((
                                Pickable::IGNORE,
                                Node {
                                    width: unit(cw),
                                    height: unit(ch),
                                    ..default()
                                },
                                ImageNode::new(close_img),
                            ));
                        });
                    });

                    match kind {
                        ActiveOverlay::Crafting => {
                            let (ti, tw, th) = render_sdf_text(
                                "Steam Inventory crafting is offline in this local sandbox.",
                                &fonts.bold,
                                &fonts.bold_atlas,
                                20.0,
                                [230, 234, 244],
                                false,
                                images,
                            );
                            win.spawn((
                                Node {
                                    width: unit(tw),
                                    height: unit(th),
                                    ..default()
                                },
                                ImageNode::new(ti),
                            ));
                        }
                        ActiveOverlay::About => {
                            for line in [
                                "CBRW - Crab Game Rust Rewrite (Bevy 0.20 + Avian 0.8)",
                                "Measured against Crab Game 1.362 via Il2CppDumper, Ghidra and UnityPy.",
                                "Start Game opens your own lobby, Find Game lists the open ones.",
                                "Without a lobby: --dorm or --map. Esc closes windows.",
                            ] {
                                let (ti, tw, th) = render_sdf_text(
                                    line,
                                    &fonts.bold,
                                    &fonts.bold_atlas,
                                    20.0,
                                    [230, 234, 244],
                                    false,
                                    images,
                                );
                                win.spawn((
                                    Node {
                                        width: unit(tw),
                                        height: unit(th),
                                        ..default()
                                    },
                                    ImageNode::new(ti),
                                ));
                            }
                        }
                        _ => {}
                    }
                });
        });
}

fn despawn_menu(
    mut commands: Commands,
    mut physics_time: ResMut<Time<Physics>>,
    entities: Query<Entity, With<MenuEntity>>,
) {
    physics_time.unpause();
    for entity in &entities {
        // It may have gone together with its parent.
        commands.entity(entity).try_despawn();
    }
}

fn update_menu_camera(
    time: Res<Time>,
    settings: Res<GameSettings>,
    mut cam: Single<(&mut MenuCameraCtrl, &mut Projection, &mut Transform)>,
) {
    let dt = time.delta_secs();
    let (ref mut ctrl, ref mut proj, ref mut tf) = *cam;
    let cur_fov = match proj.bypass_change_detection() {
        Projection::Perspective(p) => p.fov,
        _ => return,
    };
    let mut fov_deg = cur_fov.to_degrees();
    ctrl.step(&mut fov_deg, tf, dt, settings.camera_shake);
    let next_fov = fov_deg.to_radians();
    if (next_fov - cur_fov).abs() > 1e-6 {
        if let Projection::Perspective(ref mut persp) = **proj {
            persp.fov = next_fov;
        }
    }
}

fn update_drag_rotate(
    time: Res<Time>,
    mouse: Res<ButtonInput<MouseButton>>,
    window: Single<&Window>,
    ui_hovers: Query<&Hovered>,
    mut player: Single<(&mut DragRotate, &mut Transform)>,
) {
    let over_ui = ui_hovers.iter().any(|h| h.get());
    let cursor_pos = window.cursor_position();

    if mouse.just_pressed(MouseButton::Left) {
        if over_ui {
            return;
        }
        if let Some(pos) = cursor_pos {
            player.0.dragging = true;
            player.0.prev_mouse = pos;
        }
    }
    if mouse.just_released(MouseButton::Left) {
        player.0.dragging = false;
    }
    if mouse.pressed(MouseButton::Left) && player.0.dragging {
        if let Some(pos) = cursor_pos {
            let dx = pos.x - player.0.prev_mouse.x;
            player.0.add_drag(dx);
            player.0.prev_mouse = pos;
        }
    }

    let step_deg = player.0.step_vel(time.delta_secs());
    if step_deg != 0.0 {
        // Mirroring Z flips Unity's left-handed +Y rotation into Bevy's right-handed -Y rotation.
        player.1.rotate_y(-step_deg.to_radians());
    }
}

fn update_music(
    time: Res<Time>,
    settings: Res<GameSettings>,
    fade: Res<FadeState>,
    mut music: Query<(&mut MenuMusic, Option<&mut AudioSink>)>,
    mut ambience: Query<&mut AudioSink, (With<MenuAmbience>, Without<MenuMusic>)>,
    mut last_music_vol: Local<Option<f32>>,
    mut last_amb_vol: Local<Option<f32>>,
) {
    // Bevy's GlobalVolume only counts when a sound begins, AudioListener.volume always does.
    let duck = fade.audio_duck_factor() * settings.master_volume();
    let target_music = settings.music_volume() * MUSIC_VOL_SCALE;
    for (mut m, sink) in &mut music {
        if m.timer < m.fade_secs {
            m.timer = (m.timer + time.delta_secs()).min(m.fade_secs);
        }
        let frac = (m.timer / m.fade_secs.max(0.001)).clamp(0.0, 1.0);
        let vol = if target_music <= 0.001 {
            0.0
        } else {
            (m.start_vol + (target_music - m.start_vol) * frac) * duck
        };
        if let Some(mut sink) = sink {
            if last_music_vol.is_none_or(|prev| (prev - vol).abs() > 1e-4) {
                sink.set_volume(Volume::Linear(vol));
                *last_music_vol = Some(vol);
            }
        }
    }
    let amb_vol = AMBIENCE_VOL * duck;
    if last_amb_vol.is_none_or(|prev| (prev - amb_vol).abs() > 1e-4) {
        for mut sink in &mut ambience {
            sink.set_volume(Volume::Linear(amb_vol));
            *last_amb_vol = Some(amb_vol);
        }
    }
}

fn sync_main_menu_visibility(
    overlay: Res<ActiveOverlay>,
    settings_ui: Res<SettingsUiState>,
    picker: Res<MapPickerState>,
    windows: Query<(), With<NeedsPointer>>,
    mut main_ui: Single<&mut Visibility, With<MainMenuRoot>>,
) {
    let is_covered =
        *overlay != ActiveOverlay::None || settings_ui.open || picker.open || !windows.is_empty();
    let want = if !is_covered {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    if **main_ui != want {
        **main_ui = want;
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_button_clicks(
    mut commands: Commands,
    time: Res<Time>,
    mut clicks: MessageReader<PointerClick>,
    (handles, mut cooldown): (Res<MenuAudioHandles>, ResMut<UiSfxCooldown>),
    fonts: Res<MenuFonts>,
    settings: Res<GameSettings>,
    (mut settings_ui, mut panel, mut overlay, fade): (
        ResMut<SettingsUiState>,
        ResMut<NextState<Panel>>,
        ResMut<ActiveOverlay>,
        Res<FadeState>,
    ),
    mut images: ResMut<Assets<Image>>,
    mut exit: MessageWriter<AppExit>,
    mut cam: Single<&mut MenuCameraCtrl>,
    overlays: Query<Entity, With<OverlayRoot>>,
    buttons: Query<&MenuAction>,
    parents: Query<&ChildOf>,
) {
    if fade.is_fading_out() {
        clicks.clear();
        return;
    }
    let mut rebuild_overlay: Option<ActiveOverlay> = None;
    for click in clicks.read() {
        if click.button != PointerButton::Primary {
            continue;
        }
        let mut cursor = click.entity;
        let mut action = None;
        for _ in 0..4 {
            if let Ok(a) = buttons.get(cursor) {
                action = Some(*a);
                break;
            }
            if let Ok(parent) = parents.get(cursor) {
                cursor = parent.parent();
            } else {
                break;
            }
        }
        let Some(action) = action else {
            continue;
        };

        // ButtonSfx.OnPointerClick (0x13A68F0): play BtnPress.
        play_btn_sfx(&mut commands, &handles, settings.master_volume());
        match action {
            MenuAction::StartGame => {
                cooldown.suppress_briefly(time.elapsed_secs_f64());
                panel.set(Panel::Hosting);
            }
            MenuAction::FindGame => {
                cooldown.suppress_briefly(time.elapsed_secs_f64());
                panel.set(Panel::Browser);
            }
            MenuAction::Inventory => {
                cooldown.suppress_briefly(time.elapsed_secs_f64());
                cam.set_cosmetics();
                rebuild_overlay = Some(ActiveOverlay::Inventory);
            }
            MenuAction::Crafting => {
                cooldown.suppress_briefly(time.elapsed_secs_f64());
                rebuild_overlay = Some(ActiveOverlay::Crafting);
            }
            MenuAction::Settings => {
                cooldown.suppress_briefly(time.elapsed_secs_f64());
                open_settings(&mut settings_ui, SettingsTab::Gameplay);
            }
            MenuAction::About => {
                cooldown.suppress_briefly(time.elapsed_secs_f64());
                rebuild_overlay = Some(ActiveOverlay::About);
            }
            MenuAction::Exit => {
                exit.write(AppExit::Success);
            }
            MenuAction::CloseOverlay => {
                cooldown.suppress_briefly(time.elapsed_secs_f64());
                if *overlay == ActiveOverlay::Inventory {
                    cam.set_menu();
                }
                rebuild_overlay = Some(ActiveOverlay::None);
            }
        }
    }

    if let Some(new_ov) = rebuild_overlay {
        for e in &overlays {
            commands.entity(e).despawn();
        }
        *overlay = new_ov;
        spawn_overlay(&mut commands, new_ov, &fonts, &mut images);
    }
}

/// `WindowAnim.Update` (0x17FF470): Escape invokes the active window's Back button.
fn handle_escape_close(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    settings_ui: Res<SettingsUiState>,
    picker: Res<MapPickerState>,
    mut overlay: ResMut<ActiveOverlay>,
    mut cam: Single<&mut MenuCameraCtrl>,
    overlays: Query<Entity, With<OverlayRoot>>,
) {
    if settings_ui.open || picker.open {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) && *overlay != ActiveOverlay::None {
        if *overlay == ActiveOverlay::Inventory {
            cam.set_menu();
        }
        for e in &overlays {
            commands.entity(e).despawn();
        }
        *overlay = ActiveOverlay::None;
    }
}

fn settings_preview(
    mut stage: Local<u8>,
    mut timer: Local<f32>,
    time: Res<Time>,
    mut commands: Commands,
    mut settings_ui: ResMut<SettingsUiState>,
    mut exit: MessageWriter<AppExit>,
) {
    const TABS: [(SettingsTab, &str); 5] = [
        (SettingsTab::Gameplay, "target/settings-gameplay.png"),
        (SettingsTab::Controls, "target/settings-controls.png"),
        (SettingsTab::Graphics, "target/settings-graphics.png"),
        (SettingsTab::Video, "target/settings-video.png"),
        (SettingsTab::Audio, "target/settings-audio.png"),
    ];
    *timer += time.delta_secs();
    let idx = (*stage / 2) as usize;
    if idx >= TABS.len() {
        exit.write(AppExit::Success);
        return;
    }
    let (tab, path) = TABS[idx];
    if *stage % 2 == 0 {
        if *stage == 0 && *timer < 1.5 {
            return;
        }
        if *stage > 0 && *timer < 0.35 {
            return;
        }
        let _ = fs::remove_file(path);
        open_settings(&mut settings_ui, tab);
        *stage += 1;
        *timer = 0.0;
    } else if *timer >= 0.45 && !std::path::Path::new(path).exists() && *timer < 0.8 {
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
        *timer = 0.8;
    } else if std::path::Path::new(path).exists() || *timer >= 4.0 {
        *stage += 1;
        *timer = 0.0;
    }
}

fn menu_preview(
    mut stage: Local<u8>,
    mut timer: Local<f32>,
    time: Res<Time>,
    mut commands: Commands,
    mut cam: Single<&mut MenuCameraCtrl>,
    mut main_ui: Single<&mut Visibility, With<MainMenuRoot>>,
    mut exit: MessageWriter<AppExit>,
) {
    *timer += time.delta_secs();
    match *stage {
        0 if *timer >= 2.5 => {
            let _ = fs::remove_file("target/menu.png");
            let _ = fs::remove_file("target/menu-cosmetics.png");
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk("target/menu.png"));
            *stage = 1;
        }
        1 if std::path::Path::new("target/menu.png").exists() && *timer >= 3.0 => {
            cam.set_cosmetics();
            **main_ui = Visibility::Hidden;
            *stage = 2;
            *timer = 0.0;
        }
        2 if *timer >= 2.2 => {
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk("target/menu-cosmetics.png"));
            *stage = 3;
            *timer = 0.0;
        }
        3 if std::path::Path::new("target/menu-cosmetics.png").exists() || *timer >= 5.0 => {
            println!(
                "Menu preview captures written to target/menu.png and target/menu-cosmetics.png"
            );
            exit.write(AppExit::Success);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_camera_lerps_to_cosmetics_and_back() {
        let mut ctrl = MenuCameraCtrl::new();
        let mut fov = MENU_CAM_FOV_DEG;
        let mut tf = Transform::from_translation(MENU_CAM_POS);
        ctrl.set_cosmetics();
        assert!(ctrl.cosmetics_mode);
        for _ in 0..180 {
            ctrl.step(&mut fov, &mut tf, 1.0 / 60.0, true);
        }
        assert!((fov - COSMETICS_CAM_FOV_DEG).abs() < 0.05, "fov={fov}");
        assert!(tf.translation.distance(COSMETICS_CAM_POS) < 0.02);
        assert!(
            ctrl.shaker.instances.is_empty(),
            "shake should stop in cosmetics mode"
        );

        ctrl.set_menu();
        assert!(
            !ctrl.shaker.instances.is_empty(),
            "shake should restart on returning to menu"
        );
        for _ in 0..180 {
            ctrl.step(&mut fov, &mut tf, 1.0 / 60.0, false);
        }
        assert!((fov - MENU_CAM_FOV_DEG).abs() < 0.05, "fov={fov}");
        assert!(tf.translation.distance(MENU_CAM_POS) < 0.02);
    }

    #[test]
    fn drag_rotate_clamps_and_decelerates() {
        let mut d = DragRotate::default();
        d.add_drag(-500.0);
        assert_eq!(d.rot_vel, DRAG_MAX_VEL);
        let first_step = d.step_vel(1.0 / 60.0);
        // 300 * 4 = 1200 deg/s -> 20 deg in 1/60 s
        assert!((first_step - 20.0).abs() < 1e-3, "first_step={first_step}");
        for _ in 0..300 {
            d.step_vel(1.0 / 60.0);
        }
        assert_eq!(d.rot_vel, 0.0);
    }

    #[test]
    fn button_hover_scales_to_1_1_and_back() {
        let mut h = HoverScale::default();
        h.enter();
        let mut s = 1.0;
        for _ in 0..30 {
            s = h.step(1.0 / 60.0);
        }
        assert!((s - 1.1).abs() < 1e-4, "s={s}");
        assert!(h.done);
        h.exit();
        for _ in 0..30 {
            s = h.step(1.0 / 60.0);
        }
        assert!((s - 1.0).abs() < 1e-4, "s={s}");
        assert!(h.done);
    }

    #[test]
    fn snow_curve_peaks_near_0_09_and_tapers() {
        assert!(snow_size_curve(0.0).abs() < 1e-5);
        assert!((snow_size_curve(0.089725) - 1.0).abs() < 1e-3);
        assert!(snow_size_curve(0.5) > 0.3 && snow_size_curve(0.5) < 0.8);
        assert!(snow_size_curve(1.0).abs() < 1e-5);
    }

    #[test]
    fn rejects_partial_menu_audio_cache() {
        for data in [&b""[..], b"MA01", b"MA01broken123456"] {
            assert!(decode_audio(data).is_err());
        }
    }

    #[test]
    fn menu_music_cache_has_audible_main_theme() {
        let path = PathBuf::from("target/menu/audio.bin");
        if !path.exists() {
            return;
        }
        let clips = decode_audio(&fs::read(&path).unwrap()).unwrap();
        let samples: Vec<f32> = clips[2].decoder().collect();
        assert!(samples.len() > 20_000_000, "MainTheme unexpectedly short");
        let rms =
            (samples.iter().take(44100 * 10).map(|s| s * s).sum::<f32>() / (44100.0 * 10.0)).sqrt();
        assert!(rms > 0.02, "MainTheme opening RMS too quiet: {rms}");
    }
}
