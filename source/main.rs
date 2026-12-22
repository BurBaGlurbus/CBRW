//! CBRW — Crab Game Rust/Bevy Rewrite entrypoint.
//!
//! Architecture overview (`source/`):
//! - `player/`   — First-person physics controller, noclip, camera shake, capsule mesh
//! - `settings/` — 5-tab Crab Game settings (data/sync + interactive UI)
//! - `sound/`    — Shared PCM clip decoding, UI click SFX, menu soundtrack handles
//! - `effect/`   — Movement smoke particles & footstep/slide/fall audio cues
//! - `ui/`       — Main Menu (`level0`), TMP SDF text renderer, character preview
//! - `world/`    — Winter Dorm sandbox (`dorm/`) & diagnostic test level (`test_level.rs`)
//! - `map/`      — Universal 67-map loader, explorer UI, Pause Menu, and live HUD

mod effect;
mod game;
mod map;
mod settings;
mod sound;
mod ui;
mod world;

use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::{
    player::controller::{
        FpsCamera, FpsControllerPlugin, FpsLook, FpsSettings, FpsTuning, physics_plugins,
        player_bundle,
    },
    settings::{ManagedGraphicsCamera, SettingsPlugin},
};

#[derive(States, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AppMode {
    #[default]
    Menu,
    Loading,
    Dorm,
    Map,
    WinScreen,
    ModelShowcase,
    VfxShowcase,
    TestLevel,
}

fn main() -> std::io::Result<()> {
    let mut app = App::new();
    let initial_mode = if test_level() {
        AppMode::TestLevel
    } else if ui::win_screen::is_win_arg() {
        AppMode::WinScreen
    } else if ui::loading::is_loading_preview() {
        AppMode::Loading
    } else if world::models::is_models_preview() {
        AppMode::ModelShowcase
    } else if effect::vfx::is_vfx_preview() {
        AppMode::VfxShowcase
    } else if map::has_cli_map_arg() || game::is_play_rlgl_arg() {
        AppMode::Map
    } else if start_in_dorm() || game::is_play_tournament_arg() {
        AppMode::Dorm
    } else {
        AppMode::Menu
    };
    let wgpu_backends = bevy::render::settings::Backends::from_env()
        .unwrap_or(bevy::render::settings::Backends::VULKAN);
    let mut wgpu_settings = bevy::render::settings::WgpuSettings {
        backends: Some(wgpu_backends),
        memory_hints: bevy::render::settings::MemoryHints::Performance,
        ..default()
    };
    if !wgpu_backends.contains(bevy::render::settings::Backends::DX12) {
        wgpu_settings
            .instance_flags
            .remove(bevy::render::settings::InstanceFlags::VALIDATION_INDIRECT_CALL);
    }
    let default_plugins = DefaultPlugins
        .set(WindowPlugin {
            primary_window: Some(Window {
                title: "Crab Game (CBRW)".into(),
                resolution: (1920, 1080).into(),
                desired_maximum_frame_latency: std::num::NonZero::new(3),
                ..default()
            }),
            ..default()
        })
        .set(bevy::render::RenderPlugin {
            render_creation: bevy::render::settings::RenderCreation::Automatic(Box::new(
                wgpu_settings,
            )),
            ..default()
        })
        .set(bevy::pbr::PbrPlugin {
            add_default_deferred_lighting_plugin: false,
            ..default()
        });
    app.add_plugins((
        default_plugins,
        physics_plugins(),
        FpsControllerPlugin,
        SettingsPlugin,
        SingleThreadedSchedulesPlugin,
    ))
    .insert_resource(bevy::winit::WinitSettings::continuous())
    .insert_state(initial_mode)
    .insert_resource(Gravity(Vec3::NEG_Y * 9.81))
    .add_systems(Update, world::test_level::test_push);

    sound::install(&mut app);
    effect::install(&mut app)?;

    if test_level() {
        app.add_systems(Startup, spawn_player);
        world::test_level::install(&mut app);
    } else {
        ui::fade::install(&mut app);
        ui::hover::install(&mut app);
        world::models::install(&mut app)?;
        effect::vfx::install(&mut app)?;
        ui::menu::install(&mut app)?;
        ui::loading::install(&mut app)?;
        ui::win_screen::install(&mut app)?;
        world::dorm::install(&mut app)?;
        settings::ui::install(&mut app);
        map::install(&mut app)?;
        game::install(&mut app)?;
        app.add_systems(OnEnter(AppMode::Dorm), spawn_player)
            .add_systems(Update, global_showcase_hotkeys);
    }
    if std::env::args_os().any(|s| s == "--fx-preview") {
        app.add_systems(Update, effect::preview);
    }
    app.run();
    Ok(())
}

