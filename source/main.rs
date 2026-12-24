//! CBRW — Crab Game Rust/Bevy Rewrite entrypoint.
//!
//! Architecture overview (`source/`):
//! - `player/`   — First-person physics controller, noclip, camera shake, capsule mesh
//! - `settings/` — 5-tab Crab Game settings (data/sync + interactive UI)
//! - `shadow/`   — Shadows of the sun as Unity draws them
//! - `sound/`    — Loudspeaker, shared PCM clip decoding, UI click SFX, menu soundtrack handles
//! - `light/`    — Unity's "Standard" shader in gamma space: surfaces, suns, lamps, and fog
//! - `effect/`   — Movement smoke particles & footstep/slide/fall audio cues
//! - `ui/`       — Main Menu (`level0`), TMP SDF text renderer, character preview
//! - `world/`    — Winter Dorm sandbox (`dorm/`) & diagnostic test level (`test_level.rs`)
//! - `map/`      — Universal 67-map loader, explorer UI, Pause Menu, and live HUD
//! - `lobby/`    — Online play: server list, hosting, loading screen, chat, and round display

mod effect;
mod light;
mod lobby;
mod map;
mod settings;
mod shadow;
mod sound;
mod ui;
mod world;

use avian3d::prelude::*;
use bevy::prelude::*;
use effect::picture::{self, Lens};
use fps_controller::{
    files,
    online::{Online, OnlinePlugin},
    player::controller::{
        FpsCamera, FpsControllerPlugin, FpsLook, FpsSettings, FpsTuning, physics_plugins,
        player_bundle,
    },
    settings::{ManagedGraphicsCamera, SettingsPlugin},
};
use std::io::IsTerminal;

#[derive(States, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AppMode {
    #[default]
    Menu,
    Dorm,
    Map,
    TestLevel,
    /// The next map of a lobby is loaded.
    Loading,
    /// The winner of an online game.
    WinScreen,
}

