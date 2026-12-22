//! Crab Game 1:1 Loading Screen (`level1` — `LoadingScreen` `ggm#616`).
//!
//! Layout & styling measured directly from `level1` (`CanvasScaler` 1920x1080, match=0.50)
//! and `sharedassets0.assets` (all 63 official `Map` thumbnails + 19 `GameModeData` rules):
//! - Full-screen `MapThumbnail` (1920x1080)
//! - `LeftVignette` (`GradientLeftLong`, rgba(0, 0, 0, 0.77)) + `Vignette` (rgba(0, 0, 0, 0.15))
//! - Left `Meta` (`pad=50`) -> `Overlay` (`width=450`, `rgba(0, 0, 0, 0.50)`, `pad=40`):
//!   - `Name` (`h=48`, `rgba(0, 0, 0, 0.50)`, TMP Bold 40pt)
//!   - `Gamemode` (`h=42`, `rgba(0.24, 0.24, 0.32, 1.0)`, TMP Bold 24pt)
//!   - `Line` (`h=3`, cyan `rgba(0.23, 0.75, 1.0, 1.0)`)
//!   - `Mode_description` (`min_h=300`, `rgba(0.17, 0.17, 0.25, 1.0)`, official bullet rules)
//!   - `Buffer` (`200x200`) -> spinning `100x100` cyan `#7AF7FF` ring (`HollowCircle`)
//!   - `ProgressText` (`h=100`, TMP Bold 36pt `'Loading map (XX%)'`)
//! - Bottom full-width `LoadingBar` (`h=20`, `rgba(0, 0, 0, 0.50)`) + white `Progress` fill
//! - Top-right red glossy `Leave` button (`95x40` at `-20,-20`, `rgba(0.81, 0.11, 0, 1)`)

use crate::{
    AppMode,
    map::explorer::ActiveMap,
    sound::{MenuAudioHandles, play_btn_sfx},
    ui::{
        fade::{FadeState, TransitionTarget},
        hover::{HoverBgTint, HoverScale, HoverSfx},
        menu::{MenuFonts, render_sdf_text as render_tmp_text},
    },
};
use bevy::{
    asset::RenderAssetUsages,
    picking::{Pickable, events::PointerClick, hover::Hovered, pointer::PointerButton},
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
    window::{CursorGrabMode, CursorOptions},
};
use fps_controller::settings::GameSettings;
use serde::Deserialize;
use std::{collections::HashMap, fs, io, path::PathBuf, process::Command};

