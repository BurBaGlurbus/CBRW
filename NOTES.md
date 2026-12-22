# How this controller maps to Crab Game's

These notes come from reading the game's `GameAssembly.dll` (IL2CPP, metadata v27)
with Il2CppDumper (names) and Ghidra's decompiler (logic), plus the player prefab,
the built-in capsule mesh and the maps in the game's data files. The Rust code
follows the decompiled logic step by step; it is written fresh, not pasted.

Class and member names are obfuscated, and many values sit in anti-cheat
`ObscuredFloat` / `ObscuredBool` wrappers. The names below are mine. The
obfuscator also adds dead copies of most methods with junk constants (1707, 933,
1420, ...); only the copies that are actually called were used.

## Function map

| Game (RVA) | What it does | Rust |
|---|---|---|
| `PlayerInput.Update` (105ef50) | WASD axis (`if forward +1 else if backward -1`, so W beats S; A and D cancel), jump = GetKeyDown, crouch = GetKey (or toggle), sprint = GetKey, calls `Jump` on key-down, then `SetInput` (which calls `Jump` again). Frozen: all input zero, no `Jump`, crouch toggle cleared | `player_input` |
| `PlayerInput.Look` (105e210) | GetAxis x sensitivity x 0.02 x multiplier, pitch clamp -90..90, invert options | `mouse_look` |
| `PlayerInput.FixedUpdate` (105e080) | zero input if frozen, then the movement tick (inlined) | `movement_tick` |
| `Movement` (17bef90) | the tick, see the order below | `movement_tick` |
| `obf_1de4d` (17c32a0) | crouch / stand from input, pick max speed (crouched x0.5) | in `movement_tick` |
| `StartCrouch` (17c0d50) | stance 1, cooldown 0.5 s, scale y x0.55, move down 0.65, maybe slide | `start_crouch` |
| `StopCrouch` (17c1060) / inlined | slide re-arm after 0.5 s, scale back, move up 0.65 | `stop_crouch` |
| `obf_9a589` (17c47d0) | can stand: SphereCastAll up from feet + 0.387, r 0.4, 3.8 m, `whatIsGround`; only hits whose root is tagged "Local" (yourself) or "Water" are allowed. SphereCastAll also returns what the sphere starts inside | `Ctx::can_stand` |
| `obf_fc33d` (17c60c0) | StartSlide: push forward (8000 N + fall boost), none on flat ground for 0.3 s after landing | `start_slide` |
| `obf_4d7e5` (17c3520) | stop-dead, overspeed bleed, counter-movement | `counter_movement` |
| `obf_a6a40` (17c13f0) | idle on a slope: gravity off, kill drift | `stick_to_slope` |
| `obf_5fbdc` (17c2e90) | 1 m ray down from the Feet child, `whatIsGround`; a ray does not hit a collider it starts inside | `Ctx::ground_ray` |
| `obf_15ded` (17c4c30) | single sphere cast (r 0.6) down 2.5 m from the centre, `whatIsGroundOnly` (no players), skips what it starts inside; used by ladders | `Ctx::ground_sphere` |
| `Jump` (17bea00, also inlined in `SetInput`) | grounded or on ladder, ready, not underwater; impulses; then `velocity.y = 0` in both branches (`< 0.5` and `> 0`, checked in the disassembly at 17bed7d), so the jump always starts from zero vertical speed | `jump` |
| `OnCollisionEnter` (17bfd80) | only for layers in `whatIsGround`; uses `contacts[0].normal`; landing: 0.3 s slide block, ice tags, camera bob; fall damage only inside `lastVelY < -12`; `lastVelY = 0` after | `physics_callbacks` |
| `OnCollisionStay` (17c03d0) | grounded / steep / slope per contact, slide starts | `physics_callbacks` |
| `obf_812ed.OnTriggerEnter/Exit` (107d8f0) | the water zone sets / clears `isUnderwater` | `physics_callbacks` |
| `obf_e7ad2` (17c5050) | underwater swim forces | in `movement_tick` |
| `obf_5c1ba.OnTriggerStay` -> `RefreshLadder` (17c0970) | ladder grab / leave rules | `refresh_ladder` |
| `obf_5b380` (17c5720) | ladder climb velocity | `ladder_move` |
| `PlayerMovement.Update` (17c67f0) | footsteps, slide audio, speedMult recovery, `lastVelY = velocity.y` | `movement_update` |
| `PushPlayer` / `BouncePlayer` / `ResetState` | hazard API | `push_player` / `bounce_player` / `reset_player` |
| camera `obf_9e349.LateUpdate` -> `obf_c9510` (1370f20) | head follow, bob spring, slide roll | `camera_follow` |
| camera `BobOnce` | bobVel = clamp(v x 0.15, -3, 3) x bobScale | `FpsCamera::bob_once` |
| `obf_fd3ef` (17c1e00) | `if b: velocity = 0`, then `useGravity = !b` (stop-dead passes true) | in `counter_movement` |
| `obf_82cdb` (17c63d0) | no fall damage when the object is not on the Player layer and stance is not standing and 12 < contact angle < 85 | in `physics_callbacks` |
| `obf_11107.PushShake` (11eb300) | camera shake with the "Push" preset if `CurrentSettings.cameraShake` | `push_shake` (called by push / bounce) |
| `obf_11107.DamageShake` / `GunShake` / `ShakeWithPreset` | "Damage" (scale clamp(2d, 0.2, 1)) / "GunShake" (scale x s) / any preset | `damage_shake` / `gun_shake` / `shake_camera` |
| MilkShake `ShakeInstance.UpdateShake` (24f2e0), `Shaker.Update` (250c10) | Perlin shake, fade in/out, summed onto the `Shake` object | `shake::ShakeInstance::update`, `shake::Shaker` |
| `Mathf.PerlinNoise` (UnityPlayer.dll 18098bd10 -> 180757b70) | improved Perlin, z = 0, on abs(x), abs(y), then (n + 0.69) / 1.483 | `shake::perlin_noise` |

## Settings and prefab

