//! Universal Crab Game Map Explorer (`level2..level69`), Map Picker overlay (all 67 maps),
//! in-game Pause Menu, and Noclip HUD.

use super::{
    import::{MapEntry, ensure_catalog},
    scene::{self, LoadedMap, MapAssets},
    sky_preview, viewpoint,
};
use crate::{
    AppMode,
    effect::picture::{self, Lens},
    lobby::{demo, is_online, kit::NeedsKeys},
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
    input::mouse::MouseWheel,
    picking::{Pickable, events::PointerClick, hover::Hovered, pointer::PointerButton},
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
    window::{CursorGrabMode, CursorOptions},
};
use fps_controller::{
    controller::{FpsCamera, FpsController, FpsLook, FpsSettings, FpsTuning, player_bundle},
    net::tables::MODES,
    online::level::{ModeAlone, OfMap},
    settings::{GameSettings, ManagedGraphicsCamera},
};
use std::{fs, io, path::Path};

const BG_WINDOW: Color = Color::srgb(0.239, 0.239, 0.322);
const BG_ROW: Color = Color::srgba(0.08, 0.085, 0.135, 0.78);
const BG_BLUE: Color = Color::srgb(0.227, 0.278, 0.800);
const BG_GREEN: Color = Color::srgb(0.23, 0.68, 0.22);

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

#[derive(Component)]
struct MapEntity;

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
    }

    scene::install(app);
    app.insert_resource(MapCatalog { entries })
        .insert_resource(initial)
        .init_resource::<MapPickerState>()
        .init_resource::<PauseMenuState>()
        .init_resource::<PreparedMap>()
        .add_systems(
            OnEnter(AppMode::Map),
            (spawn_active_map, spawn_explorer_hud.run_if(not(is_online))).chain(),
        )
        .add_systems(OnExit(AppMode::Map), despawn_map)
        .add_systems(
            OnEnter(AppMode::Dorm),
            spawn_explorer_hud.run_if(not(is_online)),
        )
        .add_systems(OnExit(AppMode::Dorm), despawn_hud)
        .add_systems(
            Update,
            (
                sync_ui_open_flag,
                handle_ingame_hotkeys.run_if(not(is_online)),
                reload_map_if_requested.run_if(in_state(AppMode::Map)),
                update_explorer_hud,
                handle_picker_scroll,
                handle_picker_clicks,
                rebuild_picker_ui,
                handle_pause_clicks,
                rebuild_pause_ui,
            ),
        );

    let has = |flag: &str| std::env::args_os().any(|arg| arg == flag);
    if has("--sky-preview") {
        app.add_systems(Update, sky_preview::preview.run_if(in_state(AppMode::Map)));
    } else if has("--map-preview") {
        app.add_systems(Update, map_preview.run_if(in_state(AppMode::Map)));
        viewpoint::install(app);
        let mode = demo::option("--demo-mode").and_then(|number| MODES.get(number));
        if let Some(mode) = mode {
            app.insert_resource(ModeAlone(mode.kind));
        }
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
            || s == "--lobby-preview"
    })
}

fn sync_ui_open_flag(
    mode: Res<State<AppMode>>,
    settings_ui: Res<SettingsUiState>,
    picker: Res<MapPickerState>,
    pause: Res<PauseMenuState>,
    windows: Query<(), With<NeedsKeys>>,
    mut fps: ResMut<FpsSettings>,
) {
    let want = *mode.get() == AppMode::Menu
        || settings_ui.open
        || picker.open
        || pause.open
        || !windows.is_empty();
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
    if is_preview_mode() || !matches!(mode.get(), AppMode::Dorm | AppMode::Map) {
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

fn reload_map_if_requested(
    mut commands: Commands,
    mut active_map: ResMut<ActiveMap>,
    settings: Res<FpsSettings>,
    entities: Query<Entity, With<MapEntity>>,
    of_map: Query<Entity, With<OfMap>>,
    mut prepared: ResMut<PreparedMap>,
    mut assets: MapAssets,
) {
    if !active_map.reload {
        return;
    }
    active_map.reload = false;
    for e in &entities {
        commands.entity(e).despawn();
    }
    scene::clear(&mut commands, &of_map);
    load_map_into_world(
        &mut commands,
        &mut active_map,
        &settings,
        &mut prepared,
        &mut assets,
    );
}

fn spawn_active_map(
    mut commands: Commands,
    mut active_map: ResMut<ActiveMap>,
    settings: Res<FpsSettings>,
    mut prepared: ResMut<PreparedMap>,
    mut assets: MapAssets,
) {
    active_map.reload = false;
    load_map_into_world(
        &mut commands,
        &mut active_map,
        &settings,
        &mut prepared,
        &mut assets,
    );
}

fn despawn_map(
    mut commands: Commands,
    entities: Query<Entity, With<MapEntity>>,
    of_map: Query<Entity, With<OfMap>>,
    huds: Query<Entity, With<ExplorerHudText>>,
) {
    for e in &entities {
        commands.entity(e).despawn();
    }
    scene::clear(&mut commands, &of_map);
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
    player: Query<(&Position, &LinearVelocity, &FpsController)>,
    mut hud: Query<&mut Text, With<ExplorerHudText>>,
) {
    let Ok(mut text) = hud.single_mut() else {
        return;
    };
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
            "{map_label}\nPos ({:.1}, {:.1}, {:.1}) | Speed {:.1} m/s | {nc}\n[N] Noclip  [M] All 67 Maps  [[ / ]] Prev/Next  [R] Respawn  [Esc] Menu",
            pos.0.x,
            pos.0.y,
            pos.0.z,
            vel.0.length(),
        );
    }
}

/// A map that is ready before the fade to it has ended.
#[derive(Resource, Default)]
pub struct PreparedMap(pub Option<LoadedMap>);

fn load_map_into_world(
    commands: &mut Commands,
    active_map: &mut ActiveMap,
    settings: &FpsSettings,
    prepared: &mut PreparedMap,
    assets: &mut MapAssets,
) {
    let map = match prepared.0.take() {
        Some(map) if map.id == active_map.id => map,
        _ => scene::load(active_map.id, |_| ()).expect("Failed to import map"),
    };
    active_map.name.clone_from(&map.name);
    active_map.category.clone_from(&map.category);
    active_map.spawn = map.spawn;
    map.spawn(commands, assets);

    // Player + FPS Camera with ManagedGraphicsCamera
    let player = commands
        .spawn((
            MapEntity,
            player_bundle(FpsTuning::default(), active_map.spawn),
        ))
        .id();
    commands.spawn((
        MapEntity,
        picture::camera(Lens::Eyes),
        Projection::from(PerspectiveProjection {
            fov: settings.fov.to_radians(),
            near: settings.near_clip,
            far: 1500.0,
            ..default()
        }),
        Transform::from_translation(active_map.spawn),
        FpsCamera::new(player),
        ManagedGraphicsCamera::default(),
    ));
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
                fade.start_transition(TransitionTarget::Mode(AppMode::Dorm));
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
                fade.start_transition(TransitionTarget::LoadMap { id, name, category });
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

fn map_preview(
    mut stage: Local<u8>,
    mut timer: Local<f32>,
    mut frames: Local<u32>,
    time: Res<Time>,
    active_map: Res<ActiveMap>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    *timer += time.delta_secs();
    *frames += 1;
    let out = format!("target/map-{}.png", active_map.id);
    match *stage {
        // The first frames are empty until the shaders are ready.
        0 if *timer >= 8.0 && *frames >= 120 => {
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