fn main() -> std::io::Result<()> {
    if !files::is_packed() {
        return run();
    }
    let result = prepare_folder().and_then(|()| run());
    // Whoever has clicked on the program could not read the reason in a window that closes.
    if let Err(error) = &result
        && std::io::stdin().is_terminal()
    {
        eprintln!("\nCBRW could not start: {error}\nREADME.txt says what it needs. Press Enter.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    result
}

/// A packed copy starts without generated data.
fn prepare_folder() -> std::io::Result<()> {
    let menu = files::generated("menu");
    if !menu.exists() {
        println!("The first start reads your copy of Crab Game. This takes a few minutes.");
    }
    std::fs::create_dir_all(files::root().join("target"))
}

fn run() -> std::io::Result<()> {
    if light::preview::is_wanted() {
        return end(light::preview::run(default_plugins(true)));
    }
    let mut app = App::new();
    let initial_mode = if test_level() {
        AppMode::TestLevel
    } else if map::has_cli_map_arg() {
        AppMode::Map
    } else if start_in_dorm() {
        AppMode::Dorm
    } else {
        AppMode::Menu
    };
    #[cfg(not(debug_assertions))]
    app.set_error_handler(outlive_failed_commands);
    app.add_plugins((
        default_plugins(lobby::is_hidden()),
        physics_plugins(),
        FpsControllerPlugin,
        OnlinePlugin,
        SettingsPlugin,
        SingleThreadedSchedulesPlugin,
    ))
    .insert_resource(bevy::winit::WinitSettings::continuous())
    .insert_state(initial_mode)
    .insert_resource(Gravity(Vec3::NEG_Y * 9.81))
    .add_systems(
        Update,
        world::test_level::test_push.run_if(not(resource_exists::<Online>)),
    );

    settings::delay::install(&mut app);
    settings::textures::install(&mut app);
    shadow::install(&mut app);
    sound::install(&mut app);
    sound::loudspeaker::open(&mut app, lobby::is_hidden());
    light::install(&mut app);
    effect::install(&mut app)?;

    if test_level() {
        app.add_systems(Startup, spawn_player);
        world::test_level::install(&mut app);
    } else {
        ui::caption::install(&mut app);
        ui::writing::install(&mut app);
        ui::fade::install(&mut app);
        ui::hover::install(&mut app);
        ui::menu::install(&mut app)?;
        world::dorm::install(&mut app)?;
        settings::ui::install(&mut app);
        map::install(&mut app)?;
        lobby::install(&mut app);
        app.add_systems(OnEnter(AppMode::Dorm), spawn_player);
    }
    if std::env::args_os().any(|s| s == "--fx-preview") {
        app.add_systems(Update, effect::preview);
    }
    end(app.run())
}

fn end(exit: AppExit) -> std::io::Result<()> {
    match exit {
        AppExit::Success => Ok(()),
        AppExit::Error(code) => std::process::exit(code.get().into()),
    }
}

/// Everything of Bevy but its sound.
fn default_plugins(is_hidden: bool) -> bevy::app::PluginGroupBuilder {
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
    DefaultPlugins
        .set(bevy::log::LogPlugin {
            custom_layer: lobby::record::start,
            ..default()
        })
        .set(WindowPlugin {
            primary_window: Some(Window {
                title: "Crab Game (CBRW)".into(),
                resolution: window_size().into(),
                visible: !is_hidden,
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
        })
        .set(threads())
        .disable::<bevy::audio::AudioPlugin>()
}

/// The dorm is compared with a recording of the original. Its corners are only as dark as there
/// in a picture of the same size, because the original's shade reaches a number of pixels.
fn window_size() -> (u32, u32) {
    if std::env::args_os().any(|s| s == "--dorm-preview") {
        (2560, 1440)
    } else {
        (1920, 1080)
    }
}

/// A new scene waits behind the black curtain for its shaders. Bevy prepares them on a quarter
/// of the cores. On three quarters the first dorm is there about a quarter sooner, and the main
/// menu in half the time. Nothing else has fewer threads for that: Bevy itself leaves half of
/// the cores to everything else, or all but eight if there are many.
fn threads() -> TaskPoolPlugin {
    let cores = bevy::tasks::available_parallelism();
    let mut options = TaskPoolOptions::default();
    options.async_compute.percent = 0.75;
    options.async_compute.max_threads = 6;
    options.compute.min_threads = cores.div_ceil(2).max(cores.saturating_sub(8));
    TaskPoolPlugin {
        task_pool_options: options,
    }
}

/// A command for a thing that has just gone is no reason to throw a player out of a lobby. The
/// log names it. Debug builds stop there, so that it is found.
#[cfg(not(debug_assertions))]
fn outlive_failed_commands(error: BevyError, context: bevy::ecs::error::ErrorContext) {
    use bevy::ecs::error::{self, ErrorContext};
    match context {
        ErrorContext::Command { .. } => error::error(error, context),
        _ => error::match_severity(error, context),
    }
}

fn test_level() -> bool {
    std::env::args_os()
        .any(|s| s == "--test-level" || s == "--controller-only" || s == "--fx-preview")
}

fn start_in_dorm() -> bool {
    std::env::args_os().any(|s| s == "--dorm" || s == "--dorm-preview")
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
        picture::camera(Lens::Eyes),
        Projection::from(PerspectiveProjection {
            fov: settings.fov.to_radians(),
            near: settings.near_clip,
            ..default()
        }),
        Transform::default(),
        FpsCamera::new(player),
    ));
    if !test_level() {
        camera.insert((world::dorm::DormEntity, ManagedGraphicsCamera::default()));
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

impl SingleThreadedSchedulesPlugin {
    fn apply(world: &mut World) {
        use bevy::ecs::schedule::SingleThreadedExecutor;
        if let Some(mut schedules) = world.get_resource_mut::<Schedules>() {
            for (_, schedule) in schedules.iter_mut() {
                schedule.set_executor(SingleThreadedExecutor::new());
            }
        }
    }
}

impl Plugin for SingleThreadedSchedulesPlugin {
    fn build(&self, _app: &mut App) {}

    /// Bevy moves the drawing to another thread in the first `cleanup`, and then it is out of
    /// reach.
    fn finish(&self, app: &mut App) {
        if let Some(drawing) = app.get_sub_app_mut(bevy::render::RenderApp) {
            Self::apply(drawing.world_mut());
            // The drawing applies the commands of this one later, while the game goes on
            // (`ExtractPlugin`). A new executor does not know of that.
            drawing.edit_schedule(bevy::render::ExtractSchedule, |schedule| {
                schedule.set_apply_final_deferred(false);
            });
        }
    }

    fn cleanup(&self, app: &mut App) {
        Self::apply(app.world_mut());
    }
}
