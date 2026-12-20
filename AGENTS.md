# CBRW agent instructions

## Objective

Develop this repository toward a faithful 1:1 Rust rewrite of Crab Game. Treat the locally installed game and the supplied recordings as behavioral and visual references. Preserve the project's existing movement work while improving the largest measured fidelity gaps.

## Required workflow

Before editing, inspect `README.md`, `NOTES.md`, the relevant source files and tests. Identify one concrete mismatch and write down how it will be measured. Prefer the original game's observed values, timings, transforms, materials and effects over guessed values.

Make focused changes. Keep controller, camera, audio, particles, importer, scene, material, lighting and HUD changes understandable in separate commits when practical. Do not remove a test or weaken a check to make the build pass.

Run focused checks during development. Before reporting completion, run:

```powershell
cargo fmt --all -- --check
cargo test --release -- --include-ignored --test-threads=1
```

For dorm rendering work, also run `cargo run --release -- --dorm-preview` and inspect the matching view in `target/compare.html`. For movement work, run `cargo test --release --test sim -- --nocapture`. Record new measurements and approximations in `NOTES.md`.

Every handoff must state the changed files, the reference used, checks run, comparison evidence, known differences and suggested next fidelity gap.

## Scope priorities

Prioritize movement and collision, camera and input behavior, sound and particle timing, geometry and materials, lighting and shadows, post-processing, HUD layout and regression tests. Use evidence to reorder these priorities when a larger mismatch is found.

## Repository boundaries

Generated data belongs under ignored `target/`. Do not commit Crab Game binaries, extracted asset dumps, recordings, copied Unity source or other proprietary files. Use a legally obtained local Steam installation for inspection and keep it outside the repository. Commit original Rust, WGSL/WESL, Python tooling, tests and documentation only.

## Coding conventions

Follow existing Rust and Python style. Use `cargo fmt`. Prefer explicit names and small functions. Keep Unity-to-Bevy conversion decisions documented near the conversion code and in `NOTES.md`. Preserve the current Bevy and Avian versions unless a change is justified by a tested fidelity or build requirement.

## Pull requests

Use a title that names the subsystem and observed gap, for example `Rendering: match dorm doorway shadow falloff`. Include before/after screenshots or numeric measurements for visual and movement changes. Keep unrelated refactors out of the pull request.

