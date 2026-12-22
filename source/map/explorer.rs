//! Universal Crab Game Map Explorer (`level2..level69`), Map Picker overlay (all 67 maps),
//! in-game Pause Menu, and Noclip HUD.

use crate::{
    AppMode,
    map::{
        grass::{
            CrabGrassMaterial, GrassLightingContext, MapGrassField, spawn_grass_fields,
            update_grass_player_position,
        },
        standard::{CrabStandardMaterial, CrabStandardUniform, StandardFallbackTextures},
    },
    settings::ui::{SettingsTab, SettingsUiState, close_settings, open_settings},
    sound::{MenuAudioHandles, UiSfxCooldown, play_btn_sfx, play_scroll_sfx},
    ui::{
        fade::{FadeState, TransitionTarget, UiFadeIn},
        hover::{HoverBgTint, HoverChildImageTint, HoverScale, HoverSfx},
        menu::{MenuFonts, render_sdf_text, unit},
    },
};
use avian3d::prelude::*;
use bevy::{
    asset::{RenderAssetUsages, embedded_asset},
    camera::visibility::NoFrustumCulling,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    input::mouse::MouseWheel,
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::PrimitiveTopology,
    pbr::{MaterialPipeline, MaterialPipelineKey},
    picking::{Pickable, events::PointerClick, hover::Hovered, pointer::PointerButton},
    prelude::*,
    render::{
        render_resource::{
            AsBindGroup, CompareFunction, Extent3d, Face, RenderPipelineDescriptor,
            SpecializedMeshPipelineError, TextureDimension, TextureFormat, TextureViewDescriptor,
            TextureViewDimension,
        },
        view::screenshot::{Screenshot, save_to_disk},
    },
    shader::ShaderRef,
    window::{CursorGrabMode, CursorOptions},
};
use fps_controller::{
    controller::{
        FpsCamera, FpsController, FpsLook, FpsSettings, FpsTuning, Ladder, Surface, Water,
        build_solid_trimesh, player_bundle,
    },
    settings::{GameSettings, ManagedGraphicsCamera, NoDynamicShadow},
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const BG_WINDOW: Color = Color::srgb(0.239, 0.239, 0.322);
const BG_ROW: Color = Color::srgba(0.08, 0.085, 0.135, 0.78);
const BG_BLUE: Color = Color::srgb(0.227, 0.278, 0.800);
const BG_GREEN: Color = Color::srgb(0.23, 0.68, 0.22);

#[derive(Deserialize, Clone, Debug)]
pub struct MapEntry {
    pub id: u32,
    pub name: String,
    pub category: String,
}

#[derive(Resource, Default)]
pub struct MapCatalog {
    pub entries: Vec<MapEntry>,
}

#[derive(Resource)]
pub struct ActiveMap {
    pub id: u32,
    pub name: String,
    pub category: String,
    pub spawn: Vec3,
    pub reload: bool,
}

impl Default for ActiveMap {
    fn default() -> Self {
        Self {
            id: 3, // Desert
            name: "Desert".into(),
            category: "RedLight".into(),
            spawn: Vec3::new(0.0, 5.0, 0.0),
            reload: false,
        }
    }
}

#[derive(Resource, Default)]
pub struct MapPickerState {
    pub open: bool,
    pub scroll_px: f32,
    pub dirty: bool,
}

#[derive(Resource, Default)]
pub struct PauseMenuState {
    pub open: bool,
    pub dirty: bool,
}

#[derive(Component, Clone)]
struct MapEntity;

/// Marker for dynamic molten lava ocean meshes (`CrabLiquidMaterial`) lifted by Floor is Lava mode.
#[derive(Component, Clone, Copy)]
pub struct MapLavaSurface;

/// Original Unity Gamma lighting baseline on each `CrabStandardMaterial` map batch so Lights Out
/// can dim and flicker the entire arena cleanly.
#[derive(Component, Clone, Copy)]
pub struct MapStandardBatch {
    pub base_ambient: Vec3,
    pub base_sun: Vec3,
}

#[derive(Component)]
struct MapUnderwaterOverlay;

#[derive(Component)]
struct MapAmbientParticle {
    kind: u8, // 0=wind, 1=snow, 2=dust, 3=smoke, 4=fire
    origin: Vec3,
    half_box: Vec3,
    vel: Vec3,
    phase: f32,
}

#[derive(Resource, Default)]
struct SkyboxCubeCache {
    handle: Option<Handle<Image>>,
}

#[derive(Resource, Default)]
struct MapBaseFog {
    fog: Option<DistanceFog>,
    std_color_mode: Vec4,
    std_params: Vec4,
    was_underwater: bool,
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
struct CrabSkyboxMaterial {
    #[texture(0, dimension = "cube")]
    #[sampler(1)]
    cube_tex: Handle<Image>,
    #[uniform(2)]
    tint_exposure: Vec4,
    #[uniform(3)]
    fog_color_int: Vec4,
    #[uniform(4)]
    params: Vec4,
    #[uniform(5)]
    extra: Vec4,
}

impl Material for CrabSkyboxMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://CBRW/map/skybox.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/map/skybox.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Opaque
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = Some(Face::Front);
        if let Some(ds) = descriptor.depth_stencil.as_mut() {
            ds.depth_write_enabled = Some(false);
            ds.depth_compare = Some(CompareFunction::GreaterEqual);
        }
        Ok(())
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
struct CrabLiquidMaterial {
    #[uniform(0)]
    deep_kind: Vec4,
    #[uniform(1)]
    shallow_mode: Vec4,
    #[uniform(2)]
    far_density: Vec4,
    #[uniform(3)]
    foam_start: Vec4,
    #[uniform(4)]
    fog_color_end: Vec4,
    #[uniform(5)]
    sun_dir: Vec4,
    alpha_blend: bool,
}

impl Material for CrabLiquidMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/map/liquid.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        if self.alpha_blend {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        }
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

#[derive(Component)]
struct MapPickerRoot;

#[derive(Component)]
struct MapPickerScrollContent;

#[derive(Component)]
struct PauseMenuRoot;

#[derive(Component)]
struct ExplorerHudText;

#[derive(Component, Clone, Copy)]
enum PickerAction {
    Close,
    SelectDorm,
    PlayRlgl(u32),
    SelectMap(u32),
}

#[derive(Component, Clone, Copy)]
enum PauseAction {
    Resume,
    OpenMaps,
    OpenSettings,
    ToggleNoclip,
    MainMenu,
    Exit,
}

#[derive(Deserialize)]
struct MapBatch {
    #[serde(default)]
    shader_kind: String,
    color: [f32; 4],
    glow: [f32; 3],
    #[serde(default)]
    deep_color: Option<[f32; 3]>,
    #[serde(default)]
    shallow_color: Option<[f32; 3]>,
    #[serde(default)]
    far_color: Option<[f32; 3]>,
    #[serde(default)]
    foam_color: Option<[f32; 3]>,
    #[serde(default = "default_true")]
    cast_shadows: bool,
    count: usize,
    gloss: f32,
    metallic: f32,
    bump: f32,
    #[serde(default = "default_true")]
    specular: bool,
    #[serde(default)]
    specular_workflow: bool,
    #[serde(default = "default_spec_color")]
    spec_color: [f32; 3],
    alpha_mode: String,
    texture: Option<(String, u32, u32)>,
    normal: Option<(String, u32, u32)>,
    #[serde(default)]
    occlusion: Option<(String, u32, u32)>,
}

fn default_true() -> bool {
    true
}

fn default_spec_color() -> [f32; 3] {
    [0.2209163, 0.2209163, 0.2209163]
}

fn default_reflection_intensity() -> f32 {
    0.15
}

#[derive(Deserialize)]
struct MapCollider {
    shape: String,
    kind: String,
    sensor: bool,
    #[serde(default)]
    pos: [f32; 3],
    #[serde(default)]
    rot: [f32; 4],
    #[serde(default)]
    size: [f32; 3],
    #[serde(default)]
    radius: f32,
    #[serde(default)]
    length: f32,
    #[serde(default)]
    dir: u32,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    count: usize,
}

#[derive(Deserialize)]
struct MapLight {
    #[serde(rename = "type")]
    kind: u32,
    pos: [f32; 3],
    dir: [f32; 3],
    color: [f32; 3],
    intensity: f32,
    range: f32,
    #[serde(default = "default_spot_angle")]
    spot_angle: f32,
    shadows: bool,
    #[serde(default = "default_one")]
    shadow_strength: f32,
}

fn default_spot_angle() -> f32 {
    30.0
}

fn default_one() -> f32 {
    1.0
}

#[derive(Deserialize)]
struct MapFog {
    color: [f32; 3],
    density: f32,
    mode: u32,
    start: f32,
    end: f32,
}

#[derive(Deserialize, Clone)]
struct MapSkybox {
    tint: [f32; 3],
    exposure: f32,
    rotation: f32,
    rotation_speed: f32,
    fog_intensity: f32,
    fog_height: f32,
    fog_smoothness: f32,
    fog_fill: f32,
}

impl Default for MapSkybox {
    fn default() -> Self {
        Self {
            tint: [0.378, 0.529, 0.594],
            exposure: 1.0,
            rotation: 0.0,
            rotation_speed: 0.2,
            fog_intensity: 0.0,
            fog_height: 0.492,
            fog_smoothness: 0.236,
            fog_fill: 0.0,
        }
    }
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
struct MapParticleSpec {
    kind: String,
    pos: [f32; 3],
    box_size: [f32; 3],
    rate: f32,
    lifetime: f32,
    speed: f32,
    size: f32,
    gravity: f32,
    color: [f32; 4],
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct MapScene {
    id: u32,
    name: String,
    category: String,
    spawn: [f32; 3],
    ambient: [f32; 3],
    #[serde(default = "default_one")]
    ambient_intensity: f32,
    #[serde(default = "default_reflection_intensity")]
    reflection_intensity: f32,
    sky: [f32; 3],
    #[serde(default)]
    skybox: MapSkybox,
    #[serde(default)]
    fog: Option<MapFog>,
    lights: Vec<MapLight>,
    #[serde(default)]
    particles: Vec<MapParticleSpec>,
    #[serde(default)]
    grass_fields: Vec<MapGrassField>,
    batches: Vec<MapBatch>,
    colliders: Vec<MapCollider>,
}

pub fn maps_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/maps")
}

pub fn ensure_catalog() -> io::Result<Vec<MapEntry>> {
    let dir = maps_dir();
    let cat_path = dir.join("catalog.json");
    if !cat_path.exists() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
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
            .arg(root.join("importers/import_map.py"))
            .arg("--list")
            .arg(crate::effect::game_data())
            .arg(&cat_path)
            .status()?;
        if !status.success() {
            return Err(io::Error::other("import_map.py --list failed"));
        }
    }
    let text = fs::read_to_string(&cat_path)?;
    serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn ensure_map_imported(level_id: u32) -> io::Result<PathBuf> {
    let root_maps = maps_dir();
    let dest = root_maps.join(format!("level{level_id}"));
    if dest.join("scene.json").exists()
        && dest.join("vertices.bin").exists()
        && dest.join("colliders.bin").exists()
    {
        return Ok(dest);
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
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
        .arg(root.join("importers/import_map.py"))
        .arg(crate::effect::game_data())
        .arg(level_id.to_string())
        .arg(&root_maps)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "import_map.py failed for level{level_id}"
        )));
    }
    Ok(dest)
}

