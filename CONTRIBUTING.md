# Contributing to CBRW

CBRW is a Rust and Bevy recreation of Crab Game focused on matching the original movement, audio, effects and winter dorm rendering. Contributions that improve measured fidelity are especially useful.

## Getting started

1. Fork the repository and clone your fork.
2. Install the stable Rust toolchain and [uv](https://docs.astral.sh/uv/).
3. Install Crab Game through Steam, or set `CRAB_GAME_DIR` to a folder containing `Crab Game.exe`.
4. Build and run the sandbox with `build.bat run` or `cargo run --release`.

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

- `src/controller.rs` contains movement, collision and surface behavior.
- `src/shake.rs` contains camera shake and noise behavior.
- `src/effects.rs` contains imported audio and particle effects.
- `src/dorm.rs` and `src/dorm/surface.wesl` contain the dorm scene and renderer.
- `src/dorm/hud.rs` contains the dorm HUD.
- `import_dorm.py` and `import_fx.py` convert data from the local Unity installation.
- `tests/sim.rs` contains deterministic movement checks.

Prefer small, focused pull requests. Explain the evidence for a fidelity change, keep unrelated formatting changes out of the diff, and update tests or notes when behavior changes. Do not commit proprietary Crab Game binaries, decoded asset dumps, recordings or copied source code. Contributors should work from a legally obtained local installation and submit original code or permitted assets.

## Issue and pull request ideas

Useful contributions include frame-by-frame comparisons, controller measurements, Unity-to-Bevy material calibration, shadow and bloom tuning, missing sound or particle mappings, cross-machine build fixes, and regression tests for movement edge cases.

