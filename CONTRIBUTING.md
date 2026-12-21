# Contributing to CBRW

CBRW is a Rust and Bevy recreation of Crab Game focused on matching the original movement, audio, effects and winter dorm rendering. Contributions that improve measured fidelity are especially useful.

## Mission for a coding agent

Point your coding agent at the repository root and give it this mission:

> Continue the CBRW rewrite toward 1:1 Crab Game behavior and presentation. Inspect the existing Rust implementation before changing it. Compare the result with the locally installed game and supplied reference footage when relevant. Work on one measurable subsystem at a time, preserve working behavior, add or update regression tests, run the required checks, and report the evidence for the change. Do not invent missing values when they can be measured from the reference. Keep proprietary game files local and commit only original source, permitted assets, tests and documentation.

The agent should follow this loop for every task:

1. Read `README.md`, `NOTES.md`, the relevant source files and existing tests.
2. State the specific fidelity gap being addressed and identify the reference used to measure it.
3. Make the smallest complete change that closes that gap. Keep movement, rendering, effects and import changes separated when possible.
4. Run focused tests while iterating, then run `cargo fmt --all -- --check` and `cargo test --release -- --include-ignored --test-threads=1` before handing off.
5. For visual work, run `cargo run --release -- --dorm-preview`, inspect the matching comparison view, and include before/after captures or a written measurement.
6. Update `NOTES.md` when a value, source observation or Unity-to-Bevy approximation is added.
7. Summarize changed files, tests, comparison evidence, known differences and useful next tasks.

The long-term priority order is faithful movement and collision, camera and input behavior, sound and particle timing, scene geometry and materials, lighting and shadows, post-processing, HUD layout, and regression coverage. An agent may choose another order when its measurements show a more important mismatch, but it should explain that choice in the pull request.

Use an issue or pull request title that names the subsystem and the observed gap, such as `Rendering: match dorm doorway shadow falloff`. Do not make broad rewrites, remove tests to make a build pass, or replace comparison evidence with visual guesses.

## Getting started

1. Fork the repository and clone your fork.
2. Install the stable Rust toolchain and [uv](https://docs.astral.sh/uv/).
3. Install Crab Game through Steam, or set `CRAB_GAME_DIR` to a folder containing `Crab Game.exe`.
4. Build and run the sandbox with `build.bat run` or `cargo run --release`.

`build.bat` is project-relative and does not depend on the maintainer's drive,
username or Steam library path. Use `build.bat` to compile, `build.bat run` to
launch the sandbox, and `build.bat test` to run the headless movement suite.

The importer reads the local game installation and writes generated data into `target/`. Generated files, Steam files and captured media are ignored and should not be committed.

## Before opening a pull request

Run the formatting check and tests.

```powershell
cargo fmt --all -- --check
cargo test --release -- --include-ignored --test-threads=1
```

For rendering changes, also run `cargo run --release -- --dorm-preview`. Include a short description of the comparison view you checked and attach before/after screenshots when the change affects lighting, materials, shadows, bloom or HUD layout.

For movement changes, run `cargo test --release --test sim -- --nocapture` and describe which original behavior or measurement the change targets. Keep raw measurements and source observations in `NOTES.md`.

## Where changes belong

- `source/player/controller.rs` contains movement, collision, noclip, and surface behavior.
- `source/player/shake.rs` contains camera shake and noise behavior.
- `source/player/capsule_mesh.rs` contains the Unity capsule collider mesh.
- `source/settings/config.rs` and `source/settings/ui.rs` contain settings state, engine sync, persistence, and the 5-tab Settings UI.
- `source/sound/mod.rs` contains shared PCM decoding, UI click SFX, and menu audio handles.
- `source/effect/movement.rs` contains imported movement audio and smoke particle effects.
- `source/ui/menu.rs` contains the Main Menu (`level0`) scene, character preview, snow, and TMP SDF text renderer.
- `source/world/dorm/` (`mod.rs`, `hud.rs`, `surface.wesl`) contains the winter Dorm scene, HUD, and relief shader.
- `source/world/test_level.rs` contains the diagnostic movement test level.
- `source/map/explorer.rs` contains the universal 67-map loader, picker UI, Pause Menu, and live HUD.
- `importers/` (`import_menu.py`, `import_dorm.py`, `import_map.py`, `import_fx.py`) converts data from the local Unity installation into `target/`.
- `tests/sim.rs` contains deterministic movement checks.

Prefer small, focused pull requests. Explain the evidence for a fidelity change, keep unrelated formatting changes out of the diff, and update tests or notes when behavior changes. Do not commit proprietary Crab Game binaries, decoded asset dumps, recordings or copied source code. Contributors should work from a legally obtained local installation and submit original code or permitted assets.

## Issue and pull request ideas

Useful contributions include frame-by-frame comparisons, controller measurements, Unity-to-Bevy material calibration, shadow and bloom tuning, missing sound or particle mappings, cross-machine build fixes, and regression tests for movement edge cases.