pub fn open_map_picker(state: &mut MapPickerState) {
    state.open = true;
    state.scroll_px = 0.0;
    state.dirty = true;
}

pub fn close_map_picker(state: &mut MapPickerState) {
    state.open = false;
    state.dirty = true;
}

pub fn install(app: &mut App) -> io::Result<()> {
    let entries = ensure_catalog().unwrap_or_default();
    let mut initial = ActiveMap::default();
    if let Some(id) = cli_map_arg(&entries) {
        if let Some(e) = entries.iter().find(|m| m.id == id) {
            initial.id = e.id;
            initial.name = e.name.clone();
            initial.category = e.category.clone();
        }
    } else if crate::game::is_play_rlgl_arg() {
        if let Some(e) = entries.iter().find(|m| m.id == 4) {
            initial.id = e.id;
            initial.name = e.name.clone();
            initial.category = e.category.clone();
        }
    }

    embedded_asset!(app, "source", "skybox.wesl");
    embedded_asset!(app, "source", "liquid.wesl");
    embedded_asset!(app, "source", "grass.wesl");
    embedded_asset!(app, "source", "grass_prepass.wesl");
    embedded_asset!(app, "source", "standard.wesl");
    app.add_plugins((
        MaterialPlugin::<CrabSkyboxMaterial>::default(),
        MaterialPlugin::<CrabLiquidMaterial>::default(),
        MaterialPlugin::<CrabGrassMaterial>::default(),
        MaterialPlugin::<CrabStandardMaterial>::default(),
    ))
    .insert_resource(MapCatalog { entries })
    .insert_resource(initial)
    .init_resource::<MapPickerState>()
    .init_resource::<PauseMenuState>()
    .init_resource::<SkyboxCubeCache>()
    .init_resource::<StandardFallbackTextures>()
    .init_resource::<MapBaseFog>()
    .add_systems(OnEnter(AppMode::Map), spawn_active_map)
    .add_systems(OnExit(AppMode::Map), despawn_map)
    .add_systems(OnEnter(AppMode::Dorm), spawn_explorer_hud)
    .add_systems(OnExit(AppMode::Dorm), despawn_hud)
    .add_systems(
        Update,
        (
            sync_ui_open_flag,
            handle_ingame_hotkeys,
            reload_map_if_requested.run_if(in_state(AppMode::Map)),
            tick_map_ambient_particles.run_if(in_state(AppMode::Map)),
            tick_underwater_effect.run_if(in_state(AppMode::Map)),
            update_grass_player_position.run_if(in_state(AppMode::Map)),
            update_explorer_hud,
            handle_picker_scroll,
            handle_picker_clicks,
            rebuild_picker_ui,
            handle_pause_clicks,
            rebuild_pause_ui,
        ),
    );

    if std::env::args_os().any(|s| s == "--map-preview") {
        app.add_systems(Update, map_preview.run_if(in_state(AppMode::Map)));
    }
    Ok(())
}

pub fn has_cli_map_arg() -> bool {
    std::env::args().any(|a| a == "--map" || a == "--map-preview")
}

pub fn cli_map_arg(entries: &[MapEntry]) -> Option<u32> {
    let mut args = std::env::args();
    while let Some(a) = args.next() {
        if a == "--map" || a == "--map-preview" {
            let val = args.next()?;
            if let Ok(id) = val.parse::<u32>() {
                return Some(id);
            }
            let low = val.to_lowercase();
            if let Some(m) = entries.iter().find(|e| e.name.to_lowercase() == low) {
                return Some(m.id);
            }
            if let Some(m) = entries
                .iter()
                .find(|e| e.name.to_lowercase().contains(&low))
            {
                return Some(m.id);
            }
        }
    }
    None
}

fn is_preview_mode() -> bool {
    std::env::args_os().any(|s| {
        s == "--dorm-preview"
            || s == "--menu-preview"
            || s == "--map-preview"
            || s == "--settings-preview"
            || s == "--fx-preview"
            || s == "--rlgl-preview"
    })
}

