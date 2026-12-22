//! Crab Game 1:1 Victory Screen (`level55` — `WinScreen` / `WinManager` `ggm#955`).
//!
//! Ported from `level55`, `sharedassets55.assets`, `sharedassets2.assets`, and `sharedassets7.assets`:
//! - 3 dramatic narrow-FOV spotlight camera cuts (`Main Camera (1)` 5.5°, `(2)` 5.5°, `(3)` 2.5°)
//!   each firing `Lights` stadium clunk SFX (`sa2#113`, vol 0.75) and its narrow Spot Light.
//! - Stage 4 full reveal (`Main Camera` zooming `1.5° -> 28.0°`, `ggm#529`), warm Directional Light,
//!   looping `Cheering` ambience (`sa55#5`, vol 0.35), looping `Karlsonvibe` (`sa7#7`, vol 0.35),
//!   falling snow at `Snow (1)`, live GPU-skinned `OnlinePlayer` dancing `Shuffling` (`sa0#571`),
//!   and bottom-centered TMP SDF UI (`WinnerText` 80pt, `PriceTesxt` 60pt, `OtherText` 36pt).

use crate::{
    AppMode,
    effect::vfx::SpawnVfx,
    sound::{PcmClip, decode_pcm_chunk},
    ui::{
        fade::{FadeState, TransitionTarget},
        menu::{MenuFonts, render_sdf_text as render_tmp_text},
    },
    world::models::{ModelsAssets, spawn_animated_player},
};
use bevy::{
    asset::RenderAssetUsages,
    audio::Volume,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, PrimitiveTopology, skinning::SkinnedMeshInverseBindposes},
    picking::Pickable,
    prelude::*,
    render::{
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        view::screenshot::{Screenshot, save_to_disk},
    },
    window::{CursorGrabMode, CursorOptions},
};
use fps_controller::settings::{GameSettings, ManagedGraphicsCamera};
use serde::Deserialize;
use std::{collections::HashMap, fs, io, path::PathBuf, process::Command};