fn test_level() -> bool {
    std::env::args_os()
        .any(|s| s == "--test-level" || s == "--controller-only" || s == "--fx-preview")
}

fn start_in_dorm() -> bool {
    std::env::args_os().any(|s| s == "--dorm" || s == "--dorm-preview")
}

/// Global quick-access hotkeys for inspecting the 4 new subsystems from Menu/Dorm/Map:
/// - `F2`: 3D Models, 86 Cosmetics, 106 Weapons, CrabBoss & All 39 Animations Showcase
/// - `F3`: All 38 Crab Game VFX Particle Systems Showcase
/// - `F4` (or `V` in Dorm/Map): 1:1 Victory Screen (`level55`)
fn global_showcase_hotkeys(
    keys: Res<ButtonInput<KeyCode>>,
    mode: Res<State<AppMode>>,
    mut fade: ResMut<ui::fade::FadeState>,
) {
    let cur = *mode.get();
    if keys.just_pressed(KeyCode::F2) && cur != AppMode::ModelShowcase {
        fade.start_transition(ui::fade::TransitionTarget::Mode(AppMode::ModelShowcase));
    } else if keys.just_pressed(KeyCode::F3) && cur != AppMode::VfxShowcase {
        fade.start_transition(ui::fade::TransitionTarget::Mode(AppMode::VfxShowcase));
    } else if (keys.just_pressed(KeyCode::F4)
        || (keys.just_pressed(KeyCode::KeyV) && matches!(cur, AppMode::Dorm | AppMode::Map)))
        && cur != AppMode::WinScreen
    {
        fade.start_transition(ui::fade::TransitionTarget::Mode(AppMode::WinScreen));
    }
}

fn spawn_player(mut commands: Commands, settings: Res<FpsSettings>) {
    let start = if test_level() {
        Vec3::new(0., 3., 8.)
    } else {
        world::dorm::SPAWN
    };
    let player = commands
        .spawn(player_bundle(FpsTuning::default(), start))
        .id();
    let mut camera = commands.spawn((
        Camera3d::default(),
        bevy::core_pipeline::tonemapping::Tonemapping::Linear,
        Projection::from(PerspectiveProjection {
            fov: settings.fov.to_radians(),
            near: settings.near_clip,
            ..default()
        }),
        Transform::default(),
        FpsCamera::new(player),
    ));
    if !test_level() {
        camera.insert((
            world::dorm::DormEntity,
            ManagedGraphicsCamera {
                bloom_intensity: 0.20,
                apply_fov: true,
                allow_ao: true,
            },
            Msaa::Off,
        ));
        commands.entity(player).insert((
            world::dorm::DormEntity,
            FpsLook {
                yaw: world::dorm::YAW,
                pitch: world::dorm::PITCH,
                ..default()
            },
        ));
    }
}

/// Switches every Main and Render ECS schedule to `SingleThreadedExecutor` while preserving
/// `PipelinedRenderingPlugin` (Main and Render still execute in parallel on two dedicated threads).
/// Eliminates multi-threaded work-stealing barrier overhead across lightweight schedules.
struct SingleThreadedSchedulesPlugin;

impl Plugin for SingleThreadedSchedulesPlugin {
    fn build(&self, _app: &mut App) {}

    fn cleanup(&self, app: &mut App) {
        use bevy::ecs::schedule::SingleThreadedExecutor;
        use bevy::render::RenderApp;
        let apply = |world: &mut World| {
            if let Some(mut schedules) = world.get_resource_mut::<Schedules>() {
                for (_, schedule) in schedules.iter_mut() {
                    schedule.set_executor(SingleThreadedExecutor::new());
                }
            }
        };
        apply(app.world_mut());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            apply(render_app.world_mut());
        }
    }
}