#[derive(Deserialize, Clone)]
pub struct GameModeEntry {
    pub name: String,
    pub description: String,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct LoadingMapEntry {
    pub asset_name: String,
    pub name: String,
    pub slug: String,
    pub thumb: Option<String>,
    pub modes: Vec<String>,
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
pub struct LoadingManifest {
    pub version: String,
    pub game_modes: Vec<GameModeEntry>,
    pub maps: Vec<LoadingMapEntry>,
}

#[derive(Resource)]
pub struct LoadingAssets {
    pub dir: PathBuf,
    pub manifest: LoadingManifest,
    pub tex_cache: HashMap<String, Handle<Image>>,
}

impl LoadingAssets {
    fn load_png(&mut self, rel: &str, images: &mut Assets<Image>) -> Option<Handle<Image>> {
        if let Some(h) = self.tex_cache.get(rel) {
            return Some(h.clone());
        }
        let bytes = fs::read(self.dir.join(rel)).ok()?;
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
        self.tex_cache.insert(rel.to_string(), h.clone());
        Some(h)
    }

    pub fn lookup_map(&self, query: &str) -> Option<&LoadingMapEntry> {
        let q = query.trim().to_lowercase();
        self.manifest
            .maps
            .iter()
            .find(|m| m.name.to_lowercase() == q || m.asset_name.to_lowercase() == q)
            .or_else(|| {
                self.manifest.maps.iter().find(|m| {
                    m.name.to_lowercase().contains(&q) || q.contains(&m.name.to_lowercase())
                })
            })
            .or_else(|| self.manifest.maps.first())
    }

    pub fn lookup_mode(&self, mode_name: &str) -> Option<&GameModeEntry> {
        let q = mode_name.trim().to_lowercase();
        self.manifest
            .game_modes
            .iter()
            .find(|m| m.name.to_lowercase() == q)
            .or_else(|| {
                self.manifest
                    .game_modes
                    .iter()
                    .find(|m| m.name.to_lowercase().contains(&q))
            })
    }
}

/// Destination to enter once the 1:1 Loading Screen reaches 100%.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum LoadingDestination {
    Dorm,
    Map {
        id: u32,
        name: String,
        category: String,
    },
    WinScreen,
}

/// Pending loading screen configuration populated before entering `AppMode::Loading`.
#[derive(Resource, Clone, Debug)]
pub struct LoadingRequest {
    pub map_name: String,
    pub mode_name: String,
    pub destination: LoadingDestination,
    pub duration_secs: f32,
    pub preview_frozen_pct: Option<u32>,
}

impl Default for LoadingRequest {
    fn default() -> Self {
        Self {
            map_name: "Waiting room".into(),
            mode_name: "Red Light Green Light".into(),
            destination: LoadingDestination::Dorm,
            duration_secs: 1.35,
            preview_frozen_pct: None,
        }
    }
}

#[derive(Component)]
struct LoadingEntity;

#[derive(Component)]
struct LoadingSpinner;

#[derive(Component)]
struct LoadingProgressBar;

#[derive(Component)]
struct LoadingProgressLabel;

#[derive(Component)]
struct LeaveLoadingButton;

#[derive(Resource, Default)]
struct LoadingProgressState {
    elapsed: f32,
    last_pct: i32,
    finished: bool,
    preview_frames: u32,
}

pub fn is_loading_preview() -> bool {
    std::env::args_os().any(|s| s == "--loading-preview")
}

pub fn install(app: &mut App) -> io::Result<()> {
    let assets = load_or_import_loading()?;
    let mut req = LoadingRequest::default();
    if is_loading_preview() {
        // Match Unity level1's iconic preview defaults ('Waiting room' / 'Red Light Green Light' / 69%)
        req.map_name = "Waiting room".into();
        req.mode_name = "Red Light Green Light".into();
        req.preview_frozen_pct = Some(69);
    }
    app.insert_resource(assets)
        .insert_resource(req)
        .init_resource::<LoadingProgressState>()
        .add_systems(OnEnter(AppMode::Loading), setup_loading_screen)
        .add_systems(OnExit(AppMode::Loading), teardown_loading_screen)
        .add_systems(
            Update,
            (tick_loading_screen, loading_input, loading_preview_capture)
                .run_if(in_state(AppMode::Loading)),
        );
    Ok(())
}

fn load_or_import_loading() -> io::Result<LoadingAssets> {
    let dir = PathBuf::from("target/loading");
    let path = dir.join("loading.json");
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
                "importers/import_loading.py",
                &crab_data,
                dir.to_str().unwrap_or("target/loading"),
            ])
            .status()?;
        if !status.success() {
            return Err(io::Error::other("importers/import_loading.py failed"));
        }
    }
    let manifest: LoadingManifest = serde_json::from_str(&fs::read_to_string(&path)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(LoadingAssets {
        dir,
        manifest,
        tex_cache: HashMap::new(),
    })
}