#[derive(Deserialize)]
#[allow(dead_code)]
struct WinBatch {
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
#[allow(dead_code)]
struct WinCamSpec {
    pos: [f32; 3],
    rot_cam: [f32; 4],
    forward: [f32; 3],
    fov: f32,
    path: String,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
struct WinLightSpec {
    name: String,
    path: String,
    #[serde(rename = "type")]
    light_type: i32,
    color: [f32; 3],
    intensity: f32,
    range: f32,
    spot_angle: f32,
    pos: [f32; 3],
    rot_cam: [f32; 4],
    forward: [f32; 3],
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
struct WinPlayerSpec {
    pos: [f32; 3],
    rot_cam: [f32; 4],
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct WinManifest {
    version: String,
    env_batches: Vec<WinBatch>,
    cameras: HashMap<String, WinCamSpec>,
    lights: Vec<WinLightSpec>,
    player: Option<WinPlayerSpec>,
    snow_pos: [f32; 3],
}

#[derive(Resource)]
struct WinAssets {
    dir: PathBuf,
    manifest: WinManifest,
    vertices: Vec<u8>,
    clips: [PcmClip; 3], // 0=Lights, 1=Cheering, 2=Karlsonvibe
    handles: Option<[Handle<PcmClip>; 3]>,
}

/// Customizable winner banner text (defaults match Unity `level55`: `'Dani'`, `'Won 500,000$'`, `'pogchamp'`).
#[derive(Resource, Clone)]
pub struct WinBannerConfig {
    pub winner_name: String,
    pub prize_text: String,
    pub other_text: String,
}

impl Default for WinBannerConfig {
    fn default() -> Self {
        Self {
            winner_name: "Dani".into(),
            prize_text: "Won 500,000$".into(),
            other_text: "pogchamp".into(),
        }
    }
}

#[derive(Component)]
struct WinEntity;

#[derive(Component)]
struct WinMainCam;

#[derive(Component)]
struct WinDirLight;

#[derive(Component)]
struct WinSpotLight(usize); // 0, 1, 2

#[derive(Component)]
struct WinRevealUi;

#[derive(Component)]
struct WinMusicAudio;

#[derive(Resource, Default)]
struct WinSequenceState {
    elapsed: f32,
    wall_time: f32,
    stage: i32, // 0=spot1, 1=spot2, 2=spot3, 3=reveal
    reveal_started: bool,
    preview_spot_saved: bool,
    preview_reveal_time: f32,
    preview_reveal_saved: bool,
}

const STAGE_DUR_SECS: f32 = 1.25;
const REVEAL_FOV_START: f32 = 1.5;
const REVEAL_FOV_END: f32 = 28.0; // level55 Camera ggm#529 exact float 28.0

pub fn is_win_arg() -> bool {
    std::env::args_os().any(|s| s == "--win" || s == "--win-preview")
}

pub fn is_win_preview() -> bool {
    std::env::args_os().any(|s| s == "--win-preview")
}

pub fn install(app: &mut App) -> io::Result<()> {
    let assets = load_or_import_win()?;
    app.insert_resource(assets)
        .init_resource::<WinBannerConfig>()
        .init_resource::<WinSequenceState>()
        .add_systems(OnEnter(AppMode::WinScreen), setup_win_screen)
        .add_systems(OnExit(AppMode::WinScreen), teardown_win_screen)
        .add_systems(
            Update,
            (tick_win_sequence, win_input, win_preview_capture)
                .run_if(in_state(AppMode::WinScreen)),
        );
    Ok(())
}

fn load_or_import_win() -> io::Result<WinAssets> {
    let dir = PathBuf::from("target/win");
    let path = dir.join("win.json");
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
                "numpy",
                "--with",
                "Pillow",
                "python",
                "importers/import_win.py",
                &crab_data,
                dir.to_str().unwrap_or("target/win"),
            ])
            .status()?;
        if !status.success() {
            return Err(io::Error::other("importers/import_win.py failed"));
        }
    }
    let manifest: WinManifest = serde_json::from_str(&fs::read_to_string(&path)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let vertices = fs::read(dir.join("vertices.bin"))?;
    let audio_raw = fs::read(dir.join("audio.bin"))?;
    let mut cur = audio_raw.as_slice();
    let c0 = decode_pcm_chunk(&mut cur, "win Lights PCM")?;
    let c1 = decode_pcm_chunk(&mut cur, "win Cheering PCM")?;
    let c2 = decode_pcm_chunk(&mut cur, "win Karlsonvibe PCM")?;
    Ok(WinAssets {
        dir,
        manifest,
        vertices,
        clips: [c0, c1, c2],
        handles: None,
    })
}

fn load_mip_tex(
    dir: &PathBuf,
    desc: [u32; 3],
    srgb: bool,
    images: &mut Assets<Image>,
) -> Option<Handle<Image>> {
    let bytes = fs::read(dir.join(format!("tex_{}.rgba", desc[0]))).ok()?;
    let (w, h) = (desc[1], desc[2]);
    let mut mip_count = 1u32;
    let (mut mw, mut mh) = (w, h);
    while mw > 1 || mh > 1 {
        mw = (mw / 2).max(1);
        mh = (mh / 2).max(1);
        mip_count += 1;
    }
    let mut img = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        bytes,
        if srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        },
        RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_descriptor.mip_level_count = mip_count;
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    Some(images.add(img))
}

fn load_ui_png(rel: &str, images: &mut Assets<Image>) -> Option<Handle<Image>> {
    let bytes = fs::read(PathBuf::from("target/loading/ui").join(rel)).ok()?;
    let img = Image::from_buffer(
        &bytes,
        bevy::image::ImageType::Extension("png"),
        bevy::image::CompressedImageFormats::NONE,
        true,
        ImageSampler::Default,
        RenderAssetUsages::RENDER_WORLD,
    )
    .ok()?;
    Some(images.add(img))
}

fn build_env_mesh(bytes: &[u8]) -> Mesh {
    let n = bytes.len() / 32;
    let mut pos = Vec::with_capacity(n);
    let mut norm = Vec::with_capacity(n);
    let mut uv = Vec::with_capacity(n);
    for c in bytes.chunks_exact(32) {
        let f = |i: usize| f32::from_le_bytes(c[i..i + 4].try_into().unwrap());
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

fn setup_win_screen(
    mut commands: Commands,
    mut win: ResMut<WinAssets>,
    mut models: ResMut<ModelsAssets>,
    mut seq: ResMut<WinSequenceState>,
    banner: Res<WinBannerConfig>,
    fonts: Option<Res<MenuFonts>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut inv_binds: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut audio_assets: ResMut<Assets<PcmClip>>,
    mut spawn_vfx: MessageWriter<SpawnVfx>,
    mut cursor: Single<&mut CursorOptions>,
) {
    cursor.grab_mode = CursorGrabMode::None;
    cursor.visible = true;
    *seq = WinSequenceState {
        elapsed: 0.0,
        wall_time: 0.0,
        stage: -1,
        reveal_started: false,
        preview_spot_saved: false,
        preview_reveal_time: 0.0,
        preview_reveal_saved: false,
    };

    if win.handles.is_none() {
        let h0 = audio_assets.add(win.clips[0].clone());
        let h1 = audio_assets.add(win.clips[1].clone());
        let h2 = audio_assets.add(win.clips[2].clone());
        win.handles = Some([h0, h1, h2]);
    }

    // 1. Spawn all 11 static playground environment batches from level55
    let mut byte_off = 0usize;
    let dir = win.dir.clone();
    for b in &win.manifest.env_batches {
        let byte_len = b.count * 32;
        if byte_off + byte_len > win.vertices.len() {
            break;
        }
        let mesh_h = meshes.add(build_env_mesh(&win.vertices[byte_off..byte_off + byte_len]));
        byte_off += byte_len;
        let base_tex = b
            .texture
            .and_then(|d| load_mip_tex(&dir, d, true, &mut images));
        let norm_tex = b
            .normal
            .and_then(|d| load_mip_tex(&dir, d, false, &mut images));
        let occ_tex = b
            .occlusion
            .and_then(|d| load_mip_tex(&dir, d, false, &mut images));
        let mat_h = materials.add(StandardMaterial {
            base_color: Color::srgb(b.color[0], b.color[1], b.color[2]),
            base_color_texture: base_tex,
            normal_map_texture: norm_tex,
            occlusion_texture: occ_tex,
            emissive: LinearRgba::rgb(b.glow[0], b.glow[1], b.glow[2]),
            perceptual_roughness: (1.0 - b.gloss.clamp(0.0, 0.95)).clamp(0.08, 1.0),
            metallic: b.metallic.clamp(0.0, 1.0),
            ..default()
        });
        commands.spawn((
            WinEntity,
            Mesh3d(mesh_h),
            MeshMaterial3d(mat_h),
            Transform::IDENTITY,
        ));
    }

    // 2. Spawn live GPU-skinned OnlinePlayer dancing `Shuffling` at exact level55 position!
    let player_pos = win
        .manifest
        .player
        .as_ref()
        .map(|p| Vec3::from_array(p.pos))
        .unwrap_or(Vec3::new(0.5, -2.211, 0.5));
    let dancer = spawn_animated_player(
        &mut commands,
        &mut models,
        &mut meshes,
        &mut materials,
        &mut images,
        &mut inv_binds,
        player_pos,
        Quat::from_rotation_y(std::f32::consts::PI), // facing +Z directly toward the camera!
        "Shuffling",
        "Hair1",
        Some([0.15, 0.56, 0.58]),
    );
    commands.entity(dancer).insert(WinEntity);

    // 3. Spawn Camera (starts at Spotlight 1, cycles -> Spotlight 2 -> Spotlight 3 -> Final Reveal)
    let start_cam = win
        .manifest
        .cameras
        .get("Main Camera (1)")
        .cloned()
        .unwrap_or(WinCamSpec {
            pos: [7.0, -2.3, 13.0],
            rot_cam: [0.0, 0.0, 0.0, 1.0],
            forward: [0.0, 0.0, -1.0],
            fov: 5.5,
            path: String::new(),
        });
    let target_chest = player_pos + Vec3::new(0.0, 0.25, 0.0);
    commands.spawn((
        WinEntity,
        WinMainCam,
        Camera3d::default(),
        bevy::core_pipeline::tonemapping::Tonemapping::Linear,
        Msaa::Off,
        ManagedGraphicsCamera {
            bloom_intensity: 0.18,
            apply_fov: false,
            allow_ao: true,
        },
        Camera {
            clear_color: ClearColorConfig::Custom(Color::srgb(0.02, 0.03, 0.06)),
            ..default()
        },
        Projection::from(PerspectiveProjection {
            fov: start_cam.fov.to_radians(),
            near: 0.1,
            ..default()
        }),
        Transform::from_translation(Vec3::from_array(start_cam.pos))
            .looking_at(target_chest, Vec3::Y),
    ));

    // 4. Spawn 3 dramatic Spot Lights (matching Main Camera 1/2/3) + Directional Light (off until reveal!)
    let mut spot_idx = 0usize;
    for l in &win.manifest.lights {
        if l.light_type == 0 && spot_idx < 3 {
            let lpos = Vec3::from_array(l.pos);
            let outer = (l.spot_angle * 0.5).to_radians().clamp(0.28, 0.65);
            commands.spawn((
                WinEntity,
                WinSpotLight(spot_idx),
                SpotLight {
                    color: Color::srgb(l.color[0], l.color[1], l.color[2]),
                    intensity: 0.0, // activated per stage
                    range: l.range.max(55.0),
                    outer_angle: outer,
                    inner_angle: outer * 0.55,
                    shadow_maps_enabled: true,
                    ..default()
                },
                Transform::from_translation(lpos).looking_at(target_chest, Vec3::Y),
            ));
            spot_idx += 1;
        } else if l.light_type == 1 {
            commands.spawn((
                WinEntity,
                WinDirLight,
                DirectionalLight {
                    color: Color::srgb(l.color[0], l.color[1], l.color[2]),
                    illuminance: 0.0, // revealed in stage 3!
                    shadow_maps_enabled: true,
                    ..default()
                },
                Transform::from_xyz(12.0, 18.0, 14.0).looking_at(player_pos, Vec3::Y),
            ));
        }
    }
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.18, 0.22, 0.30),
        brightness: 15.0, // dramatic pitch darkness during spotlights!
        ..default()
    });

