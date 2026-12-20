# fps_controller

See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, testing, rendering comparison and pull request guidance.

A rigidbody first-person controller for **Bevy 0.20** and **Avian 0.8** physics,
that follows Crab Game's player controller rule for rule. The logic and numbers were
read out of the game with Ghidra; `NOTES.md` maps each game function to the Rust code.

## Run the winter dorm

Run `build.bat run` or `cargo run --release` from any Windows checkout. The
batch file resolves its own project directory and uses Rust from the normal
system PATH or the current user's `%USERPROFILE%\.cargo\bin`. Click to capture
the mouse.
Use WASD to move, Left Shift to sprint, Space to jump and C to crouch or slide.
Push into a bunk ladder to climb. R returns you to the opening view. Esc releases the mouse.
Press E near the pedestal to toggle the ready display or near a snowball pile to
pick up a snowball. Left click throws it. This is a solo sandbox. The health
indicator stays at 100 and ready status does not start a match.

`import_dorm.py` uses UnityPy, NumPy and Pillow to read the winter level and
write local render and physics data under `target/dorm`. The game uses uv for
the initial import. Leave the project and Steam install in place when running the exe.
After changing libraries, remove both `target/dorm` and `target/movement.fx`
to force a refresh. Run `cargo run --release -- --dorm-preview` to capture
six views under `target` fitted to the supplied recording. In clip order,
they are `dorm.png` (opening), `bunks.png` (7.5 s), `door.png` (12.5 s),
`snowball.png` (15 s), `ceiling.png` (18.5 s) and `screen.png` (19.5 s).
The preview sets the sign to green during the screen pose and restores
it before testing interaction. A seventh capture, `after-throw.png`,
checks that the empty inventory stays visible briefly after throwing.

The demo reads the local Steam install at
`C:\Program Files (x86)\Steam\steamapps\common\Crab Game`.
For another library, set `CRAB_GAME_DIR` to the folder containing `Crab Game.exe`.
On the first launch, install [uv](https://docs.astral.sh/uv/) if needed.
The demo runs `import_fx.py` through uv with UnityPy 1.25.4. This may download
Python dependencies. It stores decoded PCM and mesh data in the ignored
`target/movement.fx`. The demo checks the four source files at startup
and rebuilds the cache when they or the importer have newer timestamps.
Delete the cache to force an import after switching Steam libraries.
The importer uses object IDs from the supplied build and may need changes after updates.

```
cargo run --release
```

Use `cargo run --release -- --fx-preview` for a 180-frame step and slide preview.
Use `cargo run --release -- --controller-only` to skip the Steam dependency and effects.
After importing, run `cargo test --release -- --include-ignored --test-threads=1`
to include the local audio and particle checks.

## Movement test level

Use `cargo run --release -- --test-level` for the original diagnostic scene.
Its floor is marked as grass. Other test surfaces and the dorm use wood sounds.
Steps and jumps emit the imported smoke mesh. Only damaging falls trigger
the fall clip. The slide loop follows the controller's volume envelope.
Particle dynamics and audio mixing are approximations.

Click to grab the mouse, then press Esc to release it.
The game's default keys: WASD to move, Left Shift to sprint, Space to jump, C to crouch
(hold; crouch while fast to slide). P pushes you backwards to try the push and its camera shake. Change them in the `FpsSettings` resource
(`hold_crouch = false` makes C a toggle, like the game's setting).

The level has crates, ramps at 15, 35 and 60 degrees, a low ceiling to test
crouch blocking, an ice platform, a light-ice platform, a ladder and a water pool.
A readout in the corner shows speed, ground state, surface mode, ladder and water.

## Use it in your own game

```rust
use fps_controller::controller::*;

app.add_plugins((DefaultPlugins, PhysicsPlugins::default(), FpsControllerPlugin));

let player = commands.spawn(player_bundle(FpsTuning::default(), Vec3::new(0.0, 3.0, 0.0))).id();
commands.spawn((Camera3d::default(), Transform::default(), FpsCamera::new(player)));
```

World markers:

- `Surface::Ice` / `Surface::IceButNotThatIcy` on ground colliders (the game's tags).
- `Water` with a `Sensor` collider (the game's sea zone: drag 1, slow swimming, no jumping).
- `Ladder` with a `Sensor` collider; its forward (-Z) faces away from the wall and its origin sits at the middle.
- `PlayerLayer` on other players' bodies (the game's Player layer).

Keep stacked ground colliders at least half a metre apart or make them one collider:
the body uses speculative contacts like the game, and at speed it touches both.

Hazards: `push_player`, `bounce_player` (both shake the camera like the game),
`reset_player`. Camera shakes: `push_shake`, `damage_shake`, `gun_shake`,
`shake_camera(ShakePreset::HEAVY)`; `FpsSettings::camera_shake` turns them off.
Messages: `Footstep`, `Landed` (with the fall damage the game would deal), `Jumped`, `SlideStarted`.
`FpsController::dead = true` stops the movement like the game's dead flag.

Every raw game value is a field on `FpsTuning`, stored as the game stores it.

## Headless check

```
cargo test --release --test sim -- --nocapture
```

This runs the physics without a window and prints walk speed, sprint speed,
stop time, jump height, slide speeds, ice, ladder, water and push behaviour.

## Layout

- `src/controller.rs` is the plugin, components and the per-tick logic.
- `src/shake.rs` is MilkShake's shake and Unity's `Mathf.PerlinNoise`, with the game's presets.
- `src/capsule_mesh.rs` holds the vertices of Unity's capsule mesh (the player collider's source).
- `src/main.rs` is the test level and the readout.
- `tests/sim.rs` is the headless simulation.