fn setup_loading_screen(
    mut commands: Commands,
    mut assets: ResMut<LoadingAssets>,
    req: Res<LoadingRequest>,
    mut prog: ResMut<LoadingProgressState>,
    fonts: Option<Res<MenuFonts>>,
    mut images: ResMut<Assets<Image>>,
    mut cursor: Single<&mut CursorOptions>,
) {
    cursor.grab_mode = CursorGrabMode::None;
    cursor.visible = true;
    *prog = LoadingProgressState {
        elapsed: 0.0,
        last_pct: -1,
        finished: false,
        preview_frames: 0,
    };

    // 2D camera for crisp full-screen level1 UI
    commands.spawn((
        LoadingEntity,
        Camera2d,
        Camera {
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
    ));

    // Resolve map thumbnail, display name, gamemode name, and official bullet rules
    let map_entry = assets.lookup_map(&req.map_name).cloned();
    let display_map = map_entry
        .as_ref()
        .map(|m| m.name.clone())
        .unwrap_or_else(|| req.map_name.clone());
    let mode_name = if !req.mode_name.is_empty() {
        req.mode_name.clone()
    } else {
        map_entry
            .as_ref()
            .and_then(|m| m.modes.first().cloned())
            .unwrap_or_else(|| "Waiting Room".into())
    };
    let mode_desc = assets
        .lookup_mode(&mode_name)
        .map(|g| g.description.clone())
        .unwrap_or_else(|| "- Explore the map freely\n\n- Press N to toggle Noclip\n\n- Press V to test the Victory Screen".into());

    let thumb_h = map_entry
        .as_ref()
        .and_then(|m| m.thumb.as_deref())
        .and_then(|t| assets.load_png(&format!("thumbs/{t}"), &mut images));
    let left_vig_h = assets.load_png("ui/GradientLeftLong.png", &mut images);
    let vig_h = assets.load_png("ui/vignette.png", &mut images);
    let ring_h = assets.load_png("ui/HollowCircle.png", &mut images);

    let pct_init = req.preview_frozen_pct.unwrap_or(0);
    let name_img = fonts.as_ref().map(|f| {
        render_tmp_text(
            &display_map,
            &f.bold,
            &f.bold_atlas,
            40.0,
            [255, 255, 255],
            true,
            &mut images,
        )
    });
    let mode_img = fonts.as_ref().map(|f| {
        render_tmp_text(
            &mode_name,
            &f.bold,
            &f.bold_atlas,
            24.0,
            [255, 255, 255],
            false,
            &mut images,
        )
    });
    let prog_img = fonts.as_ref().map(|f| {
        render_tmp_text(
            &format!("Loading map ({pct_init}%)"),
            &f.bold,
            &f.bold_atlas,
            30.0,
            [255, 255, 255],
            true,
            &mut images,
        )
    });
    let leave_img = fonts.as_ref().map(|f| {
        render_tmp_text(
            "Leave",
            &f.bold,
            &f.bold_atlas,
            22.0,
            [255, 255, 255],
            false,
            &mut images,
        )
    });

    // Root 1920x1080 responsive container
    commands
        .spawn((
            LoadingEntity,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
        ))
        .with_children(|root| {
            // 1. Full-screen official 1920x1080 MapThumbnail
            if let Some(th) = thumb_h {
                root.spawn((
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    ImageNode {
                        image_mode: NodeImageMode::Stretch,
                        ..ImageNode::new(th)
                    },
                ));
            }
            // 2. LeftVignette (`GradientLeftLong`, rgba(0, 0, 0, 0.77))
            if let Some(lv) = left_vig_h {
                root.spawn((
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    ImageNode {
                        color: Color::srgba(0.0, 0.0, 0.0, 0.77),
                        image_mode: NodeImageMode::Stretch,
                        ..ImageNode::new(lv)
                    },
                ));
            }
            // 3. Vignette (`vignette`, rgba(0, 0, 0, 0.15))
            if let Some(v) = vig_h {
                root.spawn((
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    ImageNode {
                        color: Color::srgba(0.0, 0.0, 0.0, 0.15),
                        image_mode: NodeImageMode::Stretch,
                        ..ImageNode::new(v)
                    },
                ));
            }

            // 4. Left Meta -> Overlay column (exact level1 measurements: pad=50, width=450, inner pad=40)
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(50.0),
                    top: Val::Px(50.0),
                    bottom: Val::Px(50.0),
                    width: Val::Px(450.0),
                    padding: UiRect::all(Val::Px(32.0)),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(12.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.50)),
            ))
            .with_children(|col| {
                // Name box (h=54, rgba(0, 0, 0, 0.50))
                col.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: Val::Percent(100.0),
                        min_height: Val::Px(54.0),
                        padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.50)),
                ))
                .with_children(|nb| {
                    if let Some((img, w, h)) = name_img {
                        let scale = (360.0 / w.max(1.0)).min(1.0);
                        nb.spawn((
                            Pickable::IGNORE,
                            Node {
                                width: Val::Px(w * scale),
                                height: Val::Px(h * scale),
                                ..default()
                            },
                            ImageNode::new(img),
                        ));
                    } else {
                        nb.spawn((
                            Pickable::IGNORE,
                            Text::new(&display_map),
                            TextFont {
                                font_size: FontSize::Px(36.0),
                                ..default()
                            },
                            TextColor(Color::WHITE),
                        ));
                    }
                });

                // Gamemode bar (h=42, rgba(0.24, 0.24, 0.32, 1.0)) + 3px Cyan Line (#3BBFFF)
                col.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: Val::Percent(100.0),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ))
                .with_children(|gm| {
                    gm.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: Val::Percent(100.0),
                            min_height: Val::Px(42.0),
                            padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)),
                            align_items: AlignItems::Center,
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.24, 0.24, 0.32)),
                    ))
                    .with_children(|mb| {
                        if let Some((img, w, h)) = mode_img {
                            let scale = (360.0 / w.max(1.0)).min(1.0);
                            mb.spawn((
                                Pickable::IGNORE,
                                Node {
                                    width: Val::Px(w * scale),
                                    height: Val::Px(h * scale),
                                    ..default()
                                },
                                ImageNode::new(img),
                            ));
                        } else {
                            mb.spawn((
                                Pickable::IGNORE,
                                Text::new(&mode_name),
                                TextFont {
                                    font_size: FontSize::Px(24.0),
                                    ..default()
                                },
                                TextColor(Color::WHITE),
                            ));
                        }
                    });
                    // 3px cyan accent line
                    gm.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Px(3.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.23, 0.75, 1.0)),
                    ));
                });

                // Mode_description box (min_h=300, rgba(0.17, 0.17, 0.25, 1.0))
                col.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: Val::Percent(100.0),
                        min_height: Val::Px(280.0),
                        flex_grow: 1.0,
                        padding: UiRect::all(Val::Px(16.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgb(0.17, 0.17, 0.25)),
                ))
                .with_children(|db| {
                    db.spawn((
                        Pickable::IGNORE,
                        Text::new(mode_desc),
                        TextFont {
                            font_size: FontSize::Px(20.0),
                            ..default()
                        },
                        TextColor(Color::srgb(0.92, 0.94, 0.98)),
                    ));
                });

                // Buffer -> rotating 100x100 cyan spinner (#7AF7FF)
                col.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(130.0),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ))
                .with_children(|buf| {
                    if let Some(rh) = ring_h {
                        buf.spawn((
                            LoadingSpinner,
                            Pickable::IGNORE,
                            Node {
                                width: Val::Px(96.0),
                                height: Val::Px(96.0),
                                ..default()
                            },
                            ImageNode {
                                color: Color::srgba(0.48, 0.97, 1.0, 1.0),
                                ..ImageNode::new(rh)
                            },
                            UiTransform::default(),
                        ));
                    }
                });

                // ProgressText ('Loading map (XX%)')
                col.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(64.0),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ))
                .with_children(|pt| {
                    if let Some((img, w, h)) = prog_img {
                        pt.spawn((
                            LoadingProgressLabel,
                            Pickable::IGNORE,
                            Node {
                                width: Val::Px(w),
                                height: Val::Px(h),
                                ..default()
                            },
                            ImageNode::new(img),
                        ));
                    } else {
                        pt.spawn((
                            LoadingProgressLabel,
                            Pickable::IGNORE,
                            Text::new(format!("Loading map ({pct_init}%)")),
                            TextFont {
                                font_size: FontSize::Px(30.0),
                                ..default()
                            },
                            TextColor(Color::WHITE),
                        ));
                    }
                });
            });

            // 5. Bottom full-width LoadingBar (h=20, rgba(0, 0, 0, 0.50)) + white Progress fill
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    right: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    height: Val::Px(20.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.50)),
            ))
            .with_children(|bar| {
                bar.spawn((
                    LoadingProgressBar,
                    Pickable::IGNORE,
                    Node {
                        width: Val::Percent(pct_init as f32),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    BackgroundColor(Color::WHITE),
                ));
            });

            // 6. Top-right glossy red `Leave` button (95x40 at right:20, top:20, rgba(0.81, 0.11, 0, 1))
            root.spawn((
                Hovered::default(),
                LeaveLoadingButton,
                HoverScale::with_offset(0.05),
                HoverBgTint::new(
                    Color::srgb(0.81, 0.11, 0.0),
                    Color::srgb(0.95, 0.18, 0.06),
                    Color::srgb(0.65, 0.08, 0.0),
                ),
                HoverSfx::default(),
                Node {
                    position_type: PositionType::Absolute,
                    right: Val::Px(20.0),
                    top: Val::Px(20.0),
                    width: Val::Px(95.0),
                    height: Val::Px(40.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.81, 0.11, 0.0)),
                BorderColor::all(Color::srgba(0.0, 0.0, 0.0, 0.35)),
                UiTransform::default(),
            ))
            .with_children(|btn| {
                if let Some((img, w, h)) = leave_img {
                    btn.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: Val::Px(w),
                            height: Val::Px(h),
                            ..default()
                        },
                        ImageNode::new(img),
                    ));
                } else {
                    btn.spawn((
                        Pickable::IGNORE,
                        Text::new("Leave"),
                        TextFont {
                            font_size: FontSize::Px(20.0),
                            ..default()
                        },
                        TextColor(Color::WHITE),
                    ));
                }
            });
        });
}