    // 5. Spawn falling Snow (1) VFX at level55's measured snow origin
    spawn_vfx.write(SpawnVfx {
        name: "Snow (1)".into(),
        position: Vec3::from_array(win.manifest.snow_pos),
        rotation: Quat::IDENTITY,
        scale: 1.0,
        force_loop: true,
    });

    // 6. Spawn level55 Victory Canvas UI (hidden until Stage 3 full reveal!)
    let grad_bott = load_ui_png("GradientBottLong.png", &mut images);
    let vignette = load_ui_png("vignette.png", &mut images);
    let winner_img = fonts.as_ref().map(|f| {
        render_tmp_text(
            &banner.winner_name,
            &f.bold,
            &f.bold_atlas,
            80.0,
            [255, 255, 255],
            true,
            &mut images,
        )
    });
    let prize_img = fonts.as_ref().map(|f| {
        render_tmp_text(
            &banner.prize_text,
            &f.bold,
            &f.bold_atlas,
            60.0,
            [255, 232, 110],
            true,
            &mut images,
        )
    });
    let other_img = fonts.as_ref().map(|f| {
        render_tmp_text(
            &banner.other_text,
            &f.bold,
            &f.bold_atlas,
            36.0,
            [220, 235, 255],
            true,
            &mut images,
        )
    });

