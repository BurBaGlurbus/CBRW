# Using the player controller as a library

[Back to the README](../README.md)

The core physics controller, camera shake, settings, and everything of online play that needs no window (`net`, `online`, `voice`) live in the `fps_controller` library crate (`source/lib.rs`):

```rust
use fps_controller::player::controller::*;
use fps_controller::settings::SettingsPlugin;

app.add_plugins((
    DefaultPlugins,
    physics_plugins(),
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

- **World markers**: `Surface::Ice` / `Surface::IceButNotThatIcy` on ground colliders; `Water` + `Sensor` for sea zones; `Ladder` + `Sensor` (`-Z` facing away from the wall; below its origin one always climbs); `PlayerLayer` on other players. Keep stacked ground colliders at least `0.5 m` apart because speculative contacts match the original game.
- **Hazards & shakes**: `push_player`, `bounce_player`, `reset_player`, `push_shake`, `damage_shake`, `gun_shake`, and `shake_camera(ShakePreset::HEAVY)`.
- **Messages**: `Footstep`, `Landed` (with fall damage), `Jumped`, and `SlideStarted`.