fn tick_loading_screen(
    time: Res<Time>,
    req: Res<LoadingRequest>,
    mut prog: ResMut<LoadingProgressState>,
    fonts: Option<Res<MenuFonts>>,
    mut images: ResMut<Assets<Image>>,
    mut spinner_q: Query<&mut UiTransform, With<LoadingSpinner>>,
    mut bar_q: Query<&mut Node, With<LoadingProgressBar>>,
    mut img_label_q: Query<
        (&mut ImageNode, &mut Node),
        (With<LoadingProgressLabel>, Without<LoadingProgressBar>),
    >,
    mut fade: ResMut<FadeState>,
    mut active_map: Option<ResMut<ActiveMap>>,
) {
    let dt = time.delta_secs().clamp(0.0, 0.05);
    prog.elapsed += dt;

    // Spin the cyan loading ring smoothly (`220 deg/sec`)
    for mut tf in &mut spinner_q {
        tf.rotation = Rot2::radians(-prog.elapsed * 3.8);
    }

    let pct = if let Some(frozen) = req.preview_frozen_pct {
        frozen.min(100) as f32
    } else {
        // Ease-out realistic map load curve (fast 0..85%, smooth settle to 100%)
        let t = (prog.elapsed / req.duration_secs.max(0.3)).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(2);
        (eased * 100.0).clamp(0.0, 100.0)
    };

    for mut bnode in &mut bar_q {
        bnode.width = Val::Percent(pct);
    }

    let pct_int = pct.round() as i32;
    if pct_int != prog.last_pct {
        prog.last_pct = pct_int;
        if let Some(ref f) = fonts {
            let (img, w, h) = render_tmp_text(
                &format!("Loading map ({pct_int}%)"),
                &f.bold,
                &f.bold_atlas,
                30.0,
                [255, 255, 255],
                true,
                &mut images,
            );
            for (mut inod, mut n) in &mut img_label_q {
                inod.image = img.clone();
                n.width = Val::Px(w);
                n.height = Val::Px(h);
            }
        }
    }

    // Complete transition when progress hits 100%
    if req.preview_frozen_pct.is_none() && pct >= 99.9 && !prog.finished {
        prog.finished = true;
        match &req.destination {
            LoadingDestination::Dorm => {
                fade.start_transition(TransitionTarget::Mode(AppMode::Dorm));
            }
            LoadingDestination::WinScreen => {
                fade.start_transition(TransitionTarget::Mode(AppMode::WinScreen));
            }
            LoadingDestination::Map { id, name, category } => {
                if let Some(ref mut am) = active_map {
                    am.id = *id;
                    am.name = name.clone();
                    am.category = category.clone();
                }
                fade.start_transition(TransitionTarget::LoadMap {
                    id: *id,
                    name: name.clone(),
                    category: category.clone(),
                });
            }
        }
    }
}