    commands
        .spawn((
            WinEntity,
            WinRevealUi,
            Visibility::Hidden,
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
        ))
        .with_children(|root| {
            // Bottom gradient (`GradientBottLong`)
            if let Some(gb) = grad_bott {
                root.spawn((
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    ImageNode {
                        color: Color::srgba(0.0, 0.0, 0.0, 0.72),
                        image_mode: NodeImageMode::Stretch,
                        ..ImageNode::new(gb)
                    },
                ));
            }
            // Full-screen Vignette (alpha 0.251)
            if let Some(v) = vignette {
                root.spawn((
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    ImageNode {
                        color: Color::srgba(0.0, 0.0, 0.0, 0.251),
                        image_mode: NodeImageMode::Stretch,
                        ..ImageNode::new(v)
                    },
                ));
            }
            // Bottom-centered WinnerText (y=162.2), PriceTesxt (y=88.0), OtherText (y=20.0)
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    right: Val::Px(0.0),
                    bottom: Val::Px(24.0),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(4.0),
                    ..default()
                },
            ))
            .with_children(|col| {
                if let Some((img, w, h)) = winner_img {
                    col.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: Val::Px(w),
                            height: Val::Px(h),
                            ..default()
                        },
                        ImageNode::new(img),
                    ));
                }
                if let Some((img, w, h)) = prize_img {
                    col.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: Val::Px(w),
                            height: Val::Px(h),
                            ..default()
                        },
                        ImageNode::new(img),
                    ));
                }
                if let Some((img, w, h)) = other_img {
                    col.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: Val::Px(w),
                            height: Val::Px(h),
                            ..default()
                        },
                        ImageNode::new(img),
                    ));
                }
                col.spawn((
                    Pickable::IGNORE,
                    Text::new("[R] Replay Spotlight Sequence   |   [Esc] Main Menu"),
                    TextFont {
                        font_size: FontSize::Px(15.0),
                        ..default()
                    },
                    TextColor(Color::srgba(0.85, 0.90, 0.98, 0.7)),
                ));
            });
        });
}

