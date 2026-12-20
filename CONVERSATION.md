# CBRW Conversation Export

This file records the project conversation and decisions. Internal tool output and hidden system instructions are omitted.

## Project and reference files

**User:** I need the game files for Crab Game because we are going to decompile and rewrite Crab Game into Rust. Movement is working, and we need the original sound and visual effects.

The game files are at `C:\Program Files (x86)\Steam\steamapps\common\Crab Game`.

The reference recording is `C:\Users\ANIMA\Videos\NVIDIA\Crab Game\Crab Game 2026.12.20 - 12.20.44.05.mp4`.

**User:** Double-check that the movement system is perfect like the original, then make the game look like the recording. The target is a sandbox where I can run around the dorm map.

**User:** Compare the Rust build side by side with the recording and get the lighting, shadows, bloom and HUD as close to 1:1 as possible.

**User:** Focus on the snow texture, shadow distribution and bloom falloff, then compare them side by side again.

**User:** Focus on making the rendering system very similar so things look exact.

## Implementation work

The Rust project was expanded with a Bevy dorm sandbox, original movement behavior, imported effects, material maps, custom snow and surface shading, lighting, bloom, shadows, HUD elements and comparison captures.

The renderer now reads original material properties such as glossiness, metallic weight, specular response, normal maps, height maps and occlusion maps. The dorm surface shader applies bounded parallax and lighting adjustments for snow, brick, tile and marble surfaces.

The preview produces comparison views for the opening, bunks, doorway, snowball, ceiling and screen angles. The interactive comparison page is at `target/compare.html`.

The release build passed the movement and gameplay checks, including pickup, throwing and ready-display checks. The comparison captures showed closer ceiling shadows, ramp shading, material response, doorway lighting and snow detail. Unity and Bevy still have renderer-specific differences in contact shadows, gamma response and bloom.

## GitHub repository

**User:** Make a GitHub repository called `CBRW` using this folder for the source.

The folder was initialized as a Git repository, committed and pushed to [github.com/BurBaGlurbus/CBRW](https://github.com/BurBaGlurbus/CBRW). The repository was created private by default.

## Contributor guidance

**User:** How would someone contribute to making the rewrite 1:1 with Crab Game?

A contributor guide was added at `CONTRIBUTING.md`. It explains setup, local Steam asset usage, tests, rendering comparisons, source boundaries and pull request expectations. Contributors are asked to keep proprietary game binaries, extracted asset dumps, recordings and copied source code out of the repository.

**User:** What should I ask someone who messaged me to contribute?

The suggested message asks the contributor to choose a subsystem, read `CONTRIBUTING.md`, build locally, run the tests, provide before-and-after evidence for visual work and avoid committing proprietary assets.

**User:** Put actual instructions in `CONTRIBUTING.md` for pointing an agent at the project so it contributes toward a 1:1 rewrite, and add an `AGENTS.md`.

`CONTRIBUTING.md` now includes a mission statement and an agent workflow. `AGENTS.md` contains repository-level instructions covering measurement, focused changes, tests, rendering comparisons, documentation, priorities, proprietary asset boundaries and pull request standards.

## Portable build script

**User:** `build.bat` should work universally, not only on my setup.

`build.bat` was updated to use the checkout directory and the current user’s normal Rust installation. It no longer contains a fixed username or drive path. It supports:

```bat
build.bat
build.bat run
build.bat test
```

`build.bat test` was verified successfully with all movement tests passing. The Steam installation can be selected with `CRAB_GAME_DIR`.

## Current repository state

The latest pushed commit makes the Windows build script portable. The working tree is clean and the repository is connected to the `origin` remote.