fn sync_ui_open_flag(
    mode: Res<State<AppMode>>,
    settings_ui: Res<SettingsUiState>,
    picker: Res<MapPickerState>,
    pause: Res<PauseMenuState>,
    mut fps: ResMut<FpsSettings>,
) {
    let want = *mode.get() == AppMode::Menu || settings_ui.open || picker.open || pause.open;
    if fps.ui_open != want {
        fps.ui_open = want;
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_ingame_hotkeys(
    mode: Res<State<AppMode>>,
    keys: Res<ButtonInput<KeyCode>>,
    catalog: Res<MapCatalog>,
    active_map: Res<ActiveMap>,
    mut fade: ResMut<FadeState>,
    mut settings_ui: ResMut<SettingsUiState>,
    mut picker: ResMut<MapPickerState>,
    mut pause: ResMut<PauseMenuState>,
    mut players: Query<(&mut Position, &mut LinearVelocity, &mut FpsLook), With<FpsController>>,
) {
    if is_preview_mode() || *mode.get() == AppMode::Menu || *mode.get() == AppMode::TestLevel {
        return;
    }
    if settings_ui.listening_key.is_some() || fade.is_fading_out() {
        return;
    }

    if keys.just_pressed(KeyCode::Escape) {
        if settings_ui.open {
            close_settings(&mut settings_ui);
        } else if picker.open {
            close_map_picker(&mut picker);
        } else {
            pause.open = !pause.open;
            pause.dirty = true;
        }
        return;
    }

    if settings_ui.open || pause.open {
        return;
    }

    if keys.just_pressed(KeyCode::KeyM) {
        if picker.open {
            close_map_picker(&mut picker);
        } else {
            open_map_picker(&mut picker);
        }
        return;
    }

    if picker.open {
        return;
    }

    // [ and ] cycle through all 67 maps smoothly via FadeTransition (0.5 s out / 0.5 s in)
    let step = if keys.just_pressed(KeyCode::BracketRight) {
        Some(1_i32)
    } else if keys.just_pressed(KeyCode::BracketLeft) {
        Some(-1_i32)
    } else {
        None
    };
    if let Some(delta) = step {
        if !catalog.entries.is_empty() {
            let cur_idx = catalog
                .entries
                .iter()
                .position(|e| e.id == active_map.id)
                .unwrap_or(0) as i32;
            let next_idx = (cur_idx + delta).rem_euclid(catalog.entries.len() as i32) as usize;
            let next_entry = &catalog.entries[next_idx];
            fade.start_transition(TransitionTarget::LoadMap {
                id: next_entry.id,
                name: next_entry.name.clone(),
                category: next_entry.category.clone(),
            });
        }
    }

    // R respawns player at map spawn in AppMode::Map
    if *mode.get() == AppMode::Map && keys.just_pressed(KeyCode::KeyR) {
        for (mut pos, mut vel, mut look) in &mut players {
            pos.0 = active_map.spawn;
            vel.0 = Vec3::ZERO;
            look.pitch = 0.0;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn reload_map_if_requested(
    mut commands: Commands,
    mut active_map: ResMut<ActiveMap>,
    settings: Res<FpsSettings>,
    entities: Query<Entity, With<MapEntity>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut sky_mats: ResMut<Assets<CrabSkyboxMaterial>>,
    mut liq_mats: ResMut<Assets<CrabLiquidMaterial>>,
    mut grass_mats: ResMut<Assets<CrabGrassMaterial>>,
    mut std_mats: ResMut<Assets<CrabStandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut sky_cache: ResMut<SkyboxCubeCache>,
    mut fallbacks: ResMut<StandardFallbackTextures>,
    mut base_fog: ResMut<MapBaseFog>,
) {
    if !active_map.reload {
        return;
    }
    active_map.reload = false;
    for e in &entities {
        commands.entity(e).despawn();
    }
    load_map_into_world(
        &mut commands,
        &mut active_map,
        &settings,
        &mut meshes,
        &mut mats,
        &mut sky_mats,
        &mut liq_mats,
        &mut grass_mats,
        &mut std_mats,
        &mut images,
        &mut sky_cache,
        &mut fallbacks,
        &mut base_fog,
    );
}

#[allow(clippy::too_many_arguments)]
fn spawn_active_map(
    mut commands: Commands,
    mut active_map: ResMut<ActiveMap>,
    settings: Res<FpsSettings>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut sky_mats: ResMut<Assets<CrabSkyboxMaterial>>,
    mut liq_mats: ResMut<Assets<CrabLiquidMaterial>>,
    mut grass_mats: ResMut<Assets<CrabGrassMaterial>>,
    mut std_mats: ResMut<Assets<CrabStandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut sky_cache: ResMut<SkyboxCubeCache>,
    mut fallbacks: ResMut<StandardFallbackTextures>,
    mut base_fog: ResMut<MapBaseFog>,
) {
    active_map.reload = false;
    load_map_into_world(
        &mut commands,
        &mut active_map,
        &settings,
        &mut meshes,
        &mut mats,
        &mut sky_mats,
        &mut liq_mats,
        &mut grass_mats,
        &mut std_mats,
        &mut images,
        &mut sky_cache,
        &mut fallbacks,
        &mut base_fog,
    );
    spawn_explorer_hud(commands);
}

fn despawn_map(
    mut commands: Commands,
    entities: Query<Entity, With<MapEntity>>,
    huds: Query<Entity, With<ExplorerHudText>>,
) {
    for e in &entities {
        commands.entity(e).despawn();
    }
    for e in &huds {
        commands.entity(e).despawn();
    }
}

fn despawn_hud(mut commands: Commands, huds: Query<Entity, With<ExplorerHudText>>) {
    for e in &huds {
        commands.entity(e).despawn();
    }
}

fn spawn_explorer_hud(mut commands: Commands) {
    if is_preview_mode() {
        return;
    }
    commands.spawn((
        ExplorerHudText,
        Text::new(""),
        TextFont::from_font_size(15.0),
        TextColor(Color::srgb(0.95, 0.97, 1.0)),
        BackgroundColor(Color::srgba(0.05, 0.06, 0.11, 0.65)),
        Node {
            position_type: PositionType::Absolute,
            top: px(10.0),
            left: px(10.0),
            padding: UiRect::axes(px(10.0), px(6.0)),
            ..default()
        },
        GlobalZIndex(10),
    ));
}

fn update_explorer_hud(
    time: Res<Time>,
    mut accum: Local<f32>,
    mode: Res<State<AppMode>>,
    active_map: Res<ActiveMap>,
    match_state: Option<Res<crate::game::state::MatchState>>,
    player: Query<(&Position, &LinearVelocity, &FpsController)>,
    mut hud: Query<(&mut Text, &mut Visibility), With<ExplorerHudText>>,
) {
    let Ok((mut text, mut vis)) = hud.single_mut() else {
        return;
    };
    if match_state.as_ref().map(|m| m.is_active()).unwrap_or(false) {
        *vis = Visibility::Hidden;
        return;
    }
    *vis = Visibility::Visible;
    *accum += time.delta_secs();
    if *accum < 0.1 && !text.0.is_empty() && !active_map.is_changed() {
        return;
    }
    *accum = 0.0;
    let map_label = if *mode.get() == AppMode::Dorm {
        "Dorm (Winter Sandbox)".to_string()
    } else {
        format!(
            "level{} - {} [{}]",
            active_map.id, active_map.name, active_map.category
        )
    };
    if let Ok((pos, vel, c)) = player.single() {
        let nc = if c.noclip {
            format!("NOCLIP ON ({:.0} m/s, scroll=speed)", c.noclip_speed)
        } else {
            "Noclip OFF".into()
        };
        text.0 = format!(
            "{map_label}\nPos ({:.1}, {:.1}, {:.1}) | Speed {:.1} m/s | {nc}\n[F5] Play Round  [N] Noclip  [M] All 67 Maps  [[ / ]] Prev/Next  [R] Respawn  [Esc] Menu",
            pos.0.x,
            pos.0.y,
            pos.0.z,
            vel.0.length(),
        );
    }
}

fn load_map_texture(
    tex_root: &Path,
    tex_id: &str,
    w: u32,
    h: u32,
    linear: bool,
    cache: &mut HashMap<(String, bool), Handle<Image>>,
    images: &mut Assets<Image>,
) -> Option<Handle<Image>> {
    let key = (tex_id.to_string(), linear);
    if let Some(h) = cache.get(&key) {
        return Some(h.clone());
    }
    let data = fs::read(tex_root.join(format!("{tex_id}.rgba"))).ok()?;
    let mut img = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        if linear {
            TextureFormat::Rgba8Unorm
        } else {
            TextureFormat::Rgba8UnormSrgb
        },
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    let handle = images.add(img);
    cache.insert(key, handle.clone());
    Some(handle)
}

fn load_skybox_cube(
    cache: &mut SkyboxCubeCache,
    images: &mut Assets<Image>,
) -> Option<Handle<Image>> {
    if let Some(h) = &cache.handle {
        return Some(h.clone());
    }
    let root = maps_dir();
    let meta: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("skybox_polyverse.json")).ok()?).ok()?;
    let size = meta.get("size")?.as_u64()? as u32;
    let bytes = fs::read(root.join("skybox_polyverse.rgba")).ok()?;
    if bytes.len() < (size * size * 4 * 6) as usize {
        return None;
    }
    let mut img = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        address_mode_w: ImageAddressMode::ClampToEdge,
        ..ImageSamplerDescriptor::linear()
    });
    let h = images.add(img);
    cache.handle = Some(h.clone());
    Some(h)
}

/// Draw crisp Crab Game digital scoreboard digits (`00:00` cyan top + `02:00` white main) for `RoundTimer` screens.
fn build_round_timer_texture(images: &mut Assets<Image>) -> Handle<Image> {
    let (w, h) = (512usize, 256usize);
    let mut buf = vec![0u8; w * h * 4];
    for p in buf.chunks_exact_mut(4) {
        p[0] = 22;
        p[1] = 26;
        p[2] = 32;
        p[3] = 255;
    }
    let mut fill_rect = |x0: usize, y0: usize, rw: usize, rh: usize, rgb: [u8; 3]| {
        for y in y0..(y0 + rh).min(h) {
            for x in x0..(x0 + rw).min(w) {
                let i = (y * w + x) * 4;
                buf[i] = rgb[0];
                buf[i + 1] = rgb[1];
                buf[i + 2] = rgb[2];
            }
        }
    };
    let mut draw_digit =
        |ch: char, ox: usize, oy: usize, dw: usize, dh: usize, t: usize, rgb: [u8; 3]| {
            if ch == ':' {
                fill_rect(ox + dw / 3, oy + dh / 4, t, t, rgb);
                fill_rect(ox + dw / 3, oy + (dh * 3) / 4 - t, t, t, rgb);
                return;
            }
            // 7-segment bitmask: top, tr, br, bot, bl, tl, mid
            let mask: u8 = match ch {
                '0' => 0b0111111,
                '1' => 0b0000110,
                '2' => 0b1011011,
                '5' => 0b1101101,
                _ => 0b0111111,
            };
            let half = dh / 2;
            if mask & 1 != 0 {
                fill_rect(ox + t, oy, dw - 2 * t, t, rgb);
            }
            if mask & 2 != 0 {
                fill_rect(ox + dw - t, oy + t, t, half - t, rgb);
            }
            if mask & 4 != 0 {
                fill_rect(ox + dw - t, oy + half, t, half - t, rgb);
            }
            if mask & 8 != 0 {
                fill_rect(ox + t, oy + dh - t, dw - 2 * t, t, rgb);
            }
            if mask & 16 != 0 {
                fill_rect(ox, oy + half, t, half - t, rgb);
            }
            if mask & 32 != 0 {
                fill_rect(ox, oy + t, t, half - t, rgb);
            }
            if mask & 64 != 0 {
                fill_rect(ox + t, oy + half - t / 2, dw - 2 * t, t, rgb);
            }
        };
    // Cyan sub-timer `00:00` centered near top
    let cyan = [60, 200, 255];
    for (idx, ch) in "00:00".chars().enumerate() {
        draw_digit(ch, 176 + idx * 34, 42, 24, 38, 4, cyan);
    }
    // Bold white main timer `02:00` centered below
    let white = [245, 250, 255];
    for (idx, ch) in "02:00".chars().enumerate() {
        draw_digit(ch, 86 + idx * 72, 104, 52, 96, 9, white);
    }
    let img = Image::new(
        Extent3d {
            width: w as u32,
            height: h as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        buf,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    images.add(img)
}

fn cli_preview_cam() -> Option<(Vec3, f32, f32)> {
    let mut args = std::env::args();
    while let Some(a) = args.next() {
        if a == "--cam" {
            let s = args.next()?;
            let nums: Vec<f32> = s.split(',').filter_map(|p| p.trim().parse().ok()).collect();
            if nums.len() >= 5 {
                return Some((Vec3::new(nums[0], nums[1], nums[2]), nums[3], nums[4]));
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn load_map_into_world(
    commands: &mut Commands,
    active_map: &mut ActiveMap,
    settings: &FpsSettings,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    sky_mats: &mut Assets<CrabSkyboxMaterial>,
    liq_mats: &mut Assets<CrabLiquidMaterial>,
    grass_mats: &mut Assets<CrabGrassMaterial>,
    std_mats: &mut Assets<CrabStandardMaterial>,
    images: &mut Assets<Image>,
    sky_cache: &mut SkyboxCubeCache,
    fallbacks: &mut StandardFallbackTextures,
    base_fog: &mut MapBaseFog,
) {
    let dest = ensure_map_imported(active_map.id).expect("Failed to import map");
    let scene: MapScene =
        serde_json::from_str(&fs::read_to_string(dest.join("scene.json")).unwrap()).unwrap();
    let vbytes = fs::read(dest.join("vertices.bin")).unwrap();
    let cbytes = fs::read(dest.join("colliders.bin")).unwrap();

    active_map.name = scene.name.clone();
    active_map.category = scene.category.clone();
    active_map.spawn = Vec3::from_array(scene.spawn);

    let mut vfloats = vbytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let cfloats: Vec<f32> = cbytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();

    let tex_root = maps_dir().join("textures");
    let mut tex_cache = HashMap::new();
    let mut screen_tex: Option<Handle<Image>> = None;

    let dir_light_opt = scene.lights.iter().find(|l| l.kind == 1);
    let sun_dir = dir_light_opt
        .map(|l| Vec3::from_array(l.dir).normalize_or(Vec3::new(-0.3, -0.8, -0.5)))
        .unwrap_or(Vec3::new(-0.3, -0.8, -0.5));
    let sun_color_gamma = dir_light_opt
        .map(|l| {
            Vec3::new(
                l.color[0] * l.intensity,
                l.color[1] * l.intensity,
                l.color[2] * l.intensity,
            )
        })
        .unwrap_or(Vec3::ZERO);
    let sun_shadow_strength = dir_light_opt
        .map(|l| if l.shadows { l.shadow_strength } else { 0.0 })
        .unwrap_or(0.0);
    let has_dir_light_f = if dir_light_opt.is_some() { 1.0 } else { 0.0 };

    // Exact Unity `ShadeSH9` flat ambient: all 67 maps use `m_AmbientMode == 3` (Flat),
    // where Unity evaluates `m_AmbientSkyColor` directly and ignores `m_AmbientIntensity`
    // (`m_AmbientIntensity` only applies in `m_AmbientMode == 0` Skybox mode).
    let ambient_gamma = Vec3::new(scene.ambient[0], scene.ambient[1], scene.ambient[2]);

    // Pack up to 4 local Point/Spot lights for `CrabStandardMaterial` (all 67 maps have <= 2)
    let mut local_pos_range = [Vec4::ZERO; 4];
    let mut local_col_type = [Vec4::ZERO; 4];
    let mut local_dir_cos = [Vec4::ZERO; 4];
    let mut n_local = 0usize;
    for l in &scene.lights {
        if l.kind != 1 && n_local < 4 {
            let ldir = Vec3::from_array(l.dir).normalize_or(Vec3::NEG_Y);
            local_pos_range[n_local] = Vec4::new(l.pos[0], l.pos[1], l.pos[2], l.range.max(0.5));
            local_col_type[n_local] = Vec4::new(
                l.color[0] * l.intensity,
                l.color[1] * l.intensity,
                l.color[2] * l.intensity,
                l.kind as f32,
            );
            local_dir_cos[n_local] = Vec4::new(
                ldir.x,
                ldir.y,
                ldir.z,
                (l.spot_angle * 0.5).to_radians().cos(),
            );
            n_local += 1;
        }
    }

    let (fog_mode_f, fog_density, fog_start, fog_end, fog_lin) = if let Some(fog) = &scene.fog {
        let lin = Color::srgb(fog.color[0], fog.color[1], fog.color[2]).to_linear();
        (
            fog.mode as f32,
            fog.density.clamp(0.0002, 0.08),
            fog.start.max(0.0),
            fog.end.max(fog.start + 10.0),
            Vec3::new(lin.red, lin.green, lin.blue),
        )
    } else {
        let lin = Color::srgb(scene.sky[0], scene.sky[1], scene.sky[2]).to_linear();
        (
            0.0,
            0.0,
            0.0,
            300.0,
            Vec3::new(lin.red, lin.green, lin.blue),
        )
    };
    base_fog.std_color_mode = Vec4::new(fog_lin.x, fog_lin.y, fog_lin.z, fog_mode_f);
    base_fog.std_params = Vec4::new(fog_density, fog_start, fog_end, 0.0);

    let (white_srgb, flat_normal, white_linear, dummy_cube) = fallbacks.get_or_init(images);
    let sky_cube_handle = load_skybox_cube(sky_cache, images).unwrap_or(dummy_cube);

    // 1. Render meshes (1:1 Unity Gamma Standard/Specular + Stylized Liquid + Digital RoundTimer screens)
    for b in &scene.batches {
        if b.count == 0 {
            continue;
        }
        // On Stepping Stones (`level5` Glass Jump / `level45` Small Glass Jump), strip the flat
        // horizontal `GlassBreakable` bridge panels (`y < 10.35`) out of the static translucent
        // glass batch so `stepping_stones.rs` owns them as individually breakable/solid physics tiles.
        let strip_glass_bridge =
            (active_map.id == 5 || active_map.id == 45) && b.alpha_mode == "blend";
        let mut positions: Vec<[f32; 3]> = Vec::with_capacity(b.count);
        let mut normals: Vec<[f32; 3]> = Vec::with_capacity(b.count);
        let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(b.count);
        if strip_glass_bridge {
            for _ in 0..(b.count / 3) {
                let p0: [f32; 3] = std::array::from_fn(|_| vfloats.next().unwrap());
                let n0: [f32; 3] = std::array::from_fn(|_| vfloats.next().unwrap());
                let u0: [f32; 2] = std::array::from_fn(|_| vfloats.next().unwrap());
                let p1: [f32; 3] = std::array::from_fn(|_| vfloats.next().unwrap());
                let n1: [f32; 3] = std::array::from_fn(|_| vfloats.next().unwrap());
                let u1: [f32; 2] = std::array::from_fn(|_| vfloats.next().unwrap());
                let p2: [f32; 3] = std::array::from_fn(|_| vfloats.next().unwrap());
                let n2: [f32; 3] = std::array::from_fn(|_| vfloats.next().unwrap());
                let u2: [f32; 2] = std::array::from_fn(|_| vfloats.next().unwrap());
                if p0[1] < 10.35 && p1[1] < 10.35 && p2[1] < 10.35 {
                    continue;
                }
                positions.extend_from_slice(&[p0, p1, p2]);
                normals.extend_from_slice(&[n0, n1, n2]);
                uvs.extend_from_slice(&[u0, u1, u2]);
            }
            if positions.is_empty() {
                continue;
            }
        } else {
            for _ in 0..b.count {
                positions.push(std::array::from_fn(|_| vfloats.next().unwrap()));
                normals.push(std::array::from_fn(|_| vfloats.next().unwrap()));
                uvs.push(std::array::from_fn(|_| vfloats.next().unwrap()));
            }
        }
        let vert_count = positions.len() as u32;
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_indices(bevy::mesh::Indices::U32((0..vert_count).collect()));
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);

        if matches!(
            b.shader_kind.as_str(),
            "water" | "underwater" | "lava" | "milk"
        ) {
            let kind_f = match b.shader_kind.as_str() {
                "water" => 0.0,
                "underwater" => 1.0,
                "lava" => 2.0,
                _ => 3.0,
            };
            let to_lin = |c: [f32; 3]| {
                let l = Color::srgb(
                    c[0].clamp(0.0, 1.0),
                    c[1].clamp(0.0, 1.0),
                    c[2].clamp(0.0, 1.0),
                )
                .to_linear();
                Vec3::new(l.red, l.green, l.blue)
            };
            let deep = to_lin(b.deep_color.unwrap_or([b.color[0], b.color[1], b.color[2]]));
            let shallow = to_lin(
                b.shallow_color
                    .unwrap_or([b.color[0], b.color[1], b.color[2]]),
            );
            let far = to_lin(b.far_color.unwrap_or([b.color[0], b.color[1], b.color[2]]));
            let foam = to_lin(b.foam_color.unwrap_or([1.0, 1.0, 1.0]));
            let mat = liq_mats.add(CrabLiquidMaterial {
                deep_kind: Vec4::new(deep.x, deep.y, deep.z, kind_f),
                shallow_mode: Vec4::new(shallow.x, shallow.y, shallow.z, fog_mode_f),
                far_density: Vec4::new(far.x, far.y, far.z, fog_density),
                foam_start: Vec4::new(foam.x, foam.y, foam.z, fog_start),
                fog_color_end: Vec4::new(fog_lin.x, fog_lin.y, fog_lin.z, fog_end),
                sun_dir: Vec4::new(sun_dir.x, sun_dir.y, sun_dir.z, 0.0),
                alpha_blend: matches!(b.shader_kind.as_str(), "water" | "underwater"),
            });
            let mut le = commands.spawn((
                MapEntity,
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(mat),
                Transform::IDENTITY,
                NotShadowCaster,
                NotShadowReceiver,
            ));
            if b.shader_kind == "lava" {
                le.insert(MapLavaSurface);
            }
            continue;
        }

        if b.shader_kind == "screen" {
            let st = screen_tex
                .get_or_insert_with(|| build_round_timer_texture(images))
                .clone();
            let mat = mats.add(StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: Some(st.clone()),
                emissive: LinearRgba::rgb(0.65, 0.72, 0.80),
                emissive_texture: Some(st),
                perceptual_roughness: 0.9,
                ..default()
            });
            commands.spawn((MapEntity, Mesh3d(meshes.add(mesh)), MeshMaterial3d(mat)));
            continue;
        }

        let base_color_texture = b.texture.as_ref().and_then(|(id, w, h)| {
            load_map_texture(&tex_root, id, *w, *h, false, &mut tex_cache, images)
        });
        let normal_map_texture = b.normal.as_ref().and_then(|(id, w, h)| {
            let _ = mesh.generate_tangents();
            load_map_texture(&tex_root, id, *w, *h, true, &mut tex_cache, images)
        });
        let has_normal_f = if normal_map_texture.is_some() {
            1.0
        } else {
            0.0
        };
        let occlusion_texture = b.occlusion.as_ref().and_then(|(id, w, h)| {
            load_map_texture(&tex_root, id, *w, *h, true, &mut tex_cache, images)
        });

        let [r, g, bl, a] = b.color;
        let [er, eg, eb] = b.glow;
        let (alpha_mode, alpha_cut) = match b.alpha_mode.as_str() {
            "blend" => (AlphaMode::Blend, 0.0),
            "mask" => (AlphaMode::Mask(0.5), 0.5),
            _ => (AlphaMode::Opaque, 0.0),
        };
        let double_sided = alpha_mode != AlphaMode::Opaque || b.shader_kind == "grass";
        let sb = &scene.skybox;
        let mat = std_mats.add(CrabStandardMaterial {
            base_tex: base_color_texture.unwrap_or_else(|| white_srgb.clone()),
            norm_tex: normal_map_texture.unwrap_or_else(|| flat_normal.clone()),
            occ_tex: occlusion_texture.unwrap_or_else(|| white_linear.clone()),
            sky_cube: sky_cube_handle.clone(),
            uniform: CrabStandardUniform {
                base_color: Vec4::new(r, g, bl, a),
                emissive_alpha_cut: Vec4::new(er, eg, eb, alpha_cut),
                spec_workflow: Vec4::new(
                    b.spec_color[0],
                    b.spec_color[1],
                    b.spec_color[2],
                    if b.specular_workflow { 1.0 } else { 0.0 },
                ),
                surface: Vec4::new(
                    b.gloss,
                    b.metallic,
                    if b.specular { 1.0 } else { 0.0 },
                    has_normal_f,
                ),
                ambient_refl: Vec4::new(
                    ambient_gamma.x,
                    ambient_gamma.y,
                    ambient_gamma.z,
                    scene.reflection_intensity,
                ),
                sun_dir_shadow: Vec4::new(sun_dir.x, sun_dir.y, sun_dir.z, sun_shadow_strength),
                sun_color_gamma: Vec4::new(
                    sun_color_gamma.x,
                    sun_color_gamma.y,
                    sun_color_gamma.z,
                    has_dir_light_f,
                ),
                sky_tint_exp: Vec4::new(
                    2.0 * sb.tint[0],
                    2.0 * sb.tint[1],
                    2.0 * sb.tint[2],
                    sb.exposure,
                ),
                sky_rot_ssao: Vec4::new(
                    sb.rotation.to_radians(),
                    sb.rotation_speed,
                    0.37, // Exact `GamePP` (`sa0#1089`) AmbientOcclusion intensity
                    n_local as f32,
                ),
                fog_color_mode: base_fog.std_color_mode,
                fog_params: base_fog.std_params,
                local_pos_range,
                local_col_type,
                local_dir_cos,
            },
            alpha_mode,
            double_sided,
        });
        let _ = b.bump;
        let mut ent = commands.spawn((
            MapEntity,
            MapStandardBatch {
                base_ambient: ambient_gamma,
                base_sun: sun_color_gamma,
            },
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(mat),
        ));
        if !b.cast_shadows {
            ent.insert(NotShadowCaster);
        }
    }

    // 1b. Geometry Grass fields (`Custom/Grass Geometry Shader 3`: DesertGrass, GreenGrass)
    if !scene.grass_fields.is_empty() {
        let shadow_strength = dir_light_opt.map(|l| l.shadow_strength).unwrap_or(0.65);
        // Exact Unity `glstate_lightmodel_ambient` (`cb1[0]` in DXBC `Custom/Grass Geometry Shader 3`):
        // equals `m_AmbientSkyColor * 0.5` in Unity 2019.4 Gamma Flat mode (`m_AmbientMode == 3`).
        let grass_amb = ambient_gamma * 0.5;
        spawn_grass_fields(
            &dest,
            &scene.grass_fields,
            GrassLightingContext {
                sun_color_gamma: sun_color_gamma.to_array(),
                ambient_gamma: grass_amb.to_array(),
                shadow_strength,
                fog_mode: fog_mode_f,
                fog_density,
                fog_start,
                fog_end,
                fog_linear: fog_lin,
                initial_player_pos: Vec3::from_array(scene.spawn) - Vec3::Y * 0.6,
            },
            MapEntity,
            commands,
            meshes,
            grass_mats,
        );
    }

    // 2. Physics colliders
    for c in &scene.colliders {
        let mut e = commands.spawn((MapEntity, RigidBody::Static, Friction::ZERO));
        if c.sensor {
            e.insert(Sensor);
        }
        match c.kind.as_str() {
            "ice" => {
                e.insert(Surface::Ice);
            }
            "light_ice" => {
                e.insert(Surface::IceButNotThatIcy);
            }
            "water" => {
                e.insert(Water);
            }
            "ladder" => {
                e.insert(Ladder);
            }
            _ => {}
        }
        match c.shape.as_str() {
            "box" => {
                let q = Quat::from_array(c.rot).normalize();
                e.insert((
                    Collider::cuboid(
                        c.size[0].max(0.01),
                        c.size[1].max(0.01),
                        c.size[2].max(0.01),
                    ),
                    Transform::from_translation(Vec3::from_array(c.pos)).with_rotation(q),
                ));
            }
            "sphere" => {
                e.insert((
                    Collider::sphere(c.radius.max(0.02)),
                    Transform::from_translation(Vec3::from_array(c.pos)),
                ));
            }
            "capsule" => {
                let mut q = Quat::from_array(c.rot).normalize();
                if c.dir == 0 {
                    q *= Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
                } else if c.dir == 2 {
                    q *= Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
                }
                e.insert((
                    Collider::capsule(c.radius.max(0.05), c.length.max(0.01)),
                    Transform::from_translation(Vec3::from_array(c.pos)).with_rotation(q),
                ));
            }
            "mesh" => {
                if c.count >= 3 && (c.offset + c.count) * 3 <= cfloats.len() {
                    let mut verts = Vec::with_capacity(c.count);
                    for i in c.offset..c.offset + c.count {
                        verts.push(Vec3::new(
                            cfloats[i * 3],
                            cfloats[i * 3 + 1],
                            cfloats[i * 3 + 2],
                        ));
                    }
                    let indices: Vec<[u32; 3]> = (0..c.count as u32)
                        .collect::<Vec<_>>()
                        .chunks_exact(3)
                        .map(|t| [t[0], t[1], t[2]])
                        .collect();
                    if let Some(col) = build_solid_trimesh(verts, indices) {
                        e.insert(col);
                    }
                }
            }
            _ => {}
        }
    }

    // 3. Per-map Lighting calibrated to Unity Gamma Color Space (`m_ActiveColorSpace = 0`) vs Bevy Exposure::BLENDER
    // Note: map geometry uses `CrabStandardMaterial` / `CrabGrassMaterial` (which read Unity Gamma uniforms directly);
    // `GlobalAmbientLight` and `DirectionalLight.illuminance` light `StandardMaterial` entities (bots, players, doll, weapons).
    // - Ambient brightness = ambient_intensity * 1380 (~1104 @ 0.8): matches Unity Gamma `0.779 * 0.755 = 0.588` sRGB on `FacePSD` skin ([141,123,90])
    // - Directional shadow biases match Unity `level4` measured values (`bias = 0.05`, `normalBias = 0.40`) so grass blades cast & receive real shadows
    let [ar, ag, ab] = scene.ambient;
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(ar, ag, ab),
        brightness: (scene.ambient_intensity * 1_380.0).clamp(260.0, 1_800.0),
        ..default()
    });
    let mut has_dir = false;
    for l in &scene.lights {
        let [cr, cg, cb] = l.color;
        if l.kind == 1 {
            has_dir = true;
            let dir = Vec3::from_array(l.dir).normalize_or(Vec3::new(-0.3, -0.8, -0.5));
            let mut e = commands.spawn((
                MapEntity,
                DirectionalLight {
                    color: Color::srgb(cr, cg, cb),
                    illuminance: (l.intensity * 5_200.0).clamp(550.0, 9_500.0),
                    shadow_maps_enabled: l.shadows,
                    shadow_depth_bias: 0.04,
                    shadow_normal_bias: 0.40,
                    ..default()
                },
                Transform::from_translation(-dir * 40.0).looking_at(Vec3::ZERO, Vec3::Y),
            ));
            if !l.shadows {
                e.insert(NoDynamicShadow);
            }
        } else if l.kind == 2 {
            let mut e = commands.spawn((
                MapEntity,
                PointLight {
                    color: Color::srgb(cr, cg, cb),
                    intensity: (l.intensity * 210_000.0).clamp(25_000.0, 2_200_000.0),
                    range: l.range.max(10.0),
                    shadow_maps_enabled: l.shadows,
                    ..default()
                },
                Transform::from_translation(Vec3::from_array(l.pos)),
            ));
            if !l.shadows {
                e.insert(NoDynamicShadow);
            }
        } else if l.kind == 0 {
            let dir = Vec3::from_array(l.dir).normalize_or(Vec3::NEG_Y);
            let outer = (l.spot_angle * 0.5).to_radians().clamp(0.1, 1.3);
            let mut e = commands.spawn((
                MapEntity,
                SpotLight {
                    color: Color::srgb(cr, cg, cb),
                    intensity: (l.intensity * 280_000.0).clamp(30_000.0, 2_600_000.0),
                    range: l.range.max(12.0),
                    outer_angle: outer,
                    inner_angle: outer * 0.65,
                    shadow_maps_enabled: l.shadows,
                    ..default()
                },
                Transform::from_translation(Vec3::from_array(l.pos)).looking_to(dir, Vec3::Y),
            ));
            if !l.shadows {
                e.insert(NoDynamicShadow);
            }
        }
    }
    if !has_dir {
        commands.spawn((
            MapEntity,
            DirectionalLight {
                illuminance: 2_400.0,
                shadow_maps_enabled: true,
                ..default()
            },
            Transform::from_xyz(30.0, 50.0, 30.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
    }

    // 3b. Official Crab Game 3D Skybox Dome (`Polyverse Skies - Blue Sky` cubemap + rotating clouds + BOXOPHOBIC horizon fog)
    if let Some(cube_tex) = load_skybox_cube(sky_cache, images) {
        let sb = &scene.skybox;
        // Unity Gamma `2.0 * _TintColor` converted into linear multiplier for Bevy HDR skybox
        let tint_lin = Vec3::new(
            (2.0 * sb.tint[0]).max(0.0).powf(2.2),
            (2.0 * sb.tint[1]).max(0.0).powf(2.2),
            (2.0 * sb.tint[2]).max(0.0).powf(2.2),
        );
        let sky_mat = sky_mats.add(CrabSkyboxMaterial {
            cube_tex,
            tint_exposure: Vec4::new(tint_lin.x, tint_lin.y, tint_lin.z, sb.exposure),
            fog_color_int: Vec4::new(fog_lin.x, fog_lin.y, fog_lin.z, sb.fog_intensity),
            params: Vec4::new(
                sb.rotation.to_radians(),
                sb.rotation_speed,
                sb.fog_height,
                sb.fog_smoothness,
            ),
            extra: Vec4::new(sb.fog_fill, 0.0, 0.0, 0.0),
        });
        let dome = meshes.add(Sphere::new(1.0).mesh().ico(4).unwrap());
        commands.spawn((
            MapEntity,
            Mesh3d(dome),
            MeshMaterial3d(sky_mat),
            Transform::IDENTITY,
            NotShadowCaster,
            NotShadowReceiver,
            NoFrustumCulling,
        ));
    }

    // 3c. Per-map Ambient & Environmental Particles (`WindParticles`, `Snow`, `Dust`, `SmokeParticles`, `Fire`)
    if !scene.particles.is_empty() {
        let circle_tex = fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/loading/ui/Circle.png"),
        )
        .ok()
        .and_then(|bytes| {
            Image::from_buffer(
                &bytes,
                bevy::image::ImageType::Extension("png"),
                bevy::image::CompressedImageFormats::NONE,
                true,
                ImageSampler::Default,
                RenderAssetUsages::RENDER_WORLD,
            )
            .ok()
        })
        .map(|img| images.add(img));
        let streak_mesh = meshes.add(Rectangle::new(3.6, 0.14));
        let quad_mesh = meshes.add(Rectangle::new(1.0, 1.0));
        for spec in &scene.particles {
            let kind: u8 = match spec.kind.as_str() {
                "wind" => 0,
                "snow" => 1,
                "dust" => 2,
                "smoke" => 3,
                "fire" => 4,
                _ => continue,
            };
            let count = match kind {
                0 => 28,
                1 => 90,
                2 => 65,
                3 => 36,
                _ => 24,
            };
            let [pr, pg, pb, pa] = spec.color;
            let mat = mats.add(StandardMaterial {
                base_color: Color::srgba(
                    pr,
                    pg,
                    pb,
                    match kind {
                        0 => 0.85,
                        1 => 0.90,
                        2 => 0.72,
                        3 => 0.35,
                        _ => (pa * 0.92).max(0.75),
                    },
                ),
                base_color_texture: if kind == 0 { None } else { circle_tex.clone() },
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                cull_mode: None,
                ..default()
            });
            let origin = Vec3::from_array(spec.pos);
            let half_box = Vec3::new(
                (spec.box_size[0] * 0.5).clamp(12.0, 95.0),
                (spec.box_size[1] * 0.5).clamp(10.0, 55.0),
                (spec.box_size[2] * 0.5).clamp(12.0, 95.0),
            );
            let mesh_h = if kind == 0 {
                streak_mesh.clone()
            } else {
                quad_mesh.clone()
            };
            for _ in 0..count {
                let off = Vec3::new(
                    (fastrand::f32() * 2.0 - 1.0) * half_box.x,
                    (fastrand::f32() * 2.0 - 1.0) * half_box.y,
                    (fastrand::f32() * 2.0 - 1.0) * half_box.z,
                );
                let vel = match kind {
                    0 => Vec3::new(
                        26.0 + fastrand::f32() * 16.0,
                        0.0,
                        6.0 + fastrand::f32() * 6.0,
                    ),
                    1 => Vec3::new(
                        (fastrand::f32() - 0.5) * 1.6,
                        -(3.2 + fastrand::f32() * 2.4),
                        (fastrand::f32() - 0.5) * 1.6,
                    ),
                    2 => Vec3::new(
                        16.0 + fastrand::f32() * 12.0,
                        (fastrand::f32() - 0.5) * 2.0,
                        5.0 + fastrand::f32() * 5.0,
                    ),
                    3 => Vec3::new(
                        (fastrand::f32() - 0.5) * 3.0,
                        3.5 + fastrand::f32() * 3.5,
                        (fastrand::f32() - 0.5) * 3.0,
                    ),
                    _ => Vec3::new(
                        (fastrand::f32() - 0.5) * 0.9,
                        2.5 + fastrand::f32() * 2.5,
                        (fastrand::f32() - 0.5) * 0.9,
                    ),
                };
                let scale = match kind {
                    0 => Vec3::new(
                        0.7 + fastrand::f32() * 1.1,
                        0.7 + fastrand::f32() * 0.7,
                        1.0,
                    ),
                    1 => Vec3::splat(
                        (spec.size * 0.45).clamp(0.14, 0.38) * (0.7 + fastrand::f32() * 0.6),
                    ),
                    2 => Vec3::splat((spec.size * 0.32).clamp(0.12, 0.35)),
                    3 => Vec3::splat((spec.size * 1.8).clamp(0.8, 2.6)),
                    _ => Vec3::splat((spec.size * 1.6).clamp(0.14, 0.42)),
                };
                commands.spawn((
                    MapEntity,
                    MapAmbientParticle {
                        kind,
                        origin,
                        half_box,
                        vel,
                        phase: fastrand::f32() * std::f32::consts::TAU,
                    },
                    Mesh3d(mesh_h.clone()),
                    MeshMaterial3d(mat.clone()),
                    NotShadowCaster,
                    NotShadowReceiver,
                    Transform::from_translation(origin + off).with_scale(scale),
                ));
            }
        }
    }

    // 4. Player + FPS Camera with ManagedGraphicsCamera + per-map DistanceFog + Underwater Overlay
    let [sr, sg, sb] = scene.sky;
    let player = commands
        .spawn((
            MapEntity,
            player_bundle(FpsTuning::default(), active_map.spawn),
        ))
        .id();
    let preview_override = cli_preview_cam();
    let cam_tf = if let Some((p, yaw, pitch)) = preview_override {
        Transform::from_translation(p).with_rotation(
            Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(pitch.to_radians()),
        )
    } else {
        Transform::from_translation(active_map.spawn)
    };
    let mut cam = commands.spawn((
        MapEntity,
        Camera3d::default(),
        bevy::core_pipeline::tonemapping::Tonemapping::Linear,
        Camera {
            clear_color: ClearColorConfig::Custom(Color::srgb(sr, sg, sb)),
            ..default()
        },
        Projection::from(PerspectiveProjection {
            fov: settings.fov.to_radians(),
            near: settings.near_clip,
            far: 1500.0,
            ..default()
        }),
        cam_tf,
        ManagedGraphicsCamera {
            bloom_intensity: 0.16,
            apply_fov: true,
            allow_ao: true,
        },
        Msaa::Off,
    ));
    if preview_override.is_none() {
        cam.insert(FpsCamera::new(player));
    }
    let map_fog = scene.fog.as_ref().map(|fog| {
        let [fr, fg, fb] = fog.color;
        let falloff = match fog.mode {
            1 => FogFalloff::Linear {
                start: fog.start.max(0.0),
                end: fog.end.max(fog.start + 10.0),
            },
            2 => FogFalloff::Exponential {
                density: fog.density.clamp(0.0002, 0.08),
            },
            _ => FogFalloff::ExponentialSquared {
                density: fog.density.clamp(0.0002, 0.08),
            },
        };
        DistanceFog {
            color: Color::srgb(fr, fg, fb),
            falloff,
            ..default()
        }
    });
    if let Some(df) = &map_fog {
        cam.insert(df.clone());
    }
    base_fog.fog = map_fog;
    base_fog.was_underwater = false;

    // Subtle full-screen underwater turquoise tint (hidden until submerged)
    commands.spawn((
        MapEntity,
        MapUnderwaterOverlay,
        Pickable::IGNORE,
        Visibility::Hidden,
        GlobalZIndex(2),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        BackgroundColor(Color::srgba(0.04, 0.42, 0.65, 0.34)),
    ));
}

fn tick_map_ambient_particles(
    time: Res<Time>,
    cam_q: Query<&GlobalTransform, With<Camera3d>>,
    mut particles: Query<(&MapAmbientParticle, &mut Transform)>,
) {
    let dt = time.delta_secs().clamp(0.0, 0.05);
    let t = time.elapsed_secs();
    let cam_rot = cam_q
        .iter()
        .next()
        .map(|g| g.to_scale_rotation_translation().1)
        .unwrap_or(Quat::IDENTITY);
    for (p, mut tf) in &mut particles {
        tf.translation += p.vel * dt;
        if p.kind == 1 {
            tf.translation.x += (t * 1.4 + p.phase).sin() * 0.45 * dt;
        }
        let d = tf.translation - p.origin;
        if d.x > p.half_box.x {
            tf.translation.x -= p.half_box.x * 2.0;
        } else if d.x < -p.half_box.x {
            tf.translation.x += p.half_box.x * 2.0;
        }
        if d.y > p.half_box.y {
            tf.translation.y -= p.half_box.y * 2.0;
        } else if d.y < -p.half_box.y {
            tf.translation.y += p.half_box.y * 2.0;
        }
        if d.z > p.half_box.z {
            tf.translation.z -= p.half_box.z * 2.0;
        } else if d.z < -p.half_box.z {
            tf.translation.z += p.half_box.z * 2.0;
        }
        if p.kind == 0 {
            // Wind streak aligned horizontally along velocity and pitched to face camera softly
            let dir = p.vel.normalize_or(Vec3::X);
            tf.rotation = Quat::from_rotation_arc(Vec3::X, dir);
        } else {
            tf.rotation = cam_rot;
        }
    }
}

fn tick_underwater_effect(
    mut commands: Commands,
    mut base_fog: ResMut<MapBaseFog>,
    player: Query<&FpsController>,
    cams: Query<Entity, With<Camera3d>>,
    mut overlay: Query<&mut Visibility, With<MapUnderwaterOverlay>>,
    mut std_mats: ResMut<Assets<CrabStandardMaterial>>,
) {
    let underwater = player.iter().next().is_some_and(|c| c.underwater);
    if underwater == base_fog.was_underwater {
        return;
    }
    base_fog.was_underwater = underwater;
    for mut v in &mut overlay {
        *v = if underwater {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    let uw_lin = Color::srgb(0.04, 0.45, 0.72).to_linear();
    let (cm, fp) = if underwater {
        (
            Vec4::new(uw_lin.red, uw_lin.green, uw_lin.blue, 2.0),
            Vec4::new(0.055, 0.0, 300.0, 0.0),
        )
    } else {
        (base_fog.std_color_mode, base_fog.std_params)
    };
    for (_, mat) in std_mats.iter_mut() {
        mat.uniform.fog_color_mode = cm;
        mat.uniform.fog_params = fp;
    }
    for cam_e in &cams {
        if underwater {
            commands.entity(cam_e).insert(DistanceFog {
                color: Color::srgb(0.04, 0.45, 0.72),
                falloff: FogFalloff::Exponential { density: 0.055 },
                ..default()
            });
        } else if let Some(ref df) = base_fog.fog {
            commands.entity(cam_e).insert(df.clone());
        } else {
            commands.entity(cam_e).remove::<DistanceFog>();
        }
    }
}

fn handle_picker_scroll(
    mut commands: Commands,
    time: Res<Time>,
    mut wheel: MessageReader<MouseWheel>,
    mut state: ResMut<MapPickerState>,
    catalog: Res<MapCatalog>,
    settings: Res<GameSettings>,
    sfx: Option<Res<MenuAudioHandles>>,
    mut cooldown: ResMut<UiSfxCooldown>,
    mut content: Query<&mut Node, With<MapPickerScrollContent>>,
) {
    if !state.open {
        wheel.clear();
        return;
    }
    let dy: f32 = wheel.read().map(|e| e.y).sum();
    if dy != 0.0 {
        let total_items = catalog.entries.len() + 1;
        let total_rows = total_items.div_ceil(2);
        let content_h = (total_rows as f32) * 52.0;
        let max_scroll = (content_h - 680.0).max(0.0);
        let next = (state.scroll_px - dy * 64.0).clamp(0.0, max_scroll);
        if (next - state.scroll_px).abs() > 0.5 {
            state.scroll_px = next;
            // Mutate scroll offset in-place so buttons keep smooth hover state & zero stutter.
            for mut node in &mut content {
                node.top = unit(-state.scroll_px);
            }
            if let Some(ref sfx) = sfx {
                play_scroll_sfx(
                    &mut commands,
                    sfx,
                    &mut cooldown,
                    time.elapsed_secs_f64(),
                    settings.master_volume(),
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_picker_clicks(
    mut commands: Commands,
    mut clicks: MessageReader<PointerClick>,
    catalog: Res<MapCatalog>,
    settings: Res<GameSettings>,
    sfx: Option<Res<MenuAudioHandles>>,
    mut state: ResMut<MapPickerState>,
    mut pause: ResMut<PauseMenuState>,
    mut fade: ResMut<FadeState>,
    mut loading_req: ResMut<crate::ui::loading::LoadingRequest>,
    mut match_state: Option<ResMut<crate::game::state::MatchState>>,
    actions: Query<&PickerAction>,
    parents: Query<&ChildOf>,
) {
    if !state.open || fade.is_fading_out() {
        return;
    }
    for click in clicks.read() {
        if click.button != PointerButton::Primary {
            continue;
        }
        let mut cursor = click.entity;
        let mut found = None;
        for _ in 0..4 {
            if let Ok(a) = actions.get(cursor) {
                found = Some(*a);
                break;
            }
            if let Ok(parent) = parents.get(cursor) {
                cursor = parent.parent();
            } else {
                break;
            }
        }
        let Some(act) = found else {
            continue;
        };
        if let Some(ref sfx) = sfx {
            play_btn_sfx(&mut commands, sfx, settings.master_volume());
        }
        match act {
            PickerAction::Close => close_map_picker(&mut state),
            PickerAction::SelectDorm => {
                close_map_picker(&mut state);
                pause.open = false;
                pause.dirty = true;
                *loading_req = crate::ui::loading::LoadingRequest {
                    map_name: "Waiting room".into(),
                    mode_name: "Waiting Room".into(),
                    destination: crate::ui::loading::LoadingDestination::Dorm,
                    duration_secs: 1.25,
                    preview_frozen_pct: None,
                };
                fade.start_transition(TransitionTarget::Mode(AppMode::Loading));
            }
            PickerAction::PlayRlgl(id) => {
                let (name, category) = catalog
                    .entries
                    .iter()
                    .find(|m| m.id == id)
                    .map(|e| (e.name.clone(), e.category.clone()))
                    .unwrap_or_else(|| ("Plains".into(), "RedLight".into()));
                close_map_picker(&mut state);
                pause.open = false;
                pause.dirty = true;
                if let Some(ref mut ms) = match_state {
                    ms.pending_auto_start = true;
                }
                *loading_req = crate::ui::loading::LoadingRequest {
                    map_name: name.clone(),
                    mode_name: "Red Light Green Light".into(),
                    destination: crate::ui::loading::LoadingDestination::Map { id, name, category },
                    duration_secs: 1.25,
                    preview_frozen_pct: None,
                };
                fade.start_transition(TransitionTarget::Mode(AppMode::Loading));
            }
            PickerAction::SelectMap(id) => {
                let (name, category) = catalog
                    .entries
                    .iter()
                    .find(|m| m.id == id)
                    .map(|e| (e.name.clone(), e.category.clone()))
                    .unwrap_or_else(|| (format!("Map {id}"), "Unknown".into()));
                close_map_picker(&mut state);
                pause.open = false;
                pause.dirty = true;
                *loading_req = crate::ui::loading::LoadingRequest {
                    map_name: name.clone(),
                    mode_name: String::new(),
                    destination: crate::ui::loading::LoadingDestination::Map { id, name, category },
                    duration_secs: 1.25,
                    preview_frozen_pct: None,
                };
                fade.start_transition(TransitionTarget::Mode(AppMode::Loading));
            }
        }
    }
}

fn rebuild_picker_ui(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<MapPickerState>,
    catalog: Res<MapCatalog>,
    fonts: Option<Res<MenuFonts>>,
    mut cooldown: ResMut<UiSfxCooldown>,
    mut images: ResMut<Assets<Image>>,
    roots: Query<Entity, With<MapPickerRoot>>,
) {
    if !state.dirty {
        return;
    }
    state.dirty = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
    if !state.open {
        return;
    }
    let Some(fonts) = fonts else {
        return;
    };
    cooldown.suppress_briefly(time.elapsed_secs_f64());

    let title = format!(
        "Explore All {} Crab Game Maps (Scroll to browse)",
        catalog.entries.len()
    );
    let (ti, tw, th) = render_sdf_text(
        &title,
        &fonts.bold,
        &fonts.bold_atlas,
        28.0,
        [255, 255, 255],
        false,
        &mut images,
    );
    let (xi, xw, xh) = render_sdf_text(
        "X",
        &fonts.bold,
        &fonts.bold_atlas,
        24.0,
        [20, 12, 12],
        false,
        &mut images,
    );
    let scroll_px = state.scroll_px;

    commands
        .spawn((
            MapPickerRoot,
            Hovered::default(),
            UiFadeIn::backdrop(0.45),
            GlobalZIndex(35),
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
                        width: unit(960.0),
                        height: unit(800.0),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::all(unit(18.0)),
                        row_gap: unit(12.0),
                        ..default()
                    },
                    BackgroundColor(BG_WINDOW),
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
                            ImageNode::new(ti),
                        ));
                        hdr.spawn((
                            Hovered::default(),
                            PickerAction::Close,
                            HoverBgTint::auto(Color::srgb(0.88, 0.08, 0.08)),
                            HoverSfx::default(),
                            Node {
                                width: unit(36.0),
                                height: unit(36.0),
                                align_items: AlignItems::Center,
                                justify_content: JustifyContent::Center,
                                border_radius: BorderRadius::all(Val::Percent(50.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.88, 0.08, 0.08)),
                        ))
                        .with_children(|b| {
                            b.spawn((
                                Pickable::IGNORE,
                                Node {
                                    width: unit(xw),
                                    height: unit(xh),
                                    ..default()
                                },
                                ImageNode::new(xi),
                            ));
                        });
                    });

                    // Scrollable 2-column grid of all 67 maps + Winter Dorm Sandbox
                    win.spawn(Node {
                        width: percent(100),
                        min_width: px(0.0),
                        min_height: px(0.0),
                        flex_grow: 1.0,
                        flex_shrink: 1.0,
                        align_items: AlignItems::FlexStart,
                        overflow: Overflow::clip(),
                        ..default()
                    })
                    .with_children(|clip| {
                        clip.spawn((
                            MapPickerScrollContent,
                            Node {
                                width: percent(100),
                                flex_direction: FlexDirection::Row,
                                flex_wrap: FlexWrap::Wrap,
                                column_gap: unit(10.0),
                                row_gap: unit(8.0),
                                top: unit(-scroll_px),
                                ..default()
                            },
                        ))
                        .with_children(|grid| {
                            // Featured Playable Red Light, Green Light quick-launch buttons
                            for (rl_id, rl_label) in [
                                (4u32, "PLAY: Red Light Green Light (Plains)"),
                                (3u32, "PLAY: Red Light Green Light (Desert)"),
                            ] {
                                let (ri, rw, rh) = render_sdf_text(
                                    rl_label,
                                    &fonts.bold,
                                    &fonts.bold_atlas,
                                    20.0,
                                    [255, 255, 255],
                                    false,
                                    &mut images,
                                );
                                let bg = Color::srgb(0.84, 0.20, 0.20);
                                grid.spawn((
                                    Hovered::default(),
                                    PickerAction::PlayRlgl(rl_id),
                                    HoverBgTint::auto(bg),
                                    HoverSfx::default(),
                                    Node {
                                        width: unit(445.0),
                                        height: unit(44.0),
                                        padding: UiRect::horizontal(unit(14.0)),
                                        align_items: AlignItems::Center,
                                        ..default()
                                    },
                                    BackgroundColor(bg),
                                ))
                                .with_children(|b| {
                                    b.spawn((
                                        Pickable::IGNORE,
                                        Node {
                                            width: unit(rw),
                                            height: unit(rh),
                                            ..default()
                                        },
                                        ImageNode::new(ri),
                                    ));
                                });
                            }

                            // Dedicated Winter Dorm Sandbox button first
                            let (di, dw, dh) = render_sdf_text(
                                "Winter Dorm (Full Sandbox)",
                                &fonts.bold,
                                &fonts.bold_atlas,
                                20.0,
                                [255, 255, 255],
                                false,
                                &mut images,
                            );
                            grid.spawn((
                                Hovered::default(),
                                PickerAction::SelectDorm,
                                HoverBgTint::auto(BG_GREEN),
                                HoverSfx::default(),
                                Node {
                                    width: unit(445.0),
                                    height: unit(44.0),
                                    padding: UiRect::horizontal(unit(14.0)),
                                    align_items: AlignItems::Center,
                                    ..default()
                                },
                                BackgroundColor(BG_GREEN),
                            ))
                            .with_children(|b| {
                                b.spawn((
                                    Pickable::IGNORE,
                                    Node {
                                        width: unit(dw),
                                        height: unit(dh),
                                        ..default()
                                    },
                                    ImageNode::new(di),
                                ));
                            });

                            for entry in &catalog.entries {
                                let label =
                                    format!("#{:02} {} [{}]", entry.id, entry.name, entry.category);
                                let (li, lw, lh) = render_sdf_text(
                                    &label,
                                    &fonts.bold,
                                    &fonts.bold_atlas,
                                    19.0,
                                    [240, 244, 255],
                                    false,
                                    &mut images,
                                );
                                grid.spawn((
                                    Hovered::default(),
                                    PickerAction::SelectMap(entry.id),
                                    HoverBgTint::auto(BG_ROW),
                                    HoverSfx::default(),
                                    Node {
                                        width: unit(445.0),
                                        height: unit(44.0),
                                        padding: UiRect::horizontal(unit(14.0)),
                                        align_items: AlignItems::Center,
                                        ..default()
                                    },
                                    BackgroundColor(BG_ROW),
                                ))
                                .with_children(|b| {
                                    b.spawn((
                                        Pickable::IGNORE,
                                        Node {
                                            width: unit(lw),
                                            height: unit(lh),
                                            ..default()
                                        },
                                        ImageNode::new(li),
                                    ));
                                });
                            }
                        });
                    });
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn handle_pause_clicks(
    mut commands: Commands,
    mut clicks: MessageReader<PointerClick>,
    settings: Res<GameSettings>,
    sfx: Option<Res<MenuAudioHandles>>,
    mut pause: ResMut<PauseMenuState>,
    mut picker: ResMut<MapPickerState>,
    mut settings_ui: ResMut<SettingsUiState>,
    mut fade: ResMut<FadeState>,
    mut exit: MessageWriter<AppExit>,
    mut cursor: Query<&mut CursorOptions>,
    mut players: Query<(Entity, &mut FpsController, &mut LinearVelocity)>,
    actions: Query<&PauseAction>,
    parents: Query<&ChildOf>,
) {
    if !pause.open || fade.is_fading_out() {
        return;
    }
    for click in clicks.read() {
        if click.button != PointerButton::Primary {
            continue;
        }
        let mut cursor_e = click.entity;
        let mut found = None;
        for _ in 0..4 {
            if let Ok(a) = actions.get(cursor_e) {
                found = Some(*a);
                break;
            }
            if let Ok(parent) = parents.get(cursor_e) {
                cursor_e = parent.parent();
            } else {
                break;
            }
        }
        let Some(act) = found else {
            continue;
        };
        if let Some(ref sfx) = sfx {
            play_btn_sfx(&mut commands, sfx, settings.master_volume());
        }
        match act {
            PauseAction::Resume => {
                pause.open = false;
                pause.dirty = true;
                if let Ok(mut cur) = cursor.single_mut() {
                    cur.visible = false;
                    cur.grab_mode = CursorGrabMode::Locked;
                }
            }
            PauseAction::OpenMaps => {
                pause.open = false;
                pause.dirty = true;
                open_map_picker(&mut picker);
            }
            PauseAction::OpenSettings => {
                pause.open = false;
                pause.dirty = true;
                open_settings(&mut settings_ui, SettingsTab::Gameplay);
            }
            PauseAction::ToggleNoclip => {
                for (entity, mut c, mut vel) in &mut players {
                    c.noclip = !c.noclip;
                    vel.0 = Vec3::ZERO;
                    if c.noclip {
                        commands.entity(entity).insert(Sensor);
                    } else {
                        commands.entity(entity).remove::<Sensor>();
                    }
                }
                pause.open = false;
                pause.dirty = true;
            }
            PauseAction::MainMenu => {
                pause.open = false;
                pause.dirty = true;
                fade.start_transition(TransitionTarget::Mode(AppMode::Menu));
            }
            PauseAction::Exit => {
                exit.write(AppExit::Success);
            }
        }
    }
}

fn rebuild_pause_ui(
    mut commands: Commands,
    time: Res<Time>,
    mut pause: ResMut<PauseMenuState>,
    fonts: Option<Res<MenuFonts>>,
    mut cooldown: ResMut<UiSfxCooldown>,
    mut images: ResMut<Assets<Image>>,
    roots: Query<Entity, With<PauseMenuRoot>>,
) {
    if !pause.dirty {
        return;
    }
    pause.dirty = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
    if !pause.open {
        return;
    }
    let Some(fonts) = fonts else {
        return;
    };
    cooldown.suppress_briefly(time.elapsed_secs_f64());

    let (ti, tw, th) = render_sdf_text(
        "Paused",
        &fonts.bold,
        &fonts.bold_atlas,
        36.0,
        [255, 255, 255],
        false,
        &mut images,
    );

    commands
        .spawn((
            PauseMenuRoot,
            Hovered::default(),
            UiFadeIn::backdrop(0.45),
            GlobalZIndex(30),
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
                        width: unit(380.0),
                        padding: UiRect::all(unit(24.0)),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: unit(12.0),
                        ..default()
                    },
                    BackgroundColor(BG_WINDOW),
                ))
                .with_children(|win| {
                    win.spawn((
                        Node {
                            width: unit(tw),
                            height: unit(th),
                            margin: UiRect::bottom(unit(8.0)),
                            ..default()
                        },
                        ImageNode::new(ti),
                    ));
                    for (label, act, bg) in [
                        ("Resume", PauseAction::Resume, BG_BLUE),
                        ("Explore Maps (67)", PauseAction::OpenMaps, BG_GREEN),
                        ("Settings", PauseAction::OpenSettings, BG_ROW),
                        ("Toggle Noclip (N)", PauseAction::ToggleNoclip, BG_ROW),
                        ("Main Menu", PauseAction::MainMenu, BG_ROW),
                        ("Exit", PauseAction::Exit, Color::srgb(0.75, 0.14, 0.14)),
                    ] {
                        let (bi, bw, bh) = render_sdf_text(
                            label,
                            &fonts.bold,
                            &fonts.bold_atlas,
                            24.0,
                            [255, 255, 255],
                            false,
                            &mut images,
                        );
                        win.spawn((
                            Hovered::default(),
                            act,
                            HoverBgTint::auto(bg),
                            HoverChildImageTint::menu_text(),
                            HoverScale::with_offset(0.03),
                            HoverSfx::default(),
                            Node {
                                width: percent(100),
                                height: unit(48.0),
                                align_items: AlignItems::Center,
                                justify_content: JustifyContent::Center,
                                ..default()
                            },
                            BackgroundColor(bg),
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
                                ImageNode::new(bi),
                            ));
                        });
                    }
                });
        });
}

fn cli_preview_out(id: u32) -> String {
    let mut args = std::env::args();
    while let Some(a) = args.next() {
        if a == "--out" {
            if let Some(p) = args.next() {
                return p;
            }
        }
    }
    format!("target/map-{id}.png")
}

fn map_preview(
    mut stage: Local<u8>,
    mut timer: Local<f32>,
    time: Res<Time>,
    active_map: Res<ActiveMap>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    *timer += time.delta_secs();
    let out = cli_preview_out(active_map.id);
    match *stage {
        0 if *timer >= 2.5 => {
            let _ = fs::remove_file(&out);
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(out.clone()));
            *stage = 1;
            *timer = 0.0;
        }
        1 if Path::new(&out).exists() || *timer >= 5.0 => {
            println!("Map preview written to {out}");
            exit.write(AppExit::Success);
        }
        _ => {}
    }
}