fn tick_win_sequence(
    time: Res<Time>,
    mut commands: Commands,
    win: Res<WinAssets>,
    settings: Res<GameSettings>,
    mut seq: ResMut<WinSequenceState>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut cam_q: Query<(&mut Transform, &mut Projection, &mut Camera), With<WinMainCam>>,
    mut spot_q: Query<(&WinSpotLight, &mut SpotLight)>,
    mut dir_q: Query<&mut DirectionalLight, With<WinDirLight>>,
    mut ui_q: Query<&mut Visibility, With<WinRevealUi>>,
) {
    let dt = time.delta_secs().clamp(0.0, 0.05);
    seq.elapsed += dt;

    let player_pos = win
        .manifest
        .player
        .as_ref()
        .map(|p| Vec3::from_array(p.pos))
        .unwrap_or(Vec3::new(0.5, -2.211, 0.5));
    let target_chest = player_pos + Vec3::new(0.0, 0.25, 0.0);

    let desired_stage = if seq.elapsed < STAGE_DUR_SECS {
        0
    } else if seq.elapsed < STAGE_DUR_SECS * 2.0 {
        1
    } else if seq.elapsed < STAGE_DUR_SECS * 3.0 {
        2
    } else {
        3
    };

    let stage_changed = desired_stage != seq.stage;
    if stage_changed {
        seq.stage = desired_stage;
        // Fire stadium `Lights` spotlight clunk SFX on cuts 0, 1, 2!
        if desired_stage <= 2 {
            if let Some(ref handles) = win.handles {
                if !is_win_preview() && settings.master_volume() > 0.001 {
                    commands.spawn((
                        WinEntity,
                        AudioPlayer(handles[0].clone()),
                        PlaybackSettings::DESPAWN.with_volume(Volume::Linear(0.75)),
                    ));
                }
            }
            for (ws, mut sl) in &mut spot_q {
                sl.intensity = if ws.0 == desired_stage as usize {
                    380_000.0
                } else {
                    0.0
                };
            }
            for mut dl in &mut dir_q {
                dl.illuminance = 0.0;
            }
            ambient.color = Color::srgb(0.18, 0.22, 0.30);
            ambient.brightness = 28.0;
        } else if !seq.reveal_started {
            // Stage 3: FULL REVEAL! Daylight up (matching menu.rs 4200 lux), SpotLights off, Cheering + Karlsonvibe start!
            seq.reveal_started = true;
            for (_, mut sl) in &mut spot_q {
                sl.intensity = 0.0;
            }
            for mut dl in &mut dir_q {
                dl.illuminance = 3_600.0;
            }
            ambient.color = Color::srgb(0.59, 0.65, 0.75);
            ambient.brightness = 310.0;
            for mut v in &mut ui_q {
                *v = Visibility::Visible;
            }
            if let Some(ref handles) = win.handles {
                if !is_win_preview() && settings.master_volume() > 0.001 {
                    // Cheering ambience (vol=0.35, looping)
                    commands.spawn((
                        WinEntity,
                        WinMusicAudio,
                        AudioPlayer(handles[1].clone()),
                        PlaybackSettings::LOOP.with_volume(Volume::Linear(0.35)),
                    ));
                    // Karlsonvibe victory dance music (vol=0.35 * music_vol, looping)
                    let mvol = (0.35 * settings.music_volume()).max(0.0);
                    commands.spawn((
                        WinEntity,
                        WinMusicAudio,
                        AudioPlayer(handles[2].clone()),
                        PlaybackSettings::LOOP.with_volume(Volume::Linear(mvol)),
                    ));
                }
            }
        }
    }

    // Drive active camera transform & FOV
    if let Ok((mut ctf, mut proj, mut cam)) = cam_q.single_mut() {
        match seq.stage {
            0 | 1 | 2 => {
                cam.clear_color = ClearColorConfig::Custom(Color::srgb(0.015, 0.02, 0.04));
                let cname = match seq.stage {
                    0 => "Main Camera (1)",
                    1 => "Main Camera (2)",
                    _ => "Main Camera (3)",
                };
                let stage_t = (seq.elapsed - seq.stage as f32 * STAGE_DUR_SECS).max(0.0);
                if let Some(spec) = win.manifest.cameras.get(cname) {
                    let base = Vec3::from_array(spec.pos);
                    // Subtle dramatic zoom-in dolly (`ggm#597` float 0.2)
                    let dir = (target_chest - base).normalize_or_zero();
                    ctf.translation = base + dir * (stage_t * 0.65);
                    ctf.look_at(target_chest + Vec3::new(0.0, 0.15, 0.0), Vec3::Y);
                    if let Projection::Perspective(ref mut p) = *proj {
                        p.fov = (spec.fov + 12.0).to_radians(); // framing full winner silhouette cleanly
                    }
                }
            }
            _ => {
                cam.clear_color = ClearColorConfig::Custom(Color::srgb(0.184, 0.661, 1.0));
                let rev_t = (seq.elapsed - STAGE_DUR_SECS * 3.0).max(0.0);
                let u = (rev_t / 1.15).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - u).powi(3);
                // Smooth FOV zoom-out from tight dramatic angle to `28.0°` (`ggm#529`)
                let fov = REVEAL_FOV_START + (REVEAL_FOV_END - REVEAL_FOV_START) * eased;
                let base = Vec3::new(0.5, -1.1, 13.0);
                let sway_x = (rev_t * 0.45).sin() * 0.35;
                ctf.translation = base + Vec3::new(sway_x, 0.0, 0.0);
                ctf.look_at(Vec3::new(0.5, -1.85, 0.5), Vec3::Y);
                if let Projection::Perspective(ref mut p) = *proj {
                    p.fov = fov.to_radians();
                }
            }
        }
    }
}

