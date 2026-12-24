# Contributing to CBRW

CBRW is a Rust and Bevy recreation of Crab Game focused on matching the original movement, audio, effects and winter dorm rendering, and on playing online with the original's own protocol. Contributions that improve measured fidelity are especially useful.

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

## Packing a release

`.\package.ps1 -Version v1.0.0` builds `target/CBRW-v1.0.0-windows.zip`, which runs on PCs without Rust, uv or this checkout. Try the zip in a folder outside the checkout before you upload it: `source/files.rs` decides which importers and data a copy uses.

## Before opening a pull request

Run the formatting check and tests.

```powershell
cargo fmt --all -- --check
cargo test --release -- --include-ignored --test-threads=1
```

For rendering changes, also run `cargo run --release -- --dorm-preview`. Changes of light or materials also need `cargo run --release -- --hidden --light-preview`, which compares 44 plates with the original's formulas and fails when one is off. Include a short description of the comparison view you checked and attach before/after screenshots when the change affects lighting, materials, shadows, bloom or HUD layout.

For movement changes, run `cargo test --release --test sim -- --nocapture` and describe which original behavior or measurement the change targets. Keep raw measurements and source observations in `NOTES.md`.

For online play, run the tests `net`, `net_session`, `net_host`, `online`, `online_modes` and `online_doors`, and look at the change with `cargo run --release -- --lobby-preview --demo-mode <number>`, which needs neither Steam nor other people. After larger changes let `cargo run -- --demo-monkey 15` run beside your work: it plays at random and stops at the first panic. Try it on Steam only in a private lobby with people who agreed to it. Hosts of the original ban automatically for some packets (see "What a guest has to know" in `NOTES.md`); never remove the checks that keep this client from sending them, and never make it pass for an unchanged original.

## Where changes belong

- `source/player/controller.rs` contains movement, collision, noclip, and surface behavior.
- `source/player/shake.rs` contains camera shake and noise behavior.
- `source/player/capsule_mesh.rs` contains the Unity capsule collider mesh.
- `source/settings/config.rs` and `source/settings/ui.rs` contain settings state, engine sync, persistence, and the 5-tab Settings UI.
- `source/sound/mod.rs` contains shared PCM decoding, UI click SFX, and menu audio handles.
- `source/sound/loudspeaker.rs` mixes all sounds and follows the sound device that the system uses. `source/sound/placed.rs` contains sounds that have a place in the world, `filters.rs` and `reverb.rs` what rooms and walls do to them, and `listener.rs` what water does.
- `source/effect/movement.rs` contains imported movement audio and smoke particle effects.
- `source/effect/particles/` runs Unity's particle systems and trails, `source/effect/curve.rs` its curves.
- `source/ui/menu.rs` contains the Main Menu (`level0`) scene and TMP SDF text renderer, `snow.rs` and `song.rs` its snow and its music. The figure in it is `source/lobby/figures/menu.rs`, and the page to choose what to wear `source/lobby/inventory/`.
- `source/ui/caption.rs` and `source/ui/writing.rs` draw the texts of windows and of signs in the world, and `source/ui/copies.rs` makes the smaller copies of pictures.
- `source/ui/fade.rs` contains the black curtain between two scenes. It opens when nothing in the new one is missing any more, which `source/ui/shaders.rs` knows.
- `source/world/dorm/` contains the winter Dorm: its scene and light (`mod.rs`), what the rounds switch in it (`round.rs`), the board, the button and the HUD.
- `source/world/test_level.rs` contains the diagnostic movement test level.
- `source/map/explorer.rs` contains the picker UI for all 67 maps, Pause Menu, and live HUD.
- `source/map/scene.rs` puts an imported map into the world. `paint.rs`, `shield.rs`, `sky.rs`, `water.rs` and `grass.rs` contain its materials, `air.rs` its snow and dust, `screen.rs` its films, and `sounds/` what is heard there.
- `source/light/` contains Unity's light and fog, which every material ends with (`finish.wesl`), and `source/shadow/` the shadows of the sun. `source/effect/picture/` contains what is done to the whole picture afterwards. A new material ends with `light::finish`, its textures hold colours as they are written (no sRGB format), and a new camera is `picture::camera(Lens::...)`.
- `source/net/` contains the network protocol without any of the game around it: packets (`packet.rs`), Steam (`steam.rs`), a player's side (`client.rs`, `session.rs`, `round.rs`) and the host's side with the rules of all modes (`host/`). Positions keep Unity's axes here.
- `source/voice/` contains the voice chat without any of the game around it: its messages (`wire.rs`), who takes part (`session.rs`), the own microphone (`microphone.rs`, `clean.rs`), Opus (`speech.rs`) and the voices of the others (`playback.rs`). No test and no automatic run may open a real microphone; `Microphone::pretend` stands in for it.
- `source/online/` connects that protocol to the running game: bodies, items, attacks, the camera, and the moving parts of every mode (`modes/`). It needs no window, so the tests can run it.
- `source/lobby/` contains what is seen and heard of online play: windows, HUD (`hud/`), figures (`figures/`), effects and music (`effects/`), the stand-in for Steam (`demo.rs`), the tour (`preview.rs`), the random player (`monkey.rs`) and what automatic runs log about their frames (`pace.rs`).
- `importers/` (`import_menu.py`, `import_dorm.py`, `import_map.py`, `import_fx.py`, `import_models.py`, `import_online.py`) converts data from the local Unity installation into `target/`. The `map_*.py` files read the rules, signs, sky, grass, air, screens, doors and sounds of a map, the `unity_*.py` files Unity's formats. `check_sky.py` compares pictures of the sky with the game's files.
- `tests/sim.rs` contains deterministic movement checks. `tests/net*.rs` play whole games between a host and up to seven players in one process, `tests/online*.rs` run the game's schedules without a window.

Prefer small, focused pull requests. Explain the evidence for a fidelity change, keep unrelated formatting changes out of the diff, and update tests or notes when behavior changes. Do not commit proprietary Crab Game binaries, decoded asset dumps, recordings or copied source code. Contributors should work from a legally obtained local installation and submit original code or permitted assets.

## Issue and pull request ideas

Useful contributions include frame-by-frame comparisons, controller measurements, Unity-to-Bevy material calibration, shadow and bloom tuning, missing sound or particle mappings, cross-machine build fixes, and regression tests for movement edge cases.