fn loading_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut clicks: MessageReader<PointerClick>,
    leave_q: Query<(), With<LeaveLoadingButton>>,
    mut fade: ResMut<FadeState>,
    sfx: Option<Res<MenuAudioHandles>>,
    settings: Res<GameSettings>,
) {
    let mut leave = keys.just_pressed(KeyCode::Escape);
    for click in clicks.read() {
        if click.button == PointerButton::Primary && leave_q.get(click.entity).is_ok() {
            if let Some(ref s) = sfx {
                play_btn_sfx(&mut commands, s, settings.master_volume());
            }
            leave = true;
        }
    }
    if leave {
        fade.start_transition(TransitionTarget::Mode(AppMode::Menu));
    }
}

fn loading_preview_capture(
    mut commands: Commands,
    mut prog: ResMut<LoadingProgressState>,
    mut exit: MessageWriter<AppExit>,
) {
    prog.preview_frames += 1;
    if !is_loading_preview() {
        return;
    }
    if prog.preview_frames == 16 {
        let _ = fs::remove_file("target/loading.png");
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk("target/loading.png"));
    } else if prog.preview_frames > 20
        && (std::path::Path::new("target/loading.png").exists() || prog.preview_frames > 240)
    {
        exit.write(AppExit::Success);
    }
}

fn teardown_loading_screen(mut commands: Commands, q: Query<Entity, With<LoadingEntity>>) {
    for e in &q {
        commands.entity(e).despawn();
    }
}