fn win_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut seq: ResMut<WinSequenceState>,
    mut fade: ResMut<FadeState>,
    music_q: Query<Entity, With<WinMusicAudio>>,
    mut ui_q: Query<&mut Visibility, With<WinRevealUi>>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        fade.start_transition(TransitionTarget::Mode(AppMode::Menu));
    } else if keys.just_pressed(KeyCode::KeyR) || keys.just_pressed(KeyCode::Space) {
        // Replay entire 3-spotlight -> reveal sequence from 0.0 s!
        for e in &music_q {
            commands.entity(e).despawn();
        }
        for mut v in &mut ui_q {
            *v = Visibility::Hidden;
        }
        seq.elapsed = 0.0;
        seq.stage = -1;
        seq.reveal_started = false;
    }
}

fn win_preview_capture(
    time: Res<Time>,
    mut commands: Commands,
    mut seq: ResMut<WinSequenceState>,
    mut exit: MessageWriter<AppExit>,
) {
    if !is_win_preview() {
        return;
    }
    seq.wall_time += time.delta_secs();
    // Hold Stage 0 spotlight until Vulkan PBR pipelines have finished compiling (~1.0 s)
    if !seq.preview_spot_saved {
        seq.elapsed = seq.elapsed.min(0.6);
        if seq.wall_time >= 1.1 {
            seq.preview_spot_saved = true;
            let _ = fs::remove_file("target/win-spot.png");
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk("target/win-spot.png"));
        }
        return;
    }
    // Once spotlight screenshot lands on disk, fast-forward to full reveal (`elapsed = 5.5 s`)
    if !seq.preview_reveal_saved
        && (std::path::Path::new("target/win-spot.png").exists() || seq.wall_time >= 2.2)
    {
        if seq.elapsed < 5.0 {
            seq.elapsed = 5.5;
            seq.preview_reveal_time = seq.wall_time;
        } else if seq.wall_time - seq.preview_reveal_time >= 0.55 {
            seq.preview_reveal_saved = true;
            let _ = fs::remove_file("target/win.png");
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk("target/win.png"));
        }
    }
    if seq.preview_reveal_saved
        && (std::path::Path::new("target/win.png").exists() || seq.wall_time >= 5.0)
    {
        exit.write(AppExit::Success);
    }
}

fn teardown_win_screen(mut commands: Commands, q: Query<Entity, With<WinEntity>>) {
    for e in &q {
        commands.entity(e).despawn();
    }
}
