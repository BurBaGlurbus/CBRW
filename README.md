# CBRW — Crab Game Rust Rewrite

A 1:1 Rust rewrite of **Crab Game** built on **Bevy 0.20** and **Avian 0.8**, porting the measured physics controller, Main Menu (`level0`), full 5-tab Settings system, winter Dorm sandbox, movement audio/particles, and all 67 playable maps from a legally owned local Steam install.

Every movement constant, camera shake preset, UI transform, and settings default was reverse engineered from `GameAssembly.dll` and Unity scene assets; see [NOTES.md](NOTES.md) for the complete RVA-to-Rust evidence table and [CONTRIBUTING.md](CONTRIBUTING.md) for development workflow.

## Quick start

1. Install the stable [Rust toolchain](https://rustup.rs) and [uv](https://docs.astral.sh/uv/).
2. Install **Crab Game** via Steam (default path `C:\Program Files (x86)\Steam\steamapps\common\Crab Game`), or set `CRAB_GAME_DIR` to the folder containing `Crab Game.exe`.
3. Build and launch **`target/release/CBRW.exe`**:

```powershell
build.bat run
# or
cargo run --release
```

On first launch, `CBRW.exe` invokes the Python importers under `importers/` via `uv` (UnityPy 1.25.4 + NumPy) to convert assets from your local Steam install into the git-ignored `target/` cache. Proprietary game files are never committed to the repository.

## Project structure

```text
CBRW/
├── Cargo.toml                   # Builds target/release/CBRW.exe + fps_controller library
├── build.bat                    # Windows helper: build.bat [run | test]
├── README.md                    # Project overview, controls, CLI, and architecture
├── NOTES.md                     # Reverse-engineered RVAs, constants, and approximations
├── CONTRIBUTING.md              # Contributor workflow and testing standards
├── importers/                   # Local UnityPy importers (Steam Crab Game -> target/)
│   ├── import_menu.py           # Main Menu scene, skinned character, fonts, and music
│   ├── import_dorm.py           # Winter Dorm geometry, PBR maps, colliders, and HUD
│   ├── import_map.py            # Universal importer for all 67 playable maps
│   └── import_fx.py             # Movement SFX clips and smoke particle mesh
├── tests/
│   └── sim.rs                   # Deterministic headless physics regression suite
└── source/
    ├── main.rs                  # CBRW.exe entrypoint, AppMode state machine, CLI routing
    ├── lib.rs                   # Reusable fps_controller library root
    ├── player/                  # First-person physics, noclip, camera shake, capsule mesh
    │   ├── controller.rs        # Movement, sliding, ice, ladders, water, noclip, rebinds
    │   ├── shake.rs             # MilkShake Perlin camera shake solver and presets
    │   └── capsule_mesh.rs      # Unity capsule primitive geometry for exact collider shape
    ├── settings/                # All 5 Crab Game settings tabs + live engine sync
    │   ├── config.rs            # GameSettings, KeyBindings, SettingsPlugin, JSON persistence
    │   └── ui.rs                # Gameplay, Controls, Graphics, Video, and Audio UI tabs
    ├── sound/                   # Shared PCM audio decoding, UI SFX, and menu music handles
    │   └── mod.rs
    ├── effect/                  # Movement visual effects and surface-aware audio cues
    │   └── movement.rs          # Smoke bursts, wood/grass footsteps, slide loop, fall cues
    ├── ui/                      # Main Menu (level0) scene, character preview, and SDF text
    │   └── menu.rs
    ├── world/                   # Built-in playable worlds
    │   ├── dorm/                # Winter Dorm sandbox (scene, HUD, parallax relief shader)
    │   └── test_level.rs        # Diagnostic movement test level (ramps, ice, ladder, water)
    └── map/                     # Universal 67-map loader, picker UI, Pause Menu, and HUD
        └── explorer.rs
```

## Features & controls

### Main Menu (`level0`)
- Plays Crab Game's `MainTheme` soundtrack (`sa0#597`) with `1.0 s` fade-in alongside `Lobby` wind ambience (`sa0#591`).
- **Start Game**: enter the winter Dorm sandbox.
- **Find Game**: open the **67-Map Explorer** to load any playable Crab Game scene (`level2..level69`, excluding `WinScreen`).
- **Settings**: open the 5-tab Settings window (**Gameplay**, **Controls**, **Graphics**, **Video**, **Audio**), saved to `target/settings.json`:
  - **Gameplay**: Camera Shake, FOV (`50..120`), Sensitivity (`0..500`), Input Delay, Invert Horizontal/Vertical, Chat, Streamer Mode, Reset Save File.
  - **Controls**: Click-to-rebind keyboard and mouse inputs for all 13 bindings plus Hold to crouch.
  - **Graphics**: Live Shadow Quality, Shadow Resolution, Shadow Distance, Shadow Cascades, Texture Resolution, Anti Aliasing (FXAA), Soft Particles, Bloom, Motion Blur, and Ambient Occlusion.
  - **Video**: Resolution + Apply, Fullscreen, Fullscreen Mode, VSync, and Max FPS (`30..500`).
  - **Audio**: Master volume, Music volume, Microphone usage/key, and Deafen Voice Chat.
- **Inventory**: smooth transition to the cosmetics camera; drag the character to spin it.

### In-game, Map Explorer & Noclip
| Input | Action |
|---|---|
| Left click | Capture mouse cursor (or throw carried snowball in Dorm) |
| `W` `A` `S` `D` | Move (rebindable in Controls) |
| `LeftShift` | Sprint (3x turbo while in Noclip) |
| `Space` | Jump (fly up while in Noclip) |
| `C` | Crouch / slide (fly down while in Noclip, or `LeftControl`) |
| `E` | Interact (Dorm ready pedestal / snowball piles) |
| `N` | Toggle **Noclip** free-fly inspection (mouse wheel adjusts speed `4..180 m/s`) |
| `M` | Open the 67-Map Explorer picker |
| `[` / `]` | Cycle to previous / next map |
| `R` | Respawn at map spawn |
| `P` | Test front knockback push + camera shake |
| `Esc` | Open / close Pause Menu (Resume, Explore Maps, Toggle Noclip, Settings, Main Menu, Quit) |

## Command-line options

Run with `target\release\CBRW.exe [FLAGS]` or `cargo run --release -- [FLAGS]`:

| Flag | Description |
|---|---|
| *(none)* | Launch the Crab Game Main Menu (`level0`) |
| `--dorm` | Launch directly into the winter Dorm sandbox |
| `--map <id\|name>` | Launch directly into any of the 67 maps (e.g. `--map 3`, `--map Karlson`) |
| `--test-level` | Launch the diagnostic physics level (crates, 15/35/60 deg ramps, low ceiling, ice, ladder, water) |
| `--controller-only` | Launch the diagnostic level without Steam assets or imported effects |
| `--menu-preview` | Capture `target/menu.png` and `target/menu-cosmetics.png` |
| `--settings-preview` | Capture all 5 Settings tab previews (`target/settings-*.png`) |
| `--dorm-preview` | Capture the 7 winter Dorm comparison views under `target/` |
| `--map-preview <id\|name>` | Capture `target/map-<id>.png` for any imported map |
| `--fx-preview` | Run a 180-frame step and slide particle preview |

Pre-export all 67 maps at once with:

```powershell
uv run --no-project --with UnityPy==1.25.4 --with numpy python importers/import_map.py --all
```

## Testing & verification

```powershell
cargo fmt --all -- --check
cargo test --release -- --include-ignored --test-threads=1
cargo test --release --test sim -- --nocapture
```

`tests/sim.rs` runs deterministic headless physics checks verifying walk speed, sprint speed, stop time, jump apex and airtime across render rates, slide boost, ice surfaces, ladder climbing, water drag, and push recovery.

## Using the player controller as a library

The core physics controller, camera shake, and settings live in the `fps_controller` library crate (`source/lib.rs`):

```rust
use fps_controller::player::controller::*;
use fps_controller::settings::SettingsPlugin;

app.add_plugins((
    DefaultPlugins,
    PhysicsPlugins::default(),
    FpsControllerPlugin,
    SettingsPlugin,
));

let player = commands
    .spawn(player_bundle(FpsTuning::default(), Vec3::new(0.0, 3.0, 0.0)))
    .id();
commands.spawn((
    Camera3d::default(),
    Transform::default(),
    FpsCamera::new(player),
));
```

- **World markers**: `Surface::Ice` / `Surface::IceButNotThatIcy` on ground colliders; `Water` + `Sensor` for sea zones; `Ladder` + `Sensor` (origin centered, `-Z` facing away from the wall); `PlayerLayer` on other players. Keep stacked ground colliders at least `0.5 m` apart because speculative contacts match the original game.
- **Hazards & shakes**: `push_player`, `bounce_player`, `reset_player`, `push_shake`, `damage_shake`, `gun_shake`, and `shake_camera(ShakePreset::HEAVY)`.
- **Messages**: `Footstep`, `Landed` (with fall damage), `Jumped`, and `SlideStarted`.