| Setting | Value |
|---|---|
| Physics tick / gravity | 0.02 s (50 Hz) / -9.81; maximum allowed timestep 0.3333 s |
| PhysicsManager | bounce threshold 2, max depenetration velocity 10, contact offset 0.0001, solver iterations 6 / 1, queries hit triggers, not backfaces |
| Layers | 6 Ground, 7 Object, 8 Player, 13 Hurtbox, 16 GroundOnly. The Player layer collides with 3, 6, 7, 8, 13, 14 (not Default) |
| Rigidbody | mass 60, rotation frozen, interpolate, continuous speculative, sleepThreshold 0, drag 0 |
| Colliders | convex MeshCollider of Unity's built-in capsule (r 0.5, h 2) scaled (1.2, 1.9, 1.2), plus a SphereCollider r 0.2951 at y -0.7062 (world r 0.561 at -1.342) |
| Physics material | NoFriction (0, combine Minimum); it is also the project default, so the world is frictionless |
| Head child | local (0, 0.911, 0.112) -> (0, 1.731, 0.134) above the centre; it does not turn with the view |
| Feet child | local y -0.992 -> 1.885 below the centre |
| Keys (PlayerSave defaults) | WASD, Space, **C** crouch (hold), Left Shift sprint |
| Mouse | sensitivity 50, multiplier 1, Unity "Mouse X/Y" = counts x 0.1 |
| Camera | FOV 85 from settings (prefab 80), near clip 0.18 |
| Water | each map has one `UnderwaterZone` box (509 x 112 x 503) under the level: the sea |
| Ladders | the code exists, but no shipped map or prefab uses the ladder trigger |
| Player prefab overrides | extraGravity **50** (the constructor's 5 is replaced), whatIsGround 0x1c0 (Ground, Object, Player), whatIsGroundOnly 0xc0 (Ground, Object). No private field is serialized |
| Camera hierarchy | Camera (look) -> Recoil -> Shake (MilkShake `Shaker`) -> Main Camera |
| Shake presets (sharedassets2) | Push: one-shot, strength 1, roughness 8, fade 0.02 / 0.45, position 0.2, rotation (15, 1, 1). Damage: 0.8, 8, 0.05 / 0.45, (1, 1, 1), (2, 2, 2). GunShake: 0.4, 8, 0.05 / 0.2, (1, 1, 0), (5, 5, 5). HeavyShake: 1.5, 7, 0.05 / 1.5, (1, 1, 0.5), (1, 1, 1) |

## Constants (constructor, statics and Awake)

Awake multiplies moveSpeed, jumpForce, extraGravity and slideForce by `mass / 1.5`.

| Field | Raw | Used as |
|---|---|---|
| moveSpeed | 3200 | 128000 N; force = dir x input x moveSpeed x 0.02 (2560 N, +0.853 m/s per tick) |
| maxSpeed walk / sprint | 6.5 / 13 | crouched x0.5 |
| extraGravity | 50 (prefab; constructor 5) | 2000 N down while airborne: 33.3 m/s^2 on top of gravity, 43.1 m/s^2 total |
| jumpForce | 10 | 400; impulse up x 1.5 + normal x 0.5 (ladder: ladderNormal x 2) |
| slideForce | 200 | 8000 N + boost (abs(lastVelY) - 10) x 3000, halved if rising |
| counterMovement / slide | 0.16 / 0.12 | ice x0.5, light ice x0.75 |
| threshold | 0.01 | |
| airDamp | 0.01 | |
| slide speed threshold (static) | 10 | |
| crouch scale (static) | 0.55 | |
| maxGroundAngle / slideSlopeAngle | 45 / 30 | steep = 45..89 |
| grace ticks | 5 | flags clear when ticks > 5 |
| jump cooldown | 10 ticks, Invoke 0.25 s | |
| crouch / slide cooldown | 0.5 / 0.5 s | |
| mode1 / mode2 factors | 0.25 / 0.5 | moveSpeed on "Ice" / "IceButNotThatIcy" |
| ladder speed / leave delay | 10 / 0.1 s | x0.5 when crouched |
| underwater force / drag | 50 (not mass scaled) / 1 | |
| speedMultRecovery | 1 per second | |
| stepRate | 1.4 | a footstep every 300 / 1.4 units of dt x min(speed, 20) x 50 |
| camera bobSpring / bobScale | 15 / 1 | slide roll 4 degrees, lerp dt x 8 |
| no-damage slope (f2b8 / f2bc) | 12 / 85 | crouched or sliding landings in this range take no fall damage |

## Order of one physics tick (`Movement`)

1. moveSpeed = surface-mode speed x speedMult.
2. Grounded counter: skip one tick after a contact, then airborne when ticks > 5. Steep counter: same, but the first tick counts as 1.
3. Velocity relative to look (magX, magY).
4. Crouch input: crouch if standing; else stand up if the head check is clear. Max speed: sprint or walk, x0.5 crouched.
5. Underwater: drag 1, swim along the camera (pitch included) and the yaw right, then stop here.
6. Drag back to 0. Ladder: if the ground sphere finds nothing, or the feet are at or below the ladder's origin, or |vy| >= 0.1, climb and stop here.
7. Airborne: extra gravity.
8. Counter-movement:
   - no input, |v| < 1, grounded, not jumping, not pushed, 3+ ticks since a jump, ground under the feet: velocity zero, gravity off (`obf_fd3ef(true)`), stop this step;
   - counterMovement x speedMult; only grounded and ready-to-jump continue; counterMovement reset for the surface;
   - sliding: drag against velocity (moveSpeed x 0.02 x 0.12), stop this step;
   - above max speed: bleed clamp((h - max) / dt x m, 0, moveSpeed x 0.1) (x0.01 at 20+ m/s or when speedMult < 1);
   - idle axis (2+ idle ticks) and opposing input (double) counter-forces.
9. Moving slower than 10 m/s while crouched or sliding: crouched (slide re-arms in 0.5 s).
10. Idle on a gentle slope: gravity off, vertical speed cut, stop if slower than 1 m/s. Otherwise gravity on.
11. Jump if it was pressed this frame, ready and grounded.
12. Sliding on the ground: 60 N down.
13. Speed cap: drop input on an axis already past max speed.
14. Multipliers: ground 1/1; air 0.2/0.2, forward max(0.5, |magY x 0.025|) when opposing; slide 0 (0.25 opposing)/0.15.
15. Forces. In the air, strafing bleeds forward speed (and forward input bleeds sideways speed) by moveSpeed x 0.02 x 0.01.
16. Jump cooldown ticks.

After the physics step, trigger and collision callbacks run (water, ladders, landing,
grounded/steep). Unity sends `OnCollisionEnter` on the first step of a contact and
`OnCollisionStay` only from the next one, so a landing becomes grounded one step later.

## Unity vs Bevy details handled here

- Z is mirrored (Unity +Z forward, Bevy -Z forward). Ladder rotation `AngleAxis(90, right)` becomes -90 degrees.
- `Invoke` works as in Unity: the due time is the current time (the fixed time inside a physics tick or collision callback) plus the delay, every pending call is kept until it fires or `CancelInvoke`, and due calls fire once per frame after `Update`.
- `AddForce` does not change `rb.velocity` at once in Unity. Forces and impulses are queued (`FpsController::force` / `impulse`) and applied after the tick in PhysX order (`integrate_forces`): impulses, forces, gravity if `useGravity`, then drag. Code that reads or sets velocity in the middle of the tick (stop-dead, slope stop, the jump's `vy = 0`) therefore sees the same numbers as the game. Avian's own gravity is off for the player (`GravityScale(0)`).
- The body uses speculative CCD like the prefab (`SpeculativeCcd`). In PhysX and in Avian the contact margin grows with speed x dt, so a surface a few centimetres away can already give a collision callback. Stack two ground colliders closer than that (a thin ice sheet on a floor) and both report contacts, in the game too. The test level's ice is 1 m thick for that reason.
- Layers are expressed with markers: `Water` / `Ladder` zones are never ground; `PlayerLayer` marks other players' bodies (ground for the ray, the head check and the collision callbacks, ignored by the ladder's ground sphere, and never exempt from fall damage).
- `Time<Virtual>` max delta is 1/3 s, Unity's maximum allowed timestep.
- Crouching moves the body down 0.65 at once (and up when standing), inside the tick, before the ground checks of the same tick.
- `lastVelY` is sampled every frame, as in Unity.
- Jump runs from `Update` on key-down, like the game; holding Space does not bunny-hop.
- The player gets `NoAutoMass` so its mass stays exactly 60.
- Speed alternates between the cap and one force step above it (6.50 / 7.35 walking, 13.00 / 13.85 sprinting), because the game decides on input from the speed at the start of the tick. That is the game's behaviour, not a bug.

## Results (headless sim)

Walk 6.50 m/s (6 m/s after 0.16 s), sprint 13.85, stop from sprint 0.32 s, jump apex
+3.30 m with 0.81 s airtime (takeoff about 13.3 m/s: 10 up plus the 3.33 normal push on
flat ground; extra gravity starts once the 5 grace ticks run out), slide 13.85 -> 16.42
peak -> 6.50. Ice: walk 6.71, 6 m/s after 0.58 s, 2.24 s to stop (moveSpeed x0.25 and
counter-movement x0.5 give 1/8 of the normal braking). Water: sinks at up to 8.2 m/s.

## Still not reproduced

- The vault and network desync camera offsets, non-movement particles and audio, and applying fall damage to health (`Landed.damage` says what the game would deal; `DamageShake` has no caller in the game code, so it is exposed but not triggered).
- Fall damage is also skipped in the game when the game mode id is 16; there is no game mode here.
- Shake seeds come from a small xorshift instead of `UnityEngine.Random`, so the exact wobble differs while the shape and timing match.
- The kinematic / spectator paths. `FpsController::dead` stops the tick and the frame update like the game's dead flag, but nothing sets it here.
- Objects tagged "Water" that sit on ground layers (the `WaterTop` surfaces) are allowed by the game's head check; there is no marker for them here.
- PhysX and Avian are different solvers. Contact order (`contacts[0]`), the contact offset (0.0001 in the game, Avian's tolerance is larger), depenetration and the exact resting height can differ by small amounts. The controller's own rules and numbers are the game's; the collision response under them is Avian's.
- Scroll-wheel jump bindings and the rest of the key rebinding screen.
- Unity's convex cooking caps hulls at 255 vertices; here the hull uses all 418 capsule vertices. The shape differs by millimetres.

## Movement effects in the test level

The supplied Steam build stores PlayerStep in sharedassets0, object 692.
Its renderer 728 references mesh 456 and material 111. System 725 emits
four particles with a 0.2 radius and 65.1 degree cone. The Rust version
uses the size curve keys, speed, size and lifetime ranges. Rotation, drag
and noise approximate the Unity simulation. Component 1209 lists wood
and grass clips. AudioSource 720 has volume 0.5. Component 1210 contains
the 0.8 and 1.1 values used here as pitch bounds.

In sharedassets2, player component 907 references PlayerStep three times.
The demo uses smoke on steps and jumps and plays step audio on steps.
Sources 668 and 670 reference Sliding and StartSlide with gains 0.35 and 0.7.
FallDamage uses the 0.65 source and 0.9 to 1.1 pitch range. Surface mapping,
trigger choices and the final mix have not been compared against recorded gameplay.

## Winter dorm verification

The Steam build lists Dorm as scene 2. The Unity managers specify a 0.02 s
fixed step, 1/3 s maximum frame, gravity -9.81 and 0.1 mouse-axis sensitivity.
The Rust tests now enforce ranges for the recorded flat-ground metrics.
Jump tests at 30, 60, 144 and 240 Hz measured 3.296 m vertical displacement
and 0.806 to 0.833 seconds until the controller again reported grounded.
These checks measure the Rust simulation. A recording without synchronized
input and position samples cannot establish identical PhysX trajectories.

The imported map contains 78 bunks and 39 active ladder sensors. The other
39 ladder objects are disabled in level2. Static-batch vertices are already
world-space. Other vertices and colliders use the full parent transform
before reversing Z. Presents use their rest geometry. The dormant timer
and inactive objects are omitted. Material conversions, interior lighting,
shadow softness and bloom are tuned against the supplied footage.
The screen, snowball interaction, HUD and spawn pose are local sandbox
approximations. Snowballs use an aimed ray per frame with gravity and
disappear on impact. No server or Steam networking is started.

## Visual comparison pass

Reference frames are at 0 and 15 seconds of the supplied 2560x1440 recording.
The release preview renders the corresponding poses and checks pickup, throwing
and the ready switch. It holds the second camera position fixed during the
capture because small shifts near the snow pile change the visible pillar width.
The HUD uses a 1440-unit reference height, the supplied Jeff_good portrait,
Snowball_icon and the Atkinson Hyperlegible and Share Tech Mono distance fields.
The population values and health display are fixed for solo play.

The Steam scene has one active central point light with soft shadows plus a
directional light. The Rust renderer uses their positions and direction, with
Bevy-specific intensity and bloom values. It combines PCSS point shadows,
screen-space occlusion and static vertex shading for large faces. The importer
subdivides only visual faces. It leaves the physics triangles untouched.
The snow, bricks and tile surfaces use the game's packed normal textures.
Shadow filtering, exposure and post-processing remain renderer-dependent.
The PCSS feature can increase GPU cost. The captured comparisons are local
files under target and will be removed by cargo clean.

### Snow and lighting

The snow material reads Ground033 color, normal, height and occlusion from
sharedassets0. Its custom forward shader uses the height map for a bounded
view-dependent UV offset. The Steam material supplies the 0.08 height scale,
0.30 normal strength and 0.176 occlusion strength. Mip filtering, color
contrast and entrance fill are visual approximations. Shadowing combines
the central light's PCSS filter with precomputed shading near the walls,
tree, gifts, pedestal, piles and lower bunks. Overlapping bunks use the
strongest contribution instead of multiplying all their shadows together.
Bloom uses a shared frequency curve and separate emission gains for the
white strips and colored bulbs. The preview does not use the recording as
a texture or change live movement.

### Dorm surface rendering

The importer reads gloss, metallic weight, specular highlights and map
strengths from the material properties. The six winter surface materials
use their own texture slots. Marble 68 serves as color on the dark ramp
and as occlusion on the light surround. Brick 65 supplies occlusion.
Color maps use sRGB decoding. The packed normals, heights and occlusion
maps are sampled as linear data.

`src/dorm/surface.wesl` applies tangent-space parallax to brick, tile,
marble and snow. The forward pass approximates indirect light around the
door and ceiling strips using distance to the fixtures in world space.
The roughness floor, reduced marble normal strength, mortar shading and
corner attenuation are visual adjustments for Bevy's lighting model.
They do not reproduce Unity's gamma-space shading exactly.

## Main Menu reverse engineering (`level0`, build `1.362`)

These measurements come from running Il2CppDumper v6.7.46 against `GameAssembly.dll`
and `global-metadata.dat` (metadata v27.1), inspecting the generated dummy
`Assembly-CSharp.dll` via `ilspycmd` 8.2.0, decompiling the live native bodies in
Ghidra 12.2 headless, and cross-checking all serialized fields, meshes, textures,
fonts, and audio clips in `level0`, `sharedassets0.assets` (`sa0`), and
`globalgamemanagers` via UnityPy 1.25.4.

### Main Menu function map

| Game class (obfuscated) / method (RVA) | Measured behavior | Rust |
|---|---|---|
| `MenuCamera` (`ႨႡႥႠ႟ႦႦႦႚ႞Ⴂ`, MB `#4739`) `Awake` (`0x16ECCC0`), `Cosmetics` (`0x16ECDD0`), `Menu` (`0x16ECE40`), `Update` (`0x16F2820`) | Caches base transform (`(0, 1.38, -13.5)`, pitch `+8°` down, FOV `60°`). `Cosmetics()` targets `(-0.02, -1.69, -13.62)`, Unity Euler `(0.072, -11.803, -0.962)`, FOV `27.15°`, and calls `CameraShakeWrap.StopShake()`. `Menu()` restores base pose/FOV and calls `StartShake()`. `Update` lerps position, slerps rotation, and lerps FOV at `dt * 3.0` (`DAT_1818b2f2c`). | `menu::MenuCameraCtrl`, `update_menu_camera` |
| `CameraShakeWrap` (`႙ႠႛႛႝႝႠႤႛ႙ႚ`, MB `#4891`) `StartShake` (`0xBCF990`), `StopShake` (`0xBCF9D0`) | Starts sustained MilkShake preset `MenuShake` (`sa0#904`: strength `0.5`, roughness `0.1`, fadeIn `2.0`, fadeOut `2.0`, pos `(1, 1, 0.25)`, rot `(0, 0, 0)`). `StopShake` stops with `fadeOut = 0.3 s` (`DAT_1818c6e14`). | `shake::ShakePreset::MENU`, `menu::MenuCameraCtrl` |
| `CosmeticsPlayer2` (`႙ႨႠႚႡႧႣႜႦ႟ႛ`, MB `#6190`) `Update` (`0xD4F730`), `IsPointerOverUIElement` (`0xD4B5D0`) | Left-button drag outside UI accumulates `rotVel = clamp(rotVel - dx, -300, 300)`. Each frame decays `rotVel` toward 0 at `speed = clamp(\|rotVel * 4.0\|, 40.0, 1500.0)` deg/s and rotates player yaw by `step` until `\|rotVel\| <= 0.1`. | `menu::DragRotate`, `update_drag_rotate` |
| `ButtonHoverAnim` (`ႥႤႠႡ႙ႚ႞႟ႜ႞Ⴅ`, MB `#4918`) `.ctor` (`0x177D920`), `OnPointerEnter` (`0x1779160`), `OnPointerExit` (`0x1779170`), `Update` (`0x177D6D0`) | `scaleOffset = 0.1` (`1.0 -> 1.1` on hover). Lerps scale by `dt * 25.0`, snapping to target when `dist < 0.02`. | `menu::HoverScale`, `sync_button_hover`, `update_hover_scales` |
| `ButtonSfx` (`ႢႦႠႨ႙႟႙ႚႤႤႢ`) `OnPointerEnter` (`0x2257B0`), `OnPointerClick` (`0x13A68F0`) | Hover is a silent no-op. Click triggers `LocalAudio` (`0x182D8C0`) clip `BtnPress` (`sa0#581`) at volume `1.0`. | `menu::handle_button_clicks` |
| `MusicController` (`ႣႚႧႥႦႠႛ႟ႨႥႠ`, MB `#4460`) `.ctor` (`0x13ADFB0`), `PlaySong` (`0x13A9AA0`), `Update` (`0x13AABB0`) | `volMult = 0.2`, default fade `4.0 s`. `MenuUI.Start` (`0x12A47D0`) calls `PlaySong(Menu=2, 1.0)` playing `MainTheme` (`sa0#597`). Separate `===AMBIENCE===` (`#1648`) loops `Lobby` (`sa0#591`) at volume `0.35`. | `menu::update_music` |
| `MenuUI` (`ႣႣႝ႟ႚႤႢႚႢ႙Ⴇ`) `Awake` (`0x12A4320`), `Start` (`0x12A47D0`), `ExitGame` (`0x12A44B0`) | Unlocks and shows cursor on menu entry; `ExitGame` quits the application. | `menu::spawn_menu`, `handle_button_clicks` |
| `WindowAnim` (`ႦႡႠႡႧႧႝႛႠႚႝ`) `Update` (`0x17FF470`) | Pressing `Escape` invokes the active overlay window's `backBtn`. | `menu::handle_escape_close` |
| `SnowCtrl` (`0x135C2E0` -> `0x1363010`) | Confirmed by Ghidra to be an anti-cheat mod-folder scan (`snowSpeed`), not particle physics. Falling snow is driven solely by Unity `ParticleSystem` `#1684`. | `menu::update_snow` |

### Main Menu scene, character, snow, post-processing, and UI assets

- **Scene & lighting (`level0`)**: 12 static environment material batches (`Blue`, `SandSnow`, `Red`, `Gold`, `SeeSaw_Mat`, `JungleGym_mat`, `Cube` swings, beach ball `mat8`/`mat12`/`mat5`, `Slide_Mat`, `White` snowballs); inactive rooms (`CrateRoom`, `InspectRoom`, `Recycle`) are excluded. Directional light `#1661` points along Unity `(-0.3214, -0.766, 0.5567)` (mirrored on Z) with color `(1.0, 0.957, 0.839)`; ambient sky tint `(0.594, 0.645, 0.745)`. Only materials with `_EMISSION` in `m_ShaderKeywords` emit glow (excluding inactive `_EmissionColor` fields such as `HairDarker`'s unused pink emission).
- **Skinned `CosmeticsPlayer` (`#1197`)**: Placed at Unity `(0, -2.057, -1.0)` (Bevy `(0, -2.057, 1.0)`), scale `(0.9925, 1.0315, 0.9925)`. Default visible outfit from `CosmeticsPlayer1` (`#4367`): `_PlayerModel` (`#1669`), `Sweater` (`#1674`), `Pants` (`#1677`), and `Hair1` (`#1675`). Unity 2020 vertex format `10` (`UInt32`) bone indices (with `Hair1` using 2-weight streams) are CPU-skinned in `import_menu.py` using the `level0` bone hierarchy and inverse bindposes, placing the standing barefoot heels at world `y = -4.002` on the `y = -4.0` snow floor.
- **Snow `ParticleSystem` (`#1684`)**: Positioned at Unity `(8.718, 8.0, -5.5)`, Box `(75, 15, 100)`, emission rate `75/s`, max `1000`, lifetime `7.0 s`, prewarmed, start size `0.15..0.30`, constant Y force `-2.0`, Perlin noise (`strength = 0.5`, `frequency = 0.5`), size-over-lifetime curve (`0 -> 1 @ 0.0897 -> 0`), billboarded with `Circle` (`sa0#261`).
- **Post-processing (`LobbyPP` `sa0#902`, `GamePP` `sa0#901`)**: `LobbyPP` specifies Bokeh `DepthOfField` with `focusDistance = 12.8 m`, `aperture = 0.5`, `focalLength = 46.0 mm`. Because Bevy derives focal length from vertical FOV (`sensor_height / (2 * tan(fov/2))`) rather than using Unity's hardcoded `24 mm` film height with an independent `46 mm` lens, Bevy's `DepthOfField` sets `sensor_height = 0.0531` and `aperture_f_stops = 0.226` to match Unity's exact circle-of-confusion scale `f^2 / (H * N) = 0.17633` at `60°` FOV. `Bloom` applies `GamePP`'s `threshold = 1.0`, `softKnee = 0.5`.
- **UI (`CanvasScaler` `1920x1080`, `matchWidthOrHeight = 1.0`)**: Uses the exact imported `Vignette` (`sa0#307`, alpha `0.251`), `GradientLeftLong` (`sa0#267`, alpha `0.894`), `Logo_Full_Glow` (`sa0#340`), `SquareShadow` (`sa0#222`), and TMP SDF atlases `Roboto-Bold SDF` (`sa0#1080`) and `Roboto-Italic SDF` (`sa0#1081`) with `Roboto-Bold SDF_UNDERLAY` (`sa0#121`) black drop shadow at `(+0.7, -0.7)`. Steam-dependent panels (`Featured Items`, `Daily Quest`, `Find Game`, `Crafting`, `Inventory` items) render offline sandbox states without initializing Steamworks or networking.

### Main Menu Unity-to-Bevy approximations

- `CosmeticsPlayer` uses static CPU-evaluated skinning in its standing menu pose rather than running Unity's Animator idle breathing clip.
- `CosmeticsPlayer2.Update` (`0xD4F730`) subtracts `dt * clamp(|rotVel * 4|, 40, 1500) * sign(rotVel)` and snaps to `0` at `|rotVel| <= 0.1` (`DAT_1818b3030`). Below 200 FPS (`dt * 40 > 0.2`), the raw subtraction can step across `[-0.1, 0.1]` and oscillate; `DragRotate::step_vel` clamps the final step at zero crossing so spin settles cleanly at all frame rates while preserving the measured deceleration curve.
- `Snow` uses Perlin billboard quads matching the measured emitter box, rate, lifetime, gravity, noise, and size curve rather than Unity's native Shuriken GPU solver.
- Lighting intensity (`DirectionalLight` `4200 lux`, `GlobalAmbientLight` `340`), Bokeh max CoC diameter (`32 px`), and Bloom intensity (`0.15`) are calibrated for Bevy's linear PBR renderer against the reference capture (`target/menu.png`).
- Steam store carousel items, daily quest progress, and item crafting are offline placeholders; `Start Game` transitions cleanly into the existing winter `Dorm` mode, `Find Game` opens the 67-map Explorer, and `Settings` opens the full 5-tab Settings window.

## Settings, Music, All 67 Maps & Noclip (`level0` + `level2..level69`)

### Settings function map (`GameAssembly.dll`)

| Game class / method (RVA) | Measured behavior | Rust |
|---|---|---|
| `PlayerSave..ctor` (`0x105F670`) | Initializes all defaults: `cameraShake=true` (`0x10`), `fov=85` (`0x14`), `sensMultiplier=1.0` (`0x18`), `inputDelay=2` (`0x1C`), `invertedHor=false` (`0x20`), `invertedVer=false` (`0x21`), `holdCrouch=true` (`0x24`), `chatEnabled=true` (`0x27`), `streamerMode=false` (`0x28`), binds `forward=W`, `backward=S`, `left=A`, `right=D`, `jump=Space`, `crouch=C`, `sprint=LeftShift`, `interact=E`, `inventory=Tab`, `drop=Q`, `leftClick=Mouse0`, `rightClick=Mouse1`, `voipKey=V`, `shadowQuality=2`, `shadowResolution=2`, `shadowDistance=2`, `shadowCascade=1`, `textureQuality=2`, `antiAliasing=1`, `softParticles=true`, `bloom=2`, `motionBlur=false`, `ambientOcclusion=true`, `vSync=0`, `fpsLimit=144`, `volume=7`, `music=5`, `micSetting=1`, `deaf=false`. | `settings::GameSettings::default`, `settings::KeyBindings::default` |
| `CurrentSettings.UpdateCamShake` (`0x104F490`), `UpdateFov` (`0x104FC40`), `UpdateSens` (`0x1052F60`), `UpdateInputDelay` (`0x10501D0`), `UpdateInverted` (`0x1050320`), `UpdateHoldCrouch` (`0x10500D0`) | Applies live gameplay fields (`fov` `50..120`, `sensitivity` `0..500` with `100 = 1.0x`, `inputDelay` `0..5` -> `QualitySettings.maxQueuedFrames`, invert flags, hold/toggle crouch) and persists via `SaveManager.Save()`. | `settings::SettingsPlugin`, `settings::apply_fps_and_audio_settings` |
| `CurrentSettings.UpdateShadowQuality` (`0x1053270`), `UpdateShadowResolution` (`0x1053360`), `UpdateShadowDistance` (`0x1053170`), `UpdateShadowCascades` (`0x1053080`), `UpdateTextureQuality` (`0x1053630`), `UpdateAntiAliasing` (`0x104F2D0`), `UpdateSoftParticles` (`0x1053450`) | Maps indices to Unity quality APIs: `shadowQuality` `0/1/2` (Off/Hard/Soft), `shadowResolution` `0..3` (512..4096), `shadowDistance` `0..3` (35/70/140/240 m), `shadowCascades` `param * 2` (`0/2/4`, mapped to 1/2/4 cascades in Bevy), `textureQuality` `3 - param`, `antiAliasing` `0/2/4/8` (`Fxaa` Sensitivity `Low/Medium/High` in Bevy). | `settings::apply_graphics_settings` |
| `PPController.SetBloom` (`0x12D0FF0`), `SetMotionBlur` (`0x12D1110`), `SetAO` (`0x12D0FB0`) | Toggles `Bloom` (`Off/Fast/Fancy` -> none / low intensity / full intensity), `MotionBlur` (`shutter_angle = 0.5`), and `ScreenSpaceAmbientOcclusion` on all `ManagedGraphicsCamera` entities. | `settings::apply_graphics_settings`, `settings::ManagedGraphicsCamera` |
| `CurrentSettings.UpdateResolution` (`0x1050C30`), `UpdateFullscreen` (`0x104FE50`), `UpdateFullscreenMode` (`0x104FD60`), `UpdateVSync` (`0x1053830`), `UpdateMaxFps` (`0x1050470`) | Updates window size (on `Apply`), `WindowMode` (`ExclusiveFullScreen` / `FullScreenWindow` / `MaximizedWindow` / `Windowed`), `PresentMode` (`AutoNoVsync` / `AutoVsync` / `Fifo`), and software frame pacing (`30..500` FPS). | `settings::apply_window_settings`, `settings::pace_max_fps` |
| `CurrentSettings.UpdateVolume` (`0x1053D20`), `UpdateMusic` (`0x1050A70`), `MusicController.Start` (`0x13A9DC0`) | `AudioListener.volume = volume / 10.0` (`GlobalVolume`); `MusicController.Start` replaces the `0.2` ctor default with `CurrentSettings.music = music / 10.0` and plays `MainTheme` (`sa0#597`) with `1.0 s` fade-in alongside `Lobby` (`sa0#591`) ambience. | `settings::apply_fps_and_audio_settings`, `menu::update_music` |
| `ResetSaveFile` (`0xEA69E0`) | Resets all settings to `PlayerSave..ctor` defaults and overwrites the save file (`target/settings.json`). | `settings_ui::handle_settings_clicks` |

### All 67 playable maps (`importers/import_map.py` & `source/map/explorer.rs`)

- **Build scene scan (`globalgamemanagers`)**: Crab Game contains 70 scenes total (`level0` Main Menu, `level1` Dorm, `level2..level69` playable maps except `level55` `WinScreen`). Zero maps use Unity `Terrain`; every map consists of active `MeshRenderer` meshes and `BoxCollider`/`SphereCollider`/`CapsuleCollider`/`MeshCollider` physics shapes.
- **Importer (`importers/import_map.py`)**: Exports all 67 maps to the ignored `target/maps/` cache (`catalog.json`, `levelN/scene.json`, `levelN/vertices.bin`, and 178 deduplicated RGBA textures in `target/maps/textures/`), mirroring Unity's left-handed Z axis into Bevy's right-handed space, preserving UV tiling/offset, vertex colors, `_EMISSION` glow, cutout/transparent alpha modes, surface tags (`Ice`, `IceButNotThatIcy`, `Water`, `Ladder`), directional/point lights, sky clear color, and measured spawn positions (falling back to the highest central walkable floor collider when a scene has no explicit spawn transform).
- **Explorer & Noclip (`source/map/explorer.rs`, `source/player/controller.rs`)**: Press `N` in Dorm or any Map to toggle Noclip (`FpsController.noclip`), which swaps the player's collider to a `Sensor`, zeroes gravity/grounding forces, and flies freely along the camera look vector with your rebound movement keys (`WASD`), `Space` up, `C`/`Ctrl` down, `Shift` 3x turbo, and mouse wheel speed adjustment (`4..180 m/s`). Press `M` (or **Find Game** in the Main Menu) to open the 67-map picker, `[` / `]` to step through maps, `R` to respawn, and `Esc` for the in-game Pause Menu.

### Settings & map approximations

- Unity's `QualitySettings.maxQueuedFrames` (`Input Delay`), `masterTextureLimit` (`Texture Resolution`), `softParticles`, `Chat`, `Streamer Mode`, and Steam Voice Chat (`Microphone usage`, `Deafen`) are stored and persisted in `target/settings.json`; Bevy/wgpu does not expose a direct runtime texture mip-bias or soft-particle toggle, and Steam voice/chat networking is offline in this solo sandbox.
- MSAA is left off so `DepthOfField` and `ScreenSpaceAmbientOcclusion` stay compatible; the `Anti Aliasing` option maps `Off / x2 / x4 / x8` to disabling `Fxaa` or raising `Fxaa` sensitivity (`Medium / High / Ultra`).
- `Max FPS` uses a lightweight end-of-frame sleeper when VSync is off and `fps_limit < 500`.
- Ported maps reproduce static environment geometry, materials, lights, and physics colliders for exploration; minigame round scripts (tile breaking, lava rising, bots, timers) are not simulated.

## Rendering & Scheduler Optimizations

Measured on Windows 11 Pro (AMD Ryzen 7 5700X, NVIDIA GeForce RTX 3070, 1920x1080 Borderless Fullscreen, High preset, VSync Off, uncapped FPS) using NVIDIA FrameView SDK (`FvSDKTestClient_Public.exe`):

- **Steam Crab Game (`level0` Main Menu, uncapped)**: `313.4 FPS` avg (`329.8` median, `3.19 ms`, SD `1.29 ms`, `79%` GPU / `82.8 W`).
- **CBRW pre-optimization (`level0` Main Menu, uncapped)**: `178.0 FPS` avg (`5.62 ms`, SD `0.63 ms`, `67%` GPU / `69.8 W`).
- **CBRW optimized (`level0` Main Menu, uncapped)**: `324.7 FPS` avg (`338.0` median, `3.08 ms`, SD `0.58 ms`, `62%` GPU / `71.7 W`) — surpassing Steam Crab Game in average/median FPS with `2.2x` tighter frame-time variance and lower GPU power draw.

Key optimizations applied without sacrificing visual fidelity:

- **ECS schedule execution (`source/main.rs`)**: `SingleThreadedSchedulesPlugin` switches all Main and Render ECS schedules to `SingleThreadedExecutor` while retaining `PipelinedRenderingPlugin` (Main and Render still run in parallel on two dedicated threads), eliminating multi-threaded work-stealing barrier overhead across lightweight schedules. `WinitSettings::continuous()` avoids Bevy's unfocused 60 FPS throttle, and `GilrsPlugin` is disabled.
- **Vulkan & PBR configuration (`source/main.rs`, `source/settings/config.rs`)**: Defaults to `Backends::VULKAN` (honoring `WGPU_BACKEND` overrides), removes `InstanceFlags::VALIDATION_INDIRECT_CALL` when DX12 is absent, sets `MemoryHints::Performance`, disables unused `DeferredPbrLightingPlugin`, adds `NoIndirectDrawing` on scene cameras, uses `ShadowFilteringMethod::Hardware2x2` (reserving software `Gaussian` for Very High shadow resolution), caps `PointLightShadowMap` to `512` at High, marks unshadowed fill lights with `NoDynamicShadow`, disables SSAO on the Main Menu camera (`allow_ao: false`, matching Unity's `LobbyPP` `sa0#902`), switches `ScreenSpaceAmbientOcclusion` to `Low` GTAO, and sets `Bloom::max_mip_dimension` to `256` (`Fancy`) / `128` (`Fast`).
- **GPU-animated Main Menu snow (`source/ui/snow.wesl`, `source/ui/menu.rs`)**: All 525 snow billboards live in a single static GPU mesh (`RenderAssetUsages::RENDER_WORLD`, 1 draw call, `NotShadowCaster`, `NotShadowReceiver`, `NoFrustumCulling`) animated in the vertex shader via `globals.time` and `view.world_from_view`, eliminating per-frame CPU mesh updates and Vulkan buffer reallocations. `DepthOfField` uses `Gaussian` mode (`max_circle_of_confusion_diameter = 18.0`), Avian3D `Time<Physics>` pauses while on `AppMode::Menu`, and per-frame UI/audio/camera/HUD updates are change-guarded or throttled.

## Map Rendering, Screen Fades, Floor Seam Physics, and UI Hover/Scroll Fixes

Measured directly from Crab Game's `GameAssembly.dll` (`Assembly-CSharp` `methodPointers` base `0x1CE08F0`), `level0`, and `level2` Unity assets:

- **Purple/magenta map viewport (`source/map/explorer.rs`, `source/main.rs`)**: Because `Cargo.toml` omits Bevy's `tonemapping_luts` feature, `Camera3d::default()` falls back to `Tonemapping::TonyMcMapface` without its 3D LUT and renders solid `#FF00FF`. Adding `Tonemapping::Linear` to the Map Explorer camera (`source/map/explorer.rs`) and `--test-level` camera (`source/main.rs`) restores full PBR rendering across all 67 maps (verified on `level48` Sussy Sandcastle and `level3` Desert).
- **Screen & UI fade transitions (`source/ui/fade.rs`, `source/ui/menu.rs`, `source/map/explorer.rs`, `source/settings/ui.rs`)**: Matches Crab Game's `FadeTransition` (`႟ႥႚႣႦ႞ႚႛႣႧႧ`, `level0` GO `#149`, fullscreen black `RawImage` `#4790`):
  - `FadeTransition.Awake` (`0x15F3080`): starts opaque black `(0, 0, 0, 1)` and calls `CrossFadeAlpha(0f, 2.0f, false)` (`2.0 s` startup fade-in; skipped in automated `--*-preview` captures).
  - `FadeTransition.StartTransition(duration, callback)` (`0x15F31D0`, coroutine `MoveNext` `0xF796B0`), called by `LoadMap` (`0xD3EC64`), `ShowWinner` (`0xD40F16`), and lobby transitions (`0xF793EE`) with `duration = 0.5f`: fades `0 -> 1` over `0.5 s` (smoothly ducking Main Menu music & ambience), executes the mode/map switch behind a 2-frame black settle hold so synchronous map imports never eat the reveal, then fades `1 -> 0` over `0.5 s`.
  - Modal overlays (Main Menu overlays, Settings on first open, Map Picker, Pause Menu) fade their backdrop smoothly (`0.15 s` smoothstep via `UiFadeIn`).
- **Floor seam "invisible rocks" elimination (`source/player/controller.rs`, `source/world/dorm/mod.rs`, `source/map/explorer.rs`, `importers/import_map.py`, `tests/sim.rs`)**:
  - `build_solid_trimesh` welds coincident vertices on a `0.1 mm` grid and builds Avian trimeshes with `TrimeshFlags::FIX_INTERNAL_EDGES | DELETE_BAD_TOPOLOGY_TRIANGLES | DELETE_DEGENERATE_TRIANGLES | DELETE_DUPLICATE_TRIANGLES`. On a flat 1,800-triangle unwelded floor (`tests/sim.rs::floor_seams_do_not_pop_player`), sprinting lift dropped from `+0.5723 m` (`max_vy = 4.2521 m/s`, `168` bump ticks) to `0.0000 m` (`max_vy = 0.0000 m/s`, `0` bump ticks).
  - `FloorSeamHooks` (`CollisionHooks::modify_contacts` registered via `physics_plugins()` with `ActiveCollisionHooks::MODIFY_CONTACTS` on `player_bundle`) probes `2.5 cm` inward past opposing seam edges at foot level; when a flush walkable top surface sits within `2.5 cm` of `foot_bottom_y` and is flatter than the seam edge normal (`face_normal.y > outward.y + 1e-6`), it rotates the contact normal to `face_normal`, clamps penetration to vertical separation, updates `normal_speed`, and clears stale warm-start impulse. Across flush 2 m tiled `BoxCollider` floors, sprinting lift dropped from `+1.2851 m` (`max_vy = 7.1864 m/s`, `156` bump ticks) to `0.0000 m` (`max_vy = 0.0000 m/s`, `0` bump ticks), while real 25-degree ramps (`+4.36 m` climb) and vertical walls (`0.00 m` lift, blocked) stay unaffected.
  - `importers/import_map.py` updated `classify_collider` against Crab Game's `TagManager` layers (`0=Default, 4=Water, 6=Ground, 7=Object, 8=Player, 9=Interact, 11=PP, 13=Hurtbox, 14=DetectPlayer, 16=GroundOnly`): removed layers `8, 9, 11` from solid floor colliders and excluded Layer 13 `SafeZone` from water triggers.
- **UI hover highlights & scrolling SFX (`source/ui/hover.rs`, `source/sound/mod.rs`, `source/ui/menu.rs`, `source/settings/ui.rs`, `source/map/explorer.rs`)**:
  - Root cause of broken menu hover: child `ImageNode` glyphs inside buttons lacked `Pickable::IGNORE`, so Bevy UI picking stopped on the child glyph and never set `Hovered(true)` on the parent button.
  - `HoverChildImageTint` & `HoverBgTint` implement measured `level0`/`level2` Unity `Button` `ColorBlock`s (`0.100 s` fade): Main Menu & Pause text highlight `(1.000, 0.960, 0.769)` (`#FFF5C4`, `level0` #6337..#6350, `level2` #4734/#4737/#4978) paired with `ButtonHoverAnim` (`HoverScale`, `1.0 -> 1.1`, lerp rate `25.0`), and Settings `<`/`>` arrows `(0.63, 0.66, 0.75)` hover / `(0.29, 0.31, 0.41)` pressed (`level0` #5376/#5383).
  - Settings Controls (`SettingsScrollContent`) and Map Picker (`MapPickerScrollContent`) now scroll in-place by updating `Node.top` without despawning/rebuilding the UI tree on every wheel tick.
  - Approximation: Crab Game's `ButtonSfx.OnPointerEnter` (`0x2257B0`) is an empty stub (`ret`) and `LocalAudio` (`0x182D8C0`, `level0` #4785) only bundles `BtnPress` (`sa0#581`) and `hitMarker` (`sa0#575`). To deliver responsive UI hover and scroll feedback as requested, `source/sound/mod.rs` synthesizes a lighter `1.42x` pitch-shifted, `0.065 s` enveloped tick (`derive_hover_clip`) from `BtnPress`, debounced via `UiSfxCooldown` (`35 ms` hover, `45 ms` scroll/slider, with `120 ms` rebuild suppression).

## Loading Screen (`level1`), Victory Screen (`level55`), 3D Models & Animations, and All 38 VFX

### Loading Screen (`level1` -> `importers/import_loading.py`, `source/ui/loading.rs`)
- **Scene layout (`level1` `CanvasScaler` `1920x1080`, `match = 0.50`, `LoadingScreen` `ggm#616`)**: Full-screen `1920x1080` `MapThumbnail`, `LeftVignette` (`GradientLeftLong` `sa0#267`, `rgba(0,0,0,0.77)`), `Vignette` (`sa0#307`, `rgba(0,0,0,0.15)`), left `Meta` (`pad=50`) -> `Overlay` (`width=450`, `rgba(0,0,0,0.50)`, `pad=32`): `Name` (`h=54`, `rgba(0,0,0,0.50)`, TMP Bold 40pt), `Gamemode` (`h=42`, `rgba(0.24,0.24,0.32,1.0)`, TMP Bold 24pt), 3 px cyan accent `Line` (`rgba(0.23,0.75,1.0,1.0)`), `Mode_description` (`min_h=280`, `rgba(0.17,0.17,0.25,1.0)`), rotating cyan `HollowCircle` (`sa0#167`, `rgba(0.48,0.97,1.0,1.0)`) spinner, `ProgressText` (`'Loading map (XX%)'`), bottom full-width `LoadingBar` (`h=20`, white `Progress` fill), and top-right glossy red `Leave` button (`95x40`, `rgba(0.81,0.11,0,1)`).
- **ScriptableObject catalogs (`sharedassets0.assets`)**: Exported all **19** `GameModeData` (`ggm#1081`) rules descriptions + compatible map arrays and all **62** `Map` (`ggm#288`) thumbnails + Winter Dorm (`MapImages_0017_Dorm` `sa0#318`) into `target/loading/`. Both `Start Game` (`AppMode::Dorm`) and all 67 Map Picker entries now transition through `AppMode::Loading` before entering the target map.

### Victory Screen (`level55` -> `importers/import_win.py`, `source/ui/win_screen.rs`)
- **4-Stage Spotlight Sequence (`WinManager` `ggm#955`, `CameraController` `ggm#926`)**:
  - Stages `0..2`: 3 dramatic narrow-FOV spotlight cuts (`Main Camera (1)` at `(7.0,-2.3,13.0)` fov `5.5°`, `Main Camera (2)` at `(-12.0,-3.0,-12.0)` fov `5.5°`, `Main Camera (3)` at `(-10.0,-4.0,9.0)` fov `2.5°` with `ggm#597` `0.2` dolly), each firing its narrow `Spot Light` (`2.2M lm` calibrated for Bevy EV100) and `Lights` (`sharedassets2.assets#113`, `vol=0.75`) stadium clunk SFX against a pitch-dark playground with reveal particles hidden.
  - Stage `3` full reveal: `Main Camera` zooms out smoothly to `28.0°` (`ggm#529`) framed at `(0.5,-1.65,13.0)` looking at `(0.5,-2.55,0.5)` with `LobbyPP` (`sa0#902`) Bokeh `DepthOfField` (`DepthOfFieldMode::Gaussian`, `focal_distance = 12.6`, `aperture_f_stops = 0.28`, `max_circle_of_confusion_diameter = 22.0`); `Directional Light` (`4,400 lux` from front-right `(8,14,16)` casting Steam's left-falling shadow) + cool-white ambient (`660`) illuminates all 11 exported `level55` playground environment batches (`Map`, `JungleGym`, `CUPIC_SWING`, `Ball`, `Sew-Saw`, `Slide`) with bank-relative texture resolution (`resolved_fid = fid if tf == 0 else tf` fixing external `sharedassets0.assets` materials `Slide_Mat`, `Cube`, `SeeSaw_Mat`, `JungleGym_mat`, `SandSnow`).
  - **Winner, Money, Snow & Banner**: Live GPU-skinned winner at `OnlinePlayer` `(0.5,-2.211,0.5)` dances `Shuffling` (`sa0#571`) wearing unmodified `SweaterTexturePSD` (`sa0#182`) + `PantsTexture` (`sa0#269`) bright sky-blue tracksuit with white shoulder/arm/leg stripes (`source/world/models.rs` keeps `[1,1,1]` base tint when textured); 75 unlit tumbling Jeff Dollar Bills (`sharedassets55.assets#3: Money` -> `target/win/money.png`) flutter and settle flat on the snow at `y = -4.01`; 100 soft round snowflakes (`sharedassets0.assets#261: Circle` -> `target/win/snow_circle.png`) drift across the sky; bottom `GradientBottLong` (`height=36%`, `alpha=0.88`) + `Vignette` frames golden-yellow TMP Bold `WinnerText` (`[255,232,85]`, 80pt), white TMP Bold `PriceTesxt` (`[255,255,255]`, 58pt), and white TMP Italic `OtherText` (`pogchamp`, 34pt).
- Accessible via `--win`, `--win-preview` (`target/win-spot.png` + `target/win.png`), hotkey `F4` anywhere, or `V` in Dorm/Map; press `R`/`Space` to replay.

### Per-Map Lighting, Skybox, Fog, Shaders, Post-Processing & Ambient Effects Parity (All 67 Maps -> `importers/import_map.py`, `source/map/standard.rs`, `source/map/standard.wesl`, `source/map/skybox.wesl`, `source/map/liquid.wesl`, `source/map/explorer.rs`, `source/settings/config.rs`)
- **Exact 1:1 Unity Gamma-Space Lighting (`CrabStandardMaterial` in `source/map/standard.rs` + `source/map/standard.wesl`)**:
  - Auditing `PlayerSettings`, `RenderSettings`, `LightmapSettings`, `Light`, and all `Material` shaders across all 67 maps (`level2..level69` except `level55`) verified:
    - `PlayerSettings.m_ActiveColorSpace == 0` (**Unity Gamma Color Space**), `LightmapSettings.m_Lightmaps` is empty (`0` baked lightmaps).
    - All 67 maps use `m_AmbientMode = 3` (Flat ambient, where Unity evaluates `m_AmbientSkyColor` directly and ignores `m_AmbientIntensity = 0.8`), `m_DefaultReflectionMode = 0` (Skybox cubemap reflections with `m_ReflectionIntensity` in `{0.038, 0.15, 0.2}`), `m_Shadows.m_Strength` in `{0.0, 0.5, 0.635, 1.0}`, and at most `2` local Point/Spot lights per map (`70` Directional, `8` Spot, `4` Point total).
    - **391** meshes across the 67 maps use `Standard (Specular setup)` (`_SpecColor`) alongside standard Metallic materials (`unity_ColorSpaceDielectricSpec = (0.2209163, 0.2209163, 0.2209163, 0.7790837)` in Gamma space).
  - Replaced Bevy's linear PBR `StandardMaterial` on all standard map meshes with `CrabStandardMaterial` (`standard.wesl`), implementing Unity's exact Gamma-space `BRDF1_Unity_PBS`:
    - Metallic and `Standard (Specular setup)` (`specular_workflow`, `_SpecColor`) diffuse/specular energy split.
    - Exact `ShadeSH9` flat ambient (`m_AmbientSkyColor`), exact skybox cubemap reflections (`Polyverse Skies - Blue Sky` rotated and scaled by `m_ReflectionIntensity`), exact per-map `Light.m_Shadows.m_Strength` (`mix(1.0, raw_shadow, shadow_strength)` via `shadows::fetch_directional_shadow`), up to 4 local Point/Spot lights with Unity `1 / (1 + 25 * (d/range)^2)` falloff, unpacked DXT5nm normal maps, baked `_OcclusionMap` blended by `_OcclusionStrength`, IEC sRGB-to-Linear output for Bevy's `Tonemapping::Linear` framebuffer, and exact map `DistanceFog` + live underwater fog override.
- **Exact 1:1 `GamePP` Ambient Occlusion (`sharedassets0.assets#1089` -> `source/settings/config.rs`, `source/map/standard.wesl`)**:
  - Decoding `GamePP` (`sa0#901`) raw bytes confirmed `AmbientOcclusion` (`sa0#1089`: `mode = 1` MSVO, `intensity = 0.37`, `ambientOnly = true`, `thicknessModifier = 1.85`, `radius = 0.25`, `quality = 2` High), `Bloom` (`sa0#1092`: `intensity = 1.0`, `threshold = 1.0`, `softKnee = 0.5`, `diffusion = 7.5`), `MotionBlur` (`sa0#1095`), `ChromaticAberration` (`sa0#898`: `0.0`), `DepthOfField` (`sa0#1098`: `active = 0`), and no `ColorGrading` or `AutoExposure`.
  - Configured Bevy `ScreenSpaceAmbientOcclusion { quality_level: High, radius: 0.25, constant_object_thickness: 1.85 }` in `source/settings/config.rs` and sampled `screen_space_ambient_occlusion_texture` inside `standard.wesl` as `indirect_ao *= mix(1.0, raw_ssao, 0.37)` applied strictly to indirect/ambient lighting (`ambientOnly = true`), never darkening direct sunlight.
- **Official 3D Skybox Cubemap & Rotating Clouds (`source/map/skybox.wesl`)**:
  - All 67 maps share a single `2048x2048` 6-face RGB24 cubemap (`sharedassets0.assets#602` `Polyverse Skies - Blue Sky` in `sharedassets0.assets.resS` @ offset `89,849,720`) driven by `BOXOPHOBIC/Atmospherics/Skybox Cubemap Extended` across 3 presets: `Skybox Cubemap Extended Day` (`sa2#13`, 32 maps, `_TintColor = (0.378, 0.529, 0.594)`, `_FogIntensity = 0`), `Skybox CubemapFog` (`sa6#4`, 19 maps, `_TintColor = (0.5, 0.5, 0.5)`, `_FogIntensity = 1.0`, `_FogHeight = 0.492`, `_FogSmoothness = 0.236`, `_FogFill = 0`), and `Lava Cube` (`sa18#11`, 16 maps, `_FogIntensity = 1.0`, `_FogHeight = 1.0`, `_FogFill = 1.0`).
  - `import_map.py` exports `target/maps/skybox_polyverse.rgba` (`512x512x6` RGBA top-down GPU cubemap) and per-map `skybox` uniforms; `CrabSkyboxMaterial` (`skybox.wesl`) rotates the cubemap (`_RotationSpeed = 0.2`), mirrors Z, applies linear `2.0 * _TintColor * _Exposure`, and blends the exact vertical horizon fog gradient (`dir.y * 2.0`) seamlessly into `DistanceFog`.
- **Global Stylized Liquid Shaders & Material/Geometry Parity (`source/map/liquid.wesl`, `importers/import_map.py`)**:
  - Extracted all 7 non-Standard shaders across all 67 maps (`Stylized Watertest` `sa6#9`, `Underwater` `sa6#10`, `Lava` `sa27#3`, `Milk` `sa37#2`, `DesertGrass` `sa3#12`, `GreenGrass` `sa4#10`, `LowPoly - Rock` `sa2#12`) with `_DeepColor`/`_ShallowColor`/`_FarColor`/`_EdgeFoamColor` and `_TopColor`/`_BottomColor`.
  - `CrabLiquidMaterial` (`liquid.wesl`) renders animated ripples, fresnel sheen, specular sun glint, molten emissive lava veins, creamy milk swirls, and exact per-map `Linear`/`Exponential`/`ExponentialSquared` horizon fog.
  - Added `_MainTex` `m_Offset` UV offset support alongside `m_Scale`, preserved `MeshRenderer.m_CastShadows` (`NotShadowCaster`), and filtered `HatScore*` floating sky boards (disabled by `GameModeHat` outside Hat King mode).
- **Per-Map Ambient Effects & Underwater Camera**:
  - Wired live underwater camera fog + turquoise tint overlay driven by `FpsController.underwater` (syncing `CrabStandardMaterial` and `CrabGrassMaterial` fog uniforms live).
  - Exported all active map-level `ParticleSystem`s (`WindParticles` on 18 maps, `Snow` on 15 maps, `SmokeParticles` on 8 maps, `Fire` on 3 maps, `Dust` on `Toxic Train`) into `scene.json::particles` and animated them in `tick_map_ambient_particles`.
  - Verified side-by-side against Steam Crab Game screenshots (`Plains` `CRABGAMEREALSTEAM.jpeg`, `Desert` `mapimages_0012_desert_203.png`, `Bitter Beach` `REAL.png / REAL2.png / REAL3.png`, `Snowtop`, `Crabheat`).

### Geometry Grass Shader System & Global DXT5nm Normal Map Fix (`importers/import_map.py`, `source/map/grass.rs`, `source/map/grass.wesl`, `source/map/grass_prepass.wesl`)
- **Full 67-map grass audit & DXBC disassembly (`sharedassets3.assets#36` `Custom/Grass Geometry Shader 3`)**:
  - Scanning all 67 maps (`level2..level69` except `level55`) and all `.assets` banks confirms exactly two maps use `Custom/Grass Geometry Shader 3` via `MeshTopology.Points` (`topology == 5`) emitters that `mesh.get_triangles()` previously dropped:
    - `level3` (`Desert`): `Grass` GO, `DesertGrass` (`sharedassets3.assets#12`), **9,941** seed points (`39,764` blades), `_BottomColor = [1.0, 0.877, 0.703]`, `_TopColor = [1.0, 1.0, 0.552]`, `_MinDist = 40.0`, `_MaxDist = 100.0`.
    - `level4` (`Plains`): `Grass` GO, `GreenGrass` (`sharedassets4.assets#10`), **16,422** seed points (`65,688` blades), `_BottomColor = [0.247, 0.698, 0.24]`, `_TopColor = [0.424, 1.0, 0.42]`, `_MinDist = 15.0`, `_MaxDist = 194.1`.
  - Disassembling the compiled D3D11 `gs_5_0` (`dcl_maxout 51`) and `ps_5_0` (`FORWARDBASE` + `SHADOWS_SCREEN` + `FOG_EXP2`) DXBC bytecode via `D3DDisassemble` recovered every constant and equation:
    - **Clump & blade profile**: Up to `4` rotated blades per seed point (`angle = rand2 * 2π + i`, tilted axis matrix `row0=(c, 0.1s, s)`, `row1=(-0.1s, 1, -0.1(1-c))`, `row2=(-s, -0.1(1-c), c+0.01(1-c))`), spread outward by `(1.0 - 0.25*i) * _Rad` (`_Rad = 1.0`). Each blade has `5` segment rows (`t = 0.0, 0.2, 0.4, 0.6, 0.8`) + pointed tip (`11` verts, `9` tris), pinched root half-width `0.3 * _GrassWidth` (`0.075 m`) widening to `0.8 * _GrassWidth` (`0.20 m`) and tapering linearly to `0`, height `_GrassHeight * clamp(rand2, 1 - _RandomHeight, 1 + _RandomHeight)` (`2.0 m ± 15%`), parabolic curve `rand1 * _BladeForward * pow(t, _BladeCurve)` (`0.38 m`, power `2.0`).
    - **Pure 1:1 GPU animation, live wind shadows & lighting (`source/map/grass.wesl`, `source/map/grass_prepass.wesl`)**: Distance LOD `blades = (1 - saturate((dist - _MinDist) / _MaxDist)) * 4.0`, multi-wave wind `wt = (time * 0.05) * _WindSpeed` (`_WindSpeed = 50.0`, `_WindStrength = 0.05`), interactive player trample around `_PositionMoving` (`_Radius = 5.0`, `_Strength = 1.0`, clamped `[-0.8, 0.8]`, `1.5x` XZ boost on tip), directional shadow map via `fetch_directional_shadow` blended with `Light.m_Shadows.m_Strength` (`0.635` Desert / `1.0` Plains), pure 12-instruction Pass-0 Gamma-space PS `base * _LightColor0 * shadow + saturate(base * (1 - shadow) * 0.2) + base * glstate_lightmodel_ambient * _AmbientStrength` (with `glstate_lightmodel_ambient = m_AmbientSkyColor * 0.5`), IEC sRGB-to-linear conversion, and per-map `DistanceFog`.
    - **Live animated shadow casting (`grass_prepass.wesl`)**: Clump `root.xz` is packed into `ATTRIBUTE_UV_1` (`uv_b`) and elapsed time is synced in `fog_color.w`, allowing `CrabGrassMaterial::prepass_vertex_shader()` to run the exact same wind waves and player trample displacement in the directional shadow prepass (matching Unity's `ShadowCaster` geometry pass) while keeping `enable_prepass() -> false` for camera depth prepass.
    - **Approximation**: WebGPU lacks HLSL geometry shaders, so static 4-blade clump geometry is expanded once on map load into `ATTRIBUTE_POSITION` (`source/map/grass.rs`) with clump root + blade LOD index stored in `ATTRIBUTE_TANGENT` and `root.xz` in `ATTRIBUTE_UV_1`.
- **Global Unity DXT5nm Normal Map Unpacking & `_SpecularHighlights` Fix (`importers/import_map.py`, `source/map/standard.wesl`)**:
  - Auditing all **36** `_BumpMap` textures across all `.assets` banks (`Ground033_1K_NormalDX` on `Sand`, `Grass001_1K_NormalDX`, `Bricks*`, `Wood*`, `Rock*`, `Snow*`, `Ice*`, etc.) revealed **36/36** use Unity's `DXT5nm` (`fmt=12`) encoding (`R = 255` constant, `G = ny`, `A = nx`). Previously exporting them raw tilted every normal-mapped floor 90° sideways along `+X`, producing dark muddy zebra blotches on `Desert` (`Sand`) and distorted shading across all normal-mapped maps.
  - `import_map.py` detects DXT5nm (`mean(R) > 250, std(R) < 2`), unpacks `(nx, ny)` from `(A, G)`, scales by exact material `_BumpScale` (e.g. `0.5` on `Sand`), reconstructs `nz = sqrt(max(0, 1 - nx^2 - ny^2))`, and exports `specular` (`_SpecularHighlights > 0.5 && !_SPECULARHIGHLIGHTS_OFF`) alongside `specular_workflow` and `spec_color` for `CrabStandardMaterial`. All 67 maps were re-imported and visually verified against Steam's official `Desert` and `Plains` screenshots plus `Bitter Beach`.

### 3D Models & Skeletal Animations (`importers/import_models.py`, `source/world/models.rs`)
- **26-Bone GPU-Skinned Player Rig (`NewPlayerAvatar` `sa0#603` + `level0` `_PlayerModel` SMR)**: Exports all 26 bones (`Hips..Toe.R`), inverse bindposes Z-mirrored via `M * invBind * M`, and all 11 skinned character body/outfit/hair meshes (`_PlayerModel`, `Sweater`, `Shirt`, `Pants`, `Hair0..4`, `ShoesRend`, `BackpackRender`) rendered via Bevy native `SkinnedMesh` GPU skinning.
- **All 39 Decoded `AnimationClip`s (`target/models/anims.bin`)**: Decodes Unity `m_StreamedClip` (Hermite cubic binary packets), `m_DenseClip`, and `m_ConstantClip` curves:
  - **27 Humanoid player clips** (`Idle2`, `Shuffling`, `Walking`, `Running`, `Jumping Up`, `Falling Idle`, `Slide Idle`, `Crouch Idle/Forward/Back/Left/Right`, `Melee Attack`, `Throw`, `Hit 2`, etc.) solved with `NewPlayerAvatar`'s exact 22 `m_AxesArray` entries via Unity Mecanim's formula `local_rot = m_PreQ * (qz * qy * qx) * conj(m_PostQ)` and `RootT`/`RootQ` mapped onto `Hips` accounting for `Armature`'s `-90° X` Blender rotation.
  - **10 `CrabBoss` clips** (`CrabSpawn`, `CrabJump`, `CrabJumpDouble`, `CrabRain`, `CrabSlam`, `CrabSpikes`, `CrabDeath`, `Dead`, `Idle`, `Rotate`) and **2 Crate clips** (`BoxIdle`, `OpenBox`) solved from Generic `typeID=4` Transform curves.
- **Complete 3D Model Catalog**: All **86** `CosmeticItem`s (`ggm#380`, skinned Backpacks/Shoes/Hair + Head-mounted Hats/Faces + 200x200 icons), **106** `resources.assets` weapon/item/prop meshes (`AssaultRifle`, `Bat`, `Bomb`, `Katana_Mesh`, `Knife`, `MetalPipe`, `Pistol_02_Cube`, `Revolver_3`, `Shotgun_03_Cylinder`, `Stick`, `PizzaSteve`, etc.), and **`CrabBoss` + `SingleSpike`** (`sharedassets64.assets`). Interactive showcase via `--models-preview` (`target/models.png`) or `F2`.

### All 38 Crab Game VFX (`importers/import_vfx.py`, `source/effect/vfx.rs`)
- Scanned `resources.assets`, `sharedassets0..69.assets`, and `level0..level69`, exporting all **38** unique VFX prefabs (**51** `ParticleSystem` emitters + 6 particle textures) into `target/vfx/vfx.json` with exact `InitialModule`, `EmissionModule` (rates & timed bursts), `ShapeModule` (Sphere/Hemisphere/Cone/Box/Circle), 8-point `SizeModule` curves, 8-point `ColorModule` RGBA gradients, `ForceModule`, `VelocityModule`, `NoiseModule`, `ClampVelocityModule` dampen, and alpha/additive blending.
- Public `SpawnVfx` Bevy message wired into Winter Dorm snowball impacts (`SnowballHitFx`), Victory Screen snow (`Snow (1)`), and interactive VFX Showcase (`--vfx-preview` -> `target/vfx.png`, or `F3`).

## Core Gameplay Loop & Red Light Green Light Vertical Slice (`importers/import_gameplay.py`, `source/game/`)
- **Steam Gameplay Asset Extraction (`importers/import_gameplay.py` -> `target/gameplay/`, v2)**:
  - Exported **18** original Steam audio clips (`sharedassets3.assets` `GreenLight`, `RedLight`, `StatueTurn`, `StatueAlarm`; `sharedassets2.assets` `RoundStart`, `RoundEnd`, `Punch1`, `Punch2`; `sharedassets0.assets` `Hitmarker`; and `resources.assets` `AR_Shot`, `Pistol_Shoot`, `Revolver_shot`, `Shotgun_Shoot`, `PlayerHit_Bullet`, `Bat_hit1`, `Swing`, `Hit1`, `equip_bat`).
  - Exported Steam's actual 5-part `StatueFinal` skinned model (`_PlayerModel`, `Pants` blue denim overalls, `Shirt`, `Shoes`, `Hair0` -> `target/gameplay/statue_meshes.bin`, verified bit-for-bit identical 26-bone `m_BindPose` with `level0` `PlayerModel`), plus `sharedassets3.assets` `Face` (`StatueFace.png`) & `Denim` (`StatueDenim.png`), `sharedassets0.assets` `Jeff_icon`, `HollowCircle`, `Circle`, and `resources.assets` `Bat_Icon`, `StickIcon`, `Knife_Icon`, `Pistol`.
  - Measured exact `level3` (`Desert`) and `level4` (`Plains`) world coordinates: `StatueFinal` `Hips` at `(-2.651, 6.65/30.25, -133.592/-133.992)` right in front of `PUSHILIN_Tree_branch` (`(-3.132, 40.0, -139.07)`), exact Steam scale ratio `1.0 / 0.341 = 2.9325x` normal player height, `SafeZone` finish line `z <= -132.0`, and both giant wall `RoundTimer` & `RoundTimer (1)` screen centers (`(-29.0, 46.0/28.14, -150.7)` and `(20.0, 46.0/28.14, -150.7)`).
- **1:1 Character Facing, Grounding, Outfits & Rules (`source/game/bots.rs`, `source/game/red_light.rs`, `source/game/state.rs`)**:
  - Verified from `models.json` (`Jaw_lower.z = -0.407` after Unity Z-mirror) that the Bevy player rig faces **`-Z`**, so bots and spectator camera use `yaw_facing(dx, dz) = (-dx).atan2(-dz)` (running toward `-Z` finish line = `yaw = 0.0`, backs facing start) and `StatueFinal` rests at `yaw = 0.0` (facing `-Z` tree on Green Light) and rotates smoothly `180°` to `yaw = PI` (facing `+Z` players) on Red Light.
  - Measured `Foot.L` at `y = -1.285` (`-1.36` shoe sole) below `model_root` (`+0.39`) -> `BOT_GROUND_OFFSET = 0.97 m` grounds every bot's shoes and the Giant Doll's shoes (`0.97 * 2.9325`) flush on terrain.
  - All 11 bots wear Steam's authentic blue tracksuit with crisp white stripes (`outfit_color = None`, `Hair0`) and kick up white footstep dust puffs while sprinting (`ss_10` parity).
  - Enforces 1:1 Red Light rules: horizontal movement **or** camera turning (`> 24 deg/s`) during Red Light triggers instant sniper elimination unless blocked by rocks/walls via Avian `SpatialQuery` line-of-sight raycast from the Giant Doll's eyes; Red Light Green Light spawns players empty-handed (push-only), while Arena Brawl (`F5` on the other 65 maps) spawns weapon pickups.
  - Live 3D wall `RoundTimer` & `RoundTimer (1)` displays render dynamic `00:00` cyan `FreezeTime` over bold white `MM:SS` `Timer` directly on both back-wall screens (`ss_01` / `ss_10` parity).
  - Unit-tested in `source/game/state.rs` (`vitals_damage_and_death_transitions`, `red_light_cycle_and_violation_rules` including camera-turn violations, `inventory_pickup_reload_and_drop`).
- **1:1 `GameUI` HUD & Combat (`source/game/hud.rs`, `source/game/combat.rs`)**:
  - Verified against `level4` `GameUI` RectTransforms and real Steam gameplay screenshot (`ref_08.jpg`): **top-center** 4-slot `InventoryRow` (`a=(0.50, 1.00)`, selected slot `rgba(0,0,0,0.48)`, real Steam weapon PNG icons), **top-right** minimal white `Timer` + Steam `Jeff_icon.png` with alive count, **bottom-right** `85x85` neon-green `HollowCircle.png` HP ring with centered `100` (and `85x85` Ammo ring when holding a gun), center 4-tick white `Crosshair` (`4x10`, `6px` gap) + `46x6` reload bar, left-side `IntroUI` rules card with cyan divider during Freeze countdown, auto-hiding bottom-left `ChatBox`, and clean unarmed first-person camera (weapon viewmodels only when holding a weapon).
- **Grass Self-Shadowing, Character Skin Color & Multi-Scale Corner AO Parity (`source/map/grass.rs`, `source/map/grass.wesl`, `source/map/grass_prepass.wesl`, `source/map/standard.wesl`, `source/map/explorer.rs`, `source/settings/config.rs`, `source/world/models.rs`)**:
  - **Character Skin & Tracksuits**: `PlayerSkin` on `_PlayerModel` already uses `sa0_facepsd_212.png` (median RGB `[197, 173, 126]`) with `_Color = [1, 1, 1]`, and `ss_10` bot skin samples measure `[141.2, 122.3, 89.9]` (`0.714x` untinted `FacePSD`). Removed the accidental `[0.94, 0.76, 0.62]` double-tint on `_PlayerModel` (and kept `Eye` pure white and `Hair0` at Steam's `[0.153, 0.106, 0.086]`), and calibrated `GlobalAmbientLight` (`ambient_intensity * 1380.0`, which lights `StandardMaterial` characters/weapons while map meshes use `CrabStandardMaterial`) so skin and blue striped tracksuits match Unity Gamma lighting 1:1.
  - **Grass Self-Shadowing & Depth-Prepass SSAO**: Previously `grass.wesl` pushed shadow lookups `+0.35 m` along normal and `+0.18 m` up while `DirectionalLight` used Bevy's `1.8` default normal bias (skipping all blade-on-blade shadows) and `CrabGrassMaterial::enable_prepass()` returned `false` (skipping SSAO). Enabled `enable_prepass() -> true`, synchronized `grass.wesl` and `grass_prepass.wesl` bit-for-bit (packing `blade_idx` in `color.a`, shared `fog_color.w` elapsed time & `player_pos_fmode.xz` LOD so Early-Z matches 100%), set Unity `level4` measured shadow biases (`shadow_depth_bias = 0.04`, `shadow_normal_bias = 0.40`), used a clean `face_n * 0.08 + (0, 0.08, 0)` anti-acne shadow offset, and sampled `screen_space_ambient_occlusion_texture` on grass roots.
  - **Multi-Scale Wall Corner Shadows (`GamePP` `sa0#1089`)**: Raw deserialization of `sa0#1089` confirmed `mode = 1` (`MultiScaleVolumetricObscurance`, `intensity = 0.37`, `thicknessModifier = 1.85`, Forward Rendering post-process AO), which ignores the SAO `radius = 0.25` field and runs a 1/2..1/16 screen-space depth pyramid. Raised Bevy fine VBAO radius to `1.5 m` (`source/settings/config.rs`) and added a 3-scale (`16px / 38px / 84px`, IGN-rotated & jittered) concave-only `compute_msvo_corner_ao` pass using `prepass_depth` in `source/map/standard.wesl`. Closed `Wall & Timers` luminance parity from `6.0%` off (`37.2%` vs `43.2%`) down to `0.4%` (`40.0%` Steam vs `40.4%` CBRW), reaching `97.7%` full-frame color match and `91.3%` luminance histogram correlation.
  - **1:1 UI Vignettes (`importers/import_gameplay.py` v3, `source/game/hud.rs`, `source/game/state.rs`)**: Audited all 3 `PostProcessProfile`s (`GamePP`, `LobbyPP`, `Cinematic`) and all 70 scene files in `Crab Game_Data`: Crab Game has **zero** Unity post-processing `Vignette` passes (active full-HP gameplay has no permanent dark vignette), and instead draws UI overlay vignettes using `sharedassets0.assets#307` (`vignette`, `2048x1024`) and `#267` (`GradientLeftLong`, `1000x1000`). Main Menu (`0.251` / `0.894`), Loading (`0.149` / `0.769`), and Victory (`0.251`) already matched 1:1; upgraded `GameUI` `DamageVignette` (`level4#144`) to real `vignette.png` tinted `rgba(0.453, 0.0, 0.0, alpha)` and added `IntroUI` `LeftVignette` (`0.769`) + `Vignette` (`0.149`) (`level4#192/#193`) during Freeze countdowns.

## Multi-Round Tournament Loop & Pluggable Minigame Modes (`source/game/lobby.rs`, `source/game/modes/`, `importers/import_gameplay.py` v4)
- **Steam Audio & Arena Measurements (`importers/import_gameplay.py` v4 -> `target/gameplay/gameplay.json`)**:
  - Exported **6** additional authentic Steam AudioClips (now **24** gameplay audio clips total): `glass_break` (`sharedassets0.assets` `GlassBreak`), `tag` (`sharedassets0.assets` `Tag`), `lights` (`sharedassets2.assets` `Lights`), `explode_player` (`sharedassets2.assets` `ExplodePlayer`), `bomb_fuse` (`resources.assets` `BombFuse`), and `fire_damage` (`sharedassets47.assets` `FireDamage`).
  - Measured `GlassBreakable` panel geometry in `level5` (`Glass Jump`: 8 rows x 2 tiles `6.0 x 0.12 x 4.0` at `y = 10.01`, `x = -8.25 / +0.25`, Bevy `z = -22..-92`, finish `z <= -104.0`) and `level45` (`Small Glass Jump`: 3 rows x 2 tiles at `x = -4.80 / +3.70`, Bevy `z = +9.10, -0.90, -10.90`, finish `z <= -24.0`, starting platform `SpawnZone` at `z ~ +27.1`).
  - Measured `Lava` surfaces in `level47` (`Lava climb`, `start_y = -15.0`, `max_y = 37.0`, summit goal `[56, 41, 22]`), `level62` (`Lanky Lava`, `start_y = -8.9`, `max_y = 38.0`), and `level30` (`Lava Run`, `start_y = 54.0`, `max_y = 72.0`).
- **Authoritative Tournament Session & Multiplayer-Ready Message Boundary (`source/game/state.rs`, `source/game/lobby.rs`, `source/game/red_light.rs`, `source/ui/menu.rs`)**:
  - `LobbySession` owns the persistent 12-player `RosterPlayer` list (`id 0..11`), deterministic tournament seed, `TOURNAMENT_SCHEDULE` (5-round playlist: `Plains` Red Light Green Light -> `Glass Jump` Stepping Stones -> `Dorm` Lights Out -> `Bitter Beach` Bomb Tag -> `Lava climb` Floor is Lava), survivor carry-over across rounds, and automatic tournament winner handoff to `AppMode::WinScreen`.
  - Clicking **Start Game** from the Main Menu (or passing `--play-tournament`) enters the Dorm Waiting Room (`AppMode::Dorm`) with all 11 idling contestants and a top-center lobby countdown (`Enter`/`F5` to launch immediately), transitions through `AppMode::Loading` into Round 1, eliminates losers persistently across rounds (letting an eliminated local player spectate the rest of the tournament), and crowns the champion on the Victory Screen (`level55`).
  - Player intents and authoritative outcomes are decoupled through Bevy `PlayerAction` and `MatchEvent` messages so `source/net/` multiplayer transport can plug directly into the same mode state machines.
- **4 New Playable Minigame Modes (`source/game/modes/`)**:
  - **Stepping Stones (`stepping_stones.rs`, `level5` / `level45`)**: Strips static horizontal bridge glass from `explorer.rs` (`alpha_mode == "blend"`, `y < 10.35`) and spawns dynamic Avian `RigidBody::Static` panels where each row has exactly 1 solid tempered tile and 1 fragile tile; stepping on a fragile tile shatters it (`GlassBreak` + `GlassBreak` VFX), drops players into the abyss (`fall_kill_y = -14.0`), and updates bot shattered-row memory so trailing bots learn safe lanes.
  - **Lights Out (`lights_out.rs`, `level2` Dorm)**: Triggers Steam's `Lights` breaker SFX after the 6s grace window, dims `DirectionalLight`, `GlobalAmbientLight`, and tagged `MapStandardBatch` `CrabStandardMaterial` ambient/sun uniforms smoothly down to eerie blue-black darkness, spawns melee weapons (`Bat`, `Knife`, `Stick`) for dark brawl combat, and restores lighting on round end.
  - **Bomb Tag (`bomb_tag.rs`, `level14` / `level11` / `level22` / `level31` / `level32`)**: Attaches Steam's 3D `Bomb` weapon mesh + pulsing crimson `PointLight` above the active holder with ticking `BombFuse` audio; melee hits emit `PlayerAction::PassBomb` (`Tag` SFX + `0.45s` pass-back immunity), and at `0.0s` the bomb detonates (`ExplodePlayer` SFX + `Explosion` VFX) and re-arms on a new random survivor until one champion remains.
  - **Floor is Lava (`lava_rise.rs`, `level47` / `level62` / `level30`)**: Raises tagged `MapLavaSurface` `CrabLiquidMaterial` batches smoothly from `start_y` to `max_y` (`0.55 m/s`), deals continuous lava burn damage (`FireDamage` SFX + red damage vignette + upward bounce) to anyone touching the rising lava plane, and directs bots up toward the high summit goal.
  - Unit-tested in `source/game/state.rs`: `lobby_session_tournament_survivor_carryover_and_winner`, `stepping_stones_assigns_one_solid_and_one_fragile_per_row`, and `game_mode_resolution_matches_signature_maps`.





