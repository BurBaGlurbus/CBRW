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
| Water | 24 maps have one `UnderwaterZone` box (509 x 112 x 503) under the level: the sea |
| Ladders | 358 in 31 maps, 39 of them in the dorm. The climber is compared with the origin of the object, mostly 3 m above the lower end |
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

- The vault and network desync camera offsets. (`DamageShake` has no caller in the game code, so it is exposed but not triggered.)
- Alone there is no health, so `Landed.damage` only says what the game would deal. Online `report_falls` reports it to the host, except in Death From Above, whose type is the 16 that the game checks for (its number in packets is 14).
- Shake seeds come from a small xorshift instead of `UnityEngine.Random`, so the exact wobble differs while the shape and timing match.
- `FpsController::dead` stops the tick and the frame update like the game's dead flag. Only online play sets it; its camera then watches others (`source/online/view.rs`).
- Objects tagged "Water" that sit on ground layers (the `WaterTop` surfaces) are allowed by the game's head check; there is no marker for them here.
- PhysX and Avian are different solvers. Contact order (`contacts[0]`), the contact offset (0.0001 in the game, Avian's tolerance is larger), depenetration and the exact resting height can differ by small amounts. The controller's own rules and numbers are the game's; the collision response under them is Avian's.
- Scroll-wheel jump bindings.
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
FallDamage uses the 0.65 source and 0.9 to 1.1 pitch range. Surface mapping and trigger choices have not been compared against recorded gameplay. The loudness has, in the dorm at volume 7: 18 clean steps of the recording are 0.3495 ± 0.0013 times their clip (both sides together), those of this program 0.3502 ± 0.0004, and 0.5 × 0.7 = 0.35 was expected. The start of a slide has 0.488 on each side there (0.49 expected), the wind 0.2385 to 0.248 (0.245 expected).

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
and inactive objects are omitted. Materials, light and what is done with the
finished picture are those of the original (see "Light and surfaces" and "The
finished picture").
With `--dorm` the screen, snowball interaction, HUD and spawn pose are local
sandbox approximations. Snowballs use an aimed ray per frame with gravity and
disappear on impact. No server or Steam networking is started then. Online the
same scene gets its objects, screen and HUD from the lobby (see Online play).

## Visual comparison pass

`--dorm-preview` takes six pictures from where the camera of the supplied 2560x1440
recording stood, and checks pickup, throwing and the ready switch. The places were
found with features (SIFT) that a frame and our picture share, whose places in the
room follow from its geometry: between 788 and 1593 of them agree within 3 pixels of
1920, half of these within 0.31 to 0.39. The field of view comes out as 85.0 degrees,
and nothing is rolled. Mean difference of all pixels at 1280x720 / of squares of 16
pixels, in 255ths, against the frame read with the right matrix (see "The recording's
colours and camera"), both drawn at 2560x1440:

| Picture | Second | With the light and the places of before | Now |
|---|---|---|---|
| `dorm.png` | 0 | 14.12 / 10.50 | 1.38 / 0.50 |
| `bunks.png` | 7.5 | 29.85 / 24.48 | 1.45 / 0.54 |
| `door.png` | 12.5 | 16.37 / 14.53 | 1.60 / 0.65 |
| `snowball.png` | 15 | 20.81 / 16.47 | 2.71 / 1.60 |
| `ceiling.png` | 18.5 | 13.84 / 9.29 | 1.88 / 0.66 |
| `screen.png` | 19.5 | 16.48 / 12.33 | 1.99 / 0.76 |

The mean colour of each picture is within 0.4 of the recording's (0.9 at 15 s), and 95 to
99 % of the pixels are within 8 (93 % at 15 s). At 15 s the ball in the hand is elsewhere, because the
player of the recording was running. The rest is the noise of the video, texts, and
the word on the screen. The previews of the dorm are drawn in the recording's size,
because the darkness in corners reaches a number of pixels, not of metres: in a window of
1920x1080 the same pictures are 3.3 to 4.4 away. The frames have to be read with BT.601
from the start (`ffmpeg ... -vf scale=2560:1440:in_color_matrix=bt601:in_range=tv:out_range=pc`).
Corrected afterwards, the red lamps come out 17 too dark, because they were cut off at 255 before.

The HUD uses a 1440-unit reference height, the supplied Jeff_good portrait,
Snowball_icon and the Atkinson Hyperlegible and Share Tech Mono distance fields.
The population values and health display are fixed for solo play (`--dorm`).

The light of the room is a sun of 0.4 without shadows and one lamp of 0.2 below the
ceiling with a range of 150 m, which shines on the corners of meshes only and has no
shadows either: the quality level "Very Low" computes no lamp at pixels. The shadows,
the darkness near walls, tree, gifts and bunks and the glow around lamps that used to
be painted here were a stand-in for occlusion and bloom. The importer keeps the
original's triangles, because lamps shine on their corners. The materials of snow,
bricks, tiles and marble bring their own textures, reliefs, heights and occlusion with
their own strengths (`assets.material`, as for the maps).

Three frames of the recording from their exact places, without bloom and occlusion
(`--dorm-preview --from`, both switched off in the settings):

| Surface | Here | Recording |
|---|---|---|
| Snow | 147, 161, 176 | 150, 163, 178 |
| Snow | 156, 169, 184 | 158, 172, 186 |
| Tiles in the sun | 101, 166, 185 | 104, 168, 189 |
| Tiles in the shade | 77, 129, 149 | 77, 127, 148 |
| Ceiling | 76, 128, 148 | 80, 130, 152 |
| Bricks in the sun | 202, 199, 192 | 200, 199, 193 |
| Bricks in the shade | 138, 138, 138 | 134, 134, 134 |
| Frame of a bed | 39, 39, 38 | 40, 40, 37 |
| Mattresses | 32, 30, 30 and 113, 59, 57 | 32, 31, 31 and 111, 59, 59 |

The black ramp in front of the door was darker here by up to (16, 26, 28) near the
door. That is the glow of the cyan strips around it: with the bloom and the occlusion
of the original it is (52, 59, 56) here and (53, 60, 58) in the recording. No number of
the room was chosen by eye.

The captured comparisons are local files under target and will be removed by cargo clean.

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
| `ButtonHoverAnim` (`ႥႤႠႡ႙ႚ႞႟ႜ႞Ⴅ`, MB `#4918`) `.ctor` (`0x177D920`), `OnPointerEnter` (`0x1779160`), `OnPointerExit` (`0x1779170`), `Update` (`0x177D6D0`) | `scaleOffset = 0.1` (`1.0 -> 1.1` on hover). Lerps scale by `dt * 25.0`, snapping to target when `dist < 0.02`. | `hover::HoverScale`, `sync_hover_scales`, `step_hover_scales` |
| `ButtonSfx` (`ႢႦႠႨ႙႟႙ႚႤႤႢ`) `OnPointerEnter` (`0x2257B0`), `OnPointerClick` (`0x13A68F0`) | Hover is a silent no-op. Click triggers `LocalAudio` (`0x182D8C0`) clip `BtnPress` (`sa0#581`) at volume `1.0`. | `menu::handle_button_clicks` |
| `MusicController` (`ႣႚႧႥႦႠႛ႟ႨႥႠ`, MB `#4460`) `.ctor` (`0x13ADFB0`), `PlaySong` (`0x13A9AA0`), `Update` (`0x13AABB0`) | `volMult = 0.2`, default fade `4.0 s`. `MenuUI.Start` (`0x12A47D0`) calls `PlaySong(Menu=2, 1.0)` playing `MainTheme` (`sa0#597`). `PlaySong` aims at `music / 10`, and `Update` multiplies that by `music / 10` again: half of the slider is a quarter of the loudness. `MusicController.Start` (`0x13A9DC0`) has begun the song already (both scripts have no order of their own, so the one with the smaller number in the scene comes first: `#4460` before `#5000`), and `PlaySong` lets what plays fade before it begins anew: 1 s of silence, then 1 s in which the song rises. It hangs under `Managers`, which outlives every scene, so the song goes on behind the curtain and fades for 1 s when the next scene is there (`MenuUI.OnDestroy` `0x12A45A0`). Separate `===AMBIENCE===` (`#1648`) loops `Lobby` (`sa0#591`) at volume `0.35` until its scene ends. | `ui::song` |
| `MenuUI` (`ႣႣႝ႟ႚႤႢႚႢ႙Ⴇ`) `Awake` (`0x12A4320`), `Start` (`0x12A47D0`), `ExitGame` (`0x12A44B0`) | Unlocks and shows cursor on menu entry; `ExitGame` quits the application. | `menu::spawn_menu`, `handle_button_clicks` |
| `WindowAnim` (`ႦႡႠႡႧႧႝႛႠႚႝ`) `Update` (`0x17FF470`) | Pressing `Escape` invokes the active overlay window's `backBtn`. | `menu::handle_escape_close` |
| `SnowCtrl` (`0x135C2E0` -> `0x1363010`) | Confirmed by Ghidra to be an anti-cheat mod-folder scan (`snowSpeed`), not particle physics. Falling snow is driven solely by Unity `ParticleSystem` `#1684`. | `ui::snow` (`source/ui/snow.rs`) |

### Main Menu scene, character, snow, post-processing, and UI assets

- **Scene & lighting (`level0`)**: 12 static environment material batches (`Blue`, `SandSnow`, `Red`, `Gold`, `SeeSaw_Mat`, `JungleGym_mat`, `Cube` swings, beach ball `mat8`/`mat12`/`mat5`, `Slide_Mat`, `White` snowballs); inactive rooms (`CrateRoom`, `InspectRoom`, `Recycle`) are excluded. Directional light `#1661` points along Unity `(-0.3214, -0.766, 0.5567)` (mirrored on Z) with color `(1.0, 0.957, 0.839)`, intensity 0.8 and soft shadows; ambient light `(0.594, 0.645, 0.745)`; no fog. All of it is computed as in the maps (see "Light and surfaces"). Only materials with `_EMISSION` in `m_ShaderKeywords` emit glow (excluding inactive `_EmissionColor` fields such as `HairDarker`'s unused pink emission).
- **Haze.** `level0` is the only scene whose surfaces reflect anything: it has a picture of its surroundings (`m_GeneratedSkyboxReflection`, Cubemap `#4` in `level0.resS`, 128², BC6H, 8 copies), which is the white haze of its sky. For it "Standard" adds `cube(reflect, 6·b) · occlusion · (1 − 0.28·max(r², 0.002)·r) · lerp(specColor, saturate(smoothness + 1 − oneMinusReflectivity), (1 − |n·v|)⁵)` with `r = 1 − smoothness` and `b = r·(1.7 − 0.7·r)`. That is about 27 of 255 on a rough thing that is no metal; without it the whole scene was too dark here. `light::ambient_in_haze` switches it on, and `standard.wesl` has a formula instead of the picture: `1 − 0.72·√(y²·(1 − 0.93·b^1.72) + 0.19·b^2.9)` for the upward part y of the direction, fitted to 6000 directions at 21 roughnesses (root of the mean square 1.65 of 255, at most 4.95). The room's wall "RoomModel" has reflections switched off and shows an even 0.6838 there (`m_IndirectSpecularColor`), less than 2 of 255 from what it gets here. There is no picture of the original's menu to compare with.
- **Figure (`CosmeticsPlayer`, `#1197`).** It stands at Unity `(0, -2.057, -1.0)` with scale 1, turned by 180° (the scale `(0.9925, 1.0315, 0.9925)` that stood here was wrong). Its child `PlayerModel` (`#666`) is 0.39 above it, scale 0.34112. The animator (`#1658`) has the controller of the players in a game (`LobbyPlayer`, `sa0#605`), and no script ever sets one of its parameters: it plays `Idle2` (`#561`) of the state "Idle / Walk" for ever, at speed 1. It neither blinks nor looks around; those scripts are only on players of a game. Usual clothes: hair `#937` ("Jeff Hair") and top `#975` (`CosmeticsManager.Start` `0xFEA150`).
- Here it is the same figure as in online play (`lobby/figures/menu.rs`), with the own clothes. Until the models are read and nothing has been missing for three frames, a figure stands there that `import_menu.py` has bent like the first moment of that clip (corners within 1 mm of it, `the_stand_in_stands_like_the_figure`). The curtain waits for the real one only if something is worn.
- In the clip's first moment the lowest corner of the feet is at y -3.92, 8 cm above the snow (-4.0). The pose that is stored in the scene stands exactly on it. That follows from the files; there is no recording to compare it with.
- **Snow `ParticleSystem` (`#1684`)**: Positioned at Unity `(8.718, 8.0, -5.5)`, Box `(75, 15, 100)`, emission rate `75/s`, max `1000`, lifetime `7.0 s`, prewarmed, start size `0.15..0.30`, constant Y force `-2.0`, Perlin noise (`strength = 0.5`, `frequency = 0.5`), size-over-lifetime curve (`0 -> 1 @ 0.0897 -> 0`), billboarded with `Circle` (`sa0#261`). It runs at `simulationSpeed` 0.75 and stands still. It touches only the hollow box `Map` (`#1626`, floor at y = -4) with dampen 1 and bounce 0: flakes start 4.5 to 19.5 m above the floor and fall for 2.1 to 4.4 of their 7 s, so about half of the 525 lie on the floor and melt there.
- **Post-processing (`LobbyPP` `sa0#902`, `GamePP` `sa0#901`)**: see "The finished picture".
- **UI (`CanvasScaler` `1920x1080`, `matchWidthOrHeight = 1.0`)**: Uses the exact imported `Vignette` (`sa0#307`, alpha `0.251`), `GradientLeftLong` (`sa0#267`, alpha `0.894`), `Logo_Full_Glow` (`sa0#340`), `SquareShadow` (`sa0#222`), and TMP SDF atlases `Roboto-Bold SDF` (`sa0#1080`) and `Roboto-Italic SDF` (`sa0#1081`) with `Roboto-Bold SDF_UNDERLAY` (`sa0#121`) black drop shadow at `(+0.7, -0.7)`. Steam-dependent panels (`Featured Items`, `Daily Quest`, `Crafting`) render offline sandbox states. Steam is only contacted when `Find Game` or `Inventory` is opened or a lobby is made under `Start Game` (see Online play).

### Main Menu Unity-to-Bevy approximations

- `CosmeticsPlayer2.Update` (`0xD4F730`) subtracts `dt * clamp(|rotVel * 4|, 40, 1500) * sign(rotVel)` and snaps to `0` at `|rotVel| <= 0.1` (`DAT_1818b3030`). Below 200 FPS (`dt * 40 > 0.2`), the raw subtraction can step across `[-0.1, 0.1]` and oscillate; `DragRotate::step_vel` clamps the final step at zero crossing so spin settles cleanly at all frame rates while preserving the measured deceleration curve.
- Steam store carousel items, daily quest progress, and item crafting are offline placeholders; `Start Game` opens the hosting window, `Find Game` the list of lobbies, `Inventory` shows what belongs to the player, and `Settings` the full 5-tab Settings window.

## Settings, Music, All 67 Maps & Noclip (`level0` + `level2..level69`)

### Settings function map (`GameAssembly.dll`)

| Game class / method (RVA) | Measured behavior | Rust |
|---|---|---|
| `PlayerSave..ctor` (`0x105F670`) | Initializes all defaults: `cameraShake=true` (`0x10`), `fov=85` (`0x14`), `sensMultiplier=1.0` (`0x18`), `inputDelay=2` (`0x1C`), `invertedHor=false` (`0x20`), `invertedVer=false` (`0x21`), `holdCrouch=true` (`0x24`), `chatEnabled=true` (`0x27`), `streamerMode=false` (`0x28`), binds `forward=W`, `backward=S`, `left=A`, `right=D`, `jump=Space`, `crouch=C`, `sprint=LeftShift`, `interact=E`, `inventory=Tab`, `drop=Q`, `leftClick=Mouse0`, `rightClick=Mouse1`, `voipKey=V`, `shadowQuality=2`, `shadowResolution=2`, `shadowDistance=2`, `shadowCascade=1`, `textureQuality=2`, `antiAliasing=1`, `softParticles=true`, `bloom=2`, `motionBlur=false`, `ambientOcclusion=true`, `vSync=0`, `fpsLimit=144`, `volume=7`, `music=5`, `micSetting=1`, `deaf=false`. | `settings::GameSettings::default`, `settings::KeyBindings::default` |
| `CurrentSettings.UpdateCamShake` (`0x104F490`), `UpdateFov` (`0x104FC40`), `UpdateSens` (`0x1052F60`), `UpdateInputDelay` (`0x10501D0`), `UpdateInverted` (`0x1050320`), `UpdateHoldCrouch` (`0x10500D0`) | Applies live gameplay fields (`fov` `50..120`, `sensitivity` `0..500` with `100 = 1.0x`, `inputDelay` `0..5` -> `QualitySettings.maxQueuedFrames`, invert flags, hold/toggle crouch) and persists via `SaveManager.Save()`. | `settings::SettingsPlugin`, `settings::sync_fps_and_audio_settings` |
| `CurrentSettings.UpdateShadowQuality` (`0x1053270`), `UpdateShadowResolution` (`0x1053360`), `UpdateShadowDistance` (`0x1053170`), `UpdateShadowCascades` (`0x1053080`), `UpdateTextureQuality` (`0x1053630`), `UpdateAntiAliasing` (`0x104F2D0`), `UpdateSoftParticles` (`0x1053450`) | Maps indices to Unity quality APIs: `shadowQuality` `0/1/2` (Off/Hard/Soft), `shadowResolution` `0..3` (512..4096), `shadowDistance` `0..3` (`param * 40` m, so 0/40/80/120), `shadowCascades` `param * 2` (`0/2/4`), `textureQuality` `3 - param`, `antiAliasing` `0/2/4/8` samples for each pixel. The steps are called "Low, Medium, High, Ultra". | `shadow`, `settings::textures`, `effect::picture` |
| `PPController.SetBloom` (`0x12D0FF0`), `SetMotionBlur` (`0x12D1110`), `SetAO` (`0x12D0FB0`) | `Bloom` only compares with 2 ("Fancy"), so "Off" shows the same as "Fast"; `MotionBlur` and `AmbientOcclusion` go on and off (see "The finished picture"). | `effect::picture` |
| `CurrentSettings.UpdateResolution` (`0x1050C30`), `UpdateFullscreen` (`0x104FE50`), `UpdateFullscreenMode` (`0x104FD60`), `UpdateVSync` (`0x1053830`), `UpdateMaxFps` (`0x1050470`) | Updates window size (on `Apply`), `WindowMode` (`ExclusiveFullScreen` / `FullScreenWindow` / `MaximizedWindow` / `Windowed`), VSync "Off, Always, Half" (`PresentMode` `AutoNoVsync` / `Fifo` / `Fifo` with every second refresh left out), and software frame pacing (`30..500` FPS). | `settings::apply_video_settings`, `settings::apply_fps_limit` |
| `CurrentSettings.UpdateVolume` (`0x1053D20`), `UpdateMusic` (`0x1050A70`), `MusicController.Start` (`0x13A9DC0`) | `AudioListener.volume = volume / 10.0` (`GlobalVolume`); `MusicController.Start` replaces the `0.2` ctor default with `CurrentSettings.music = music / 10.0`. | `settings::sync_fps_and_audio_settings`, `ui::song` |
| `ResetSaveFile` (`0xEA69E0`) | Resets all settings to `PlayerSave..ctor` defaults and overwrites the save file (`target/settings.json`). The clothes that were chosen are forgotten with it (`target/wardrobe.json`). | `settings_ui::handle_settings_clicks` |

### All 67 playable maps (`importers/import_map.py` & `source/map/explorer.rs`)

- **Build scene scan (`globalgamemanagers`)**: Crab Game contains 70 scenes total (`level0` Main Menu, `level1` `LoadingScreen`, `level2` Dorm, `level3..level69` playable maps except `level55` `WinScreen`). Zero maps use Unity `Terrain`; every map consists of active `MeshRenderer` meshes and `BoxCollider`/`SphereCollider`/`CapsuleCollider`/`MeshCollider` physics shapes.
- **Importer (`importers/import_map.py`)**: Exports all 67 maps to the ignored `target/maps/` cache (`catalog.json`, `levelN/scene.json`, `levelN/vertices.bin`, and about 100 textures as `.rgba` and 40 maps of height and occlusion as `.green` in `target/maps/textures/`), mirroring Unity's left-handed Z axis into Bevy's right-handed space, preserving UV tiling/offset, vertex colors, `_EMISSION` glow, cutout/transparent alpha modes, surface tags (`Ice`, `IceButNotThatIcy`, `Water`, `Ladder`), suns, lamps, fog, reliefs, heights, occlusion, metal and smoothness, the material of the sky, and measured spawn positions (falling back to the highest central walkable floor collider when a scene has no explicit spawn transform).
- **Facts for online games (`importers/map_rules.py`, `importers/map_signs.py`)**: `scene.json` has a number for its format (`FORMAT` in `import_map.py` and `source/map/import.rs`); older caches are imported again. Its section `network` holds what the rules and the host need: spawn zones (`SpawnZone`), the two sides of Dodgeball, the kill height (`KillPlayerOutOfBounds`), objects with shared numbers, exact trigger shapes (safe zones, jump pads, bouncing objects, panes, tiles, stage buttons), the camera flight before a round (`MapCamera`, `RotateAround`, `CameraMove`) and the texts on walls. Its list `parts` holds everything that moves, breaks or belongs to one mode; triangles and colliders of a part are relative to it. All 62 online maps were compared with a second, independent extraction: 62 of 62 maps have the same spawn zones and kill heights, and the 82 panes, 322 tiles, 32 sliding and 38 turning objects, 31 safe zones, 27 jump pads, 61 + 8 bouncing objects and 525 shared objects agree. (`level23` is a leftover test scene and is left out.)
- **Explorer & Noclip (`source/map/explorer.rs`, `source/player/controller.rs`)**: Press `N` in Dorm or any Map to toggle Noclip (`FpsController.noclip`), which swaps the player's collider to a `Sensor`, zeroes gravity/grounding forces, and flies freely along the camera look vector with your rebound movement keys (`WASD`), `Space` up, `C`/`Ctrl` down, `Shift` 3x turbo, and mouse wheel speed adjustment (`4..180 m/s`). Press `M` to open the 67-map picker, `[` / `]` to step through maps, `R` to respawn, and `Esc` for the in-game Pause Menu.

### Settings & map approximations

- Keys are saved with Unity's names (`Alpha1`, `Keypad0`, `LeftControl`), others with those that Bevy has for them. A key whose name nobody knows only loses its own place when the file is read; a file that cannot be read at all is kept as `target/settings.unreadable.json`.

- `Input Delay` and `Texture Resolution` do what they do in the original, and `Soft Particles` has nothing to do here (see "Input delay, texture resolution, soft particles"). `Chat`, `Streamer Mode`, and the voice chat (`Microphone usage`, `Microphone button`, `Deafen Voice Chat`) work online.
- `Max FPS` uses a lightweight end-of-frame sleeper when VSync is off and `fps_limit < 500`. VSync "Half" uses the same one for half of the monitor's refresh rate, where the original's driver leaves out every second refresh.
- `AudioListener.volume` counts for every sound at any time, `GlobalVolume` only when a sound begins, as in Bevy. Whatever sets the loudness of a playing sound multiplies it itself: the slide, and `sound::placed`, which also plays the menu's song and wind.
- In the Map Explorer the moving parts, jump pads and bouncing things of a map work as in Practice. Stones and tiles that break, the rising lava, timers and signs need a lobby, for which Practice in the hosting window is enough.

### Input delay, texture resolution, soft particles

- `UpdateInputDelay` (`0x10501D0`) hands the setting to `QualitySettings.maxQueuedFrames`. For 0 the engine takes two (`0x43F090` in `UnityPlayer.dll`), so "0" waits for more pictures than "1" does. `settings::delay` sets the same number for the window. Bevy asks for it only when it connects a window with the graphics card, so a change connects it again. Changed six times in 1590 pictures while a window was open: no error, no picture missing.
- `UpdateTextureQuality` (`0x1053630`) leaves out the largest `3 − setting` copies of a texture, one in a new game: the original shows its textures at half their size. This counts for the 217 textures that have smaller copies. 278 have none (icons, pictures, fonts, but also the three houses of Desert and Plains) and are always whole. None of the 495 opts out.
- All 209 textures of surfaces are "Bilinear" and repeat: linear within a copy, the nearest copy, no bias, and no anisotropic filter at the quality level "Very Low".
- `settings::textures` gives all of them one shared sampler whose finest copy follows the setting. The original saves the memory of the copies that it leaves out, ours does not. The scene of the main menu follows the setting, too.
- Not done: eight pictures of the menus have smaller copies, too, so the original shows them at half their size. The exit button and the coin are drawn smaller than that anyway (25 to 35 units), and the dark edges and rings over the whole screen are smooth. Only the round corners of the chat's frame, a picture of 32 x 32 pixels, may be a little softer in the original.
- "Soft Particles" only reaches the "Legacy Shaders/Particles", and only one of their materials is in use: `Default-Line` for the lines of trails, which it would blend over the last metre before a wall (`_InvFade` 1, `UpdateSoftParticles` `0x1053450`). Here such lines end at the wall.
- The recording that all pictures are compared with was made with the settings of a new game. Its save says so (`save_h2088338340` in the registry): shadows 2/2/2/1, textures 2, antialiasing 1, soft particles on, bloom 2, motion blur off, ambient occlusion on, field of view 85, input delay 2.

## Rendering & Scheduler Optimizations

Measured on Windows 11 Pro (AMD Ryzen 7 5700X, NVIDIA GeForce RTX 3070, 1920x1080 Borderless Fullscreen, High preset, VSync Off, uncapped FPS) using NVIDIA FrameView SDK (`FvSDKTestClient_Public.exe`):

- **Steam Crab Game (`level0` Main Menu, uncapped)**: `313.4 FPS` avg (`329.8` median, `3.19 ms`, SD `1.29 ms`, `79%` GPU / `82.8 W`).
- **CBRW pre-optimization (`level0` Main Menu, uncapped)**: `178.0 FPS` avg (`5.62 ms`, SD `0.63 ms`, `67%` GPU / `69.8 W`).
- **CBRW optimized (`level0` Main Menu, uncapped)**: `324.7 FPS` avg (`338.0` median, `3.08 ms`, SD `0.58 ms`, `62%` GPU / `71.7 W`) — surpassing Steam Crab Game in average/median FPS with `2.2x` tighter frame-time variance and lower GPU power draw.

These rates were measured before light, shadows, sky and the steps of the finished picture were those of the original.

Key optimizations applied without sacrificing visual fidelity:

- **ECS schedule execution (`source/main.rs`)**: `SingleThreadedSchedulesPlugin` switches all Main and Render ECS schedules to `SingleThreadedExecutor` while retaining `PipelinedRenderingPlugin` (Main and Render still run in parallel on two dedicated threads), eliminating multi-threaded work-stealing barrier overhead across lightweight schedules. The Render schedules are switched in `Plugin::finish`, because `PipelinedRenderingPlugin` moves the render app to its thread in the first `cleanup`; before that was found they had stayed multi-threaded. Measured with a full lobby (`--demo-crowd 38`, 1920x1080, i7-9700F, RTX 2070 SUPER, optimised build without LTO, two runs each): the dorm has 137 frames per second with one drawing thread and 113 and 121 with many (4.1 to 4.4 ms for `Render` instead of 3.1), a round of Tag 160 and 162 against 152 and 161. The graphics card needs 2.5 ms of each frame, so the processor is the limit. `WinitSettings::continuous()` avoids Bevy's unfocused 60 FPS throttle, and `GilrsPlugin` is disabled.
- **Vulkan & PBR configuration (`source/main.rs`)**: Defaults to `Backends::VULKAN` (honoring `WGPU_BACKEND` overrides), removes `InstanceFlags::VALIDATION_INDIRECT_CALL` when DX12 is absent, sets `MemoryHints::Performance` and leaves out Bevy's `DeferredPbrLightingPlugin`. No surface uses Bevy's own light or its filter for shadows, and there is no `PointLight` or `SpotLight`.
- **One table for all surfaces (`source/light/shine.wesl`)**: Bevy draws things with the same mesh at once only if their materials share their bindings ("bindless"). An `ExtendedMaterial` does that only if its extension does, and `Shine` did not, so every part of every player was drawn alone. Now its numbers and its lamps lie in tables beside Bevy's own (bindings 101 and 102, found through the index table at 100), and the functions of `shine.wesl` (`base_of`, `shine_of`, `lamp_row`, `color_at` and so on) look up what belongs to a thing. Shaders of `LitMaterial` have to use them: with a table there is no `pbr_bindings::material`. Measured with a full lobby (`--demo-crowd 38 --demo-mode 4 --demo-map 21`, i7-9700F, RTX 2070 SUPER, optimised build without LTO, two runs each by turns while other programs kept all cores busy): main menu 122 and 134 frames per second instead of 92 and 94, dorm 168 and 164 instead of 122 and 129, a round of Tag 113 and 143 instead of 89 and 94. In the round `Prepare` takes 2.2 ms instead of 4.4 and `Render` 2.8 instead of 4.1. On Vulkan a graphics card has all features that this needs or none of them (`wgpu-hal`, `vulkan/adapter.rs`). Without them each material keeps bindings of its own.
- **Shaders (`source/main.rs`, `source/settings/config.rs`)**: Bevy prepares them in the `AsyncComputeTaskPool`, which has a quarter of the cores. With three quarters, at most 6 threads, the menu lacked shaders for 0.74 and 0.79 s instead of 1.35 and 1.81 s, and the first dorm for 1.5 and 2.2 s instead of 2.4 and 2.6 s (i7-9700F, two runs each). Every `ManagedGraphicsCamera` has a `DistanceFog`, which has no colour where there is no fog: with this component Bevy draws everything with other shaders. When Lights Out added it as the light went out, the whole room vanished for a moment. With it in the dorm only, the first map prepared 20 of its 23 shaders just for that, and took 2.7 s. What comes later in a scene is shown to the graphics card with its camera, out of sight (`Rehearsal`, `Backstage`): materials of effects, players and their outlines, items in the hand, names, the smoke of steps, which was 0.14 s late the first time, and in its maps the crab, which was 0.8 s late.
- **Menu scene**: the snow runs on the processor like all particle systems (see "Particles and marks") and takes about 0.4 ms of a frame. Avian3D `Time<Physics>` pauses while on `AppMode::Menu`, and per-frame UI/audio/camera/HUD updates are change-guarded or throttled.

## Map Rendering, Screen Fades, Floor Seam Physics, and UI Hover/Scroll Fixes

Measured directly from Crab Game's `GameAssembly.dll` (`Assembly-CSharp` `methodPointers` base `0x1CE08F0`), `level0`, and `level2` Unity assets:

- **Purple/magenta map viewport (`source/map/explorer.rs`, `source/main.rs`)**: Because `Cargo.toml` omits Bevy's `tonemapping_luts` feature, `Camera3d::default()` falls back to `Tonemapping::TonyMcMapface` without its 3D LUT and renders solid `#FF00FF`. Every camera of the world is made by `effect::picture::camera`, which has `Tonemapping::None`: the original maps no tones.
- **Screen & UI fade transitions (`source/ui/fade.rs`, `source/ui/menu.rs`, `source/map/explorer.rs`, `source/settings/ui.rs`)**: Matches Crab Game's `FadeTransition` (`႟ႥႚႣႦ႞ႚႛႣႧႧ`, `level0` GO `#149`, fullscreen black `RawImage` `#4790`):
  - `FadeTransition.Awake` (`0x15F3080`): starts opaque black `(0, 0, 0, 1)` and calls `CrossFadeAlpha(0f, 2.0f, false)` (`2.0 s` startup fade-in; skipped in automated `--*-preview` captures).
  - `FadeTransition.StartTransition(duration, callback)` (`0x15F31D0`, coroutine `MoveNext` `0xF796B0`), called by `LoadMap` (`0xD3EC64`), `ShowWinner` (`0xD40F16`), and lobby transitions (`0xF793EE`) with `duration = 0.5f`: fades `0 -> 1` over `0.5 s` (it leaves all sounds as they are), executes the mode/map switch behind a 2-frame black settle hold so synchronous map imports never eat the reveal, then fades `1 -> 0` over `0.5 s`.
  - A new scene stays black until the graphics card has all its shaders (`source/ui/shaders.rs`), but at most 4 s, and so does the Main Menu at the start. In Unity the first frame waits for them. Bevy prepares them beside the game and leaves out whatever needs them, so parts of the first dorm came into view up to 5.3 s late. Measured in tours beside other work on the same PC (i7-9700F, RTX 2070 SUPER, optimised build without LTO): the menu waits 0.7 to 2.0 s, the first dorm 1.5 to 3.4 s for about 30 shaders, and a map after it 0.2 to 0.5 s for 3 or 4. Nobody sees what is behind the curtain, so clicks do not reach it, the question of the first start waits, and the win screen only begins when it opens.
  - Modal overlays (Main Menu overlays, Settings on first open, Map Picker, Pause Menu) fade their backdrop smoothly (`0.15 s` smoothstep via `UiFadeIn`).
- **Floor seam "invisible rocks" elimination (`source/player/controller.rs`, `source/world/dorm/mod.rs`, `source/map/explorer.rs`, `importers/import_map.py`, `tests/sim.rs`)**:
  - `build_solid_trimesh` welds coincident vertices on a `0.1 mm` grid and builds Avian trimeshes with `TrimeshFlags::FIX_INTERNAL_EDGES | DELETE_BAD_TOPOLOGY_TRIANGLES | DELETE_DEGENERATE_TRIANGLES | DELETE_DUPLICATE_TRIANGLES`. On a flat 1,800-triangle unwelded floor (`tests/sim.rs::floor_seams_do_not_pop_player`), sprinting lift dropped from `+0.5723 m` (`max_vy = 4.2521 m/s`, `168` bump ticks) to `0.0000 m` (`max_vy = 0.0000 m/s`, `0` bump ticks).
  - `FloorSeamHooks` (`CollisionHooks::modify_contacts` registered via `physics_plugins()` with `ActiveCollisionHooks::MODIFY_CONTACTS` on `player_bundle`) probes `2.5 cm` inward past opposing seam edges at foot level; when a flush walkable top surface sits within `2.5 cm` of `foot_bottom_y` and is flatter than the seam edge normal (`face_normal.y > outward.y + 1e-6`), it rotates the contact normal to `face_normal`, clamps penetration to vertical separation, updates `normal_speed`, and clears stale warm-start impulse. Across flush 2 m tiled `BoxCollider` floors, sprinting lift dropped from `+1.2851 m` (`max_vy = 7.1864 m/s`, `156` bump ticks) to `0.0000 m` (`max_vy = 0.0000 m/s`, `0` bump ticks), while real 25-degree ramps (`+4.36 m` climb) and vertical walls (`0.00 m` lift, blocked) stay unaffected.
  - `importers/import_map.py` keeps the colliders that a player can hit. The collision matrix in `globalgamemanagers` (`Physics Manager`) says which layers those are: Player (8) meets 6 Ground, 7 Object, 8 Player, 13 Hurtbox and 14 DetectPlayer. Layers 0 Default and 16 GroundOnly, which an earlier version treated as floor, meet no player: 168 colliders on layer 0 (88 "Cube", 30 "WaterBot", 14 "Icosphere", ...) are only decoration, and 4 boxes on layer 14 (the fence in the middle of the Dodgeball maps) are solid for players but not for snowballs.
- **UI hover highlights & scrolling SFX (`source/ui/hover.rs`, `source/sound/mod.rs`, `source/ui/menu.rs`, `source/settings/ui.rs`, `source/map/explorer.rs`)**:
  - Root cause of broken menu hover: child `ImageNode` glyphs inside buttons lacked `Pickable::IGNORE`, so Bevy UI picking stopped on the child glyph and never set `Hovered(true)` on the parent button.
  - `HoverChildImageTint` & `HoverBgTint` implement measured `level0`/`level2` Unity `Button` `ColorBlock`s (`0.100 s` fade): Main Menu & Pause text highlight `(1.000, 0.960, 0.769)` (`#FFF5C4`, `level0` #6337..#6350, `level2` #4734/#4737/#4978) paired with `ButtonHoverAnim` (`HoverScale`, `1.0 -> 1.1`, lerp rate `25.0`), and Settings `<`/`>` arrows `(0.63, 0.66, 0.75)` hover / `(0.29, 0.31, 0.41)` pressed (`level0` #5376/#5383).
  - Settings Controls (`SettingsScrollContent`) and Map Picker (`MapPickerScrollContent`) now scroll in-place by updating `Node.top` without despawning/rebuilding the UI tree on every wheel tick.
  - Approximation: Crab Game's `ButtonSfx.OnPointerEnter` (`0x2257B0`) is an empty stub (`ret`) and `LocalAudio` (`0x182D8C0`, `level0` #4785) only bundles `BtnPress` (`sa0#581`) and `hitMarker` (`sa0#575`). To deliver responsive UI hover and scroll feedback as requested, `source/sound/mod.rs` synthesizes a lighter `1.42x` pitch-shifted, `0.065 s` enveloped tick (`derive_hover_clip`) from `BtnPress`, debounced via `UiSfxCooldown` (`35 ms` hover, `45 ms` scroll/slider, with `120 ms` rebuild suppression).

## Pictures of the original's maps

`sharedassets0` holds 62 pictures of the game's maps, 1920x1080, for its loading screen. They are the only pictures of maps that come from the original itself; there is no recording of them. From where one was taken follows from known points in it: the corners of the clocks and of the walls, and the tops of rocks. `--map-preview <map> --from x,y,z,yaw,pitch,fov` takes ours from the same place (Bevy's axes, degrees, vertical field of view):

| Picture | Map | `--from` | Error |
|---|---|---|---|
| `MapImages_0012_Desert` | 3 | `-38.824,5.931,38.617,-10.955,-0.773,40.686` | 1.2 px, 9 corners and 16 rocks |
| `MapImages_0010_Plains` | 4 | `-45.589,9.935,35.918,-13.171,3.69,40.801` | 0.8 px, 8 corners and 12 rocks |
| `MapImages_0006_Icy Islands` | 6 | `-15.094,8.888,59.158,-6.766,-9.208,29.341` | 1 to 3 px at 1280x720 |
| `Icy Crack` | 21 | `14.916,5.111,66.488,13.066,-9.786,38.192` | 1 to 3 px at 1280x720 |
| `Toxic Train` | 25 | `173.180,1.542,-40.020,116.913,-12.622,27.373` | 1 to 3 px at 1280x720 |
| `Snowtop` | 34 | `12.523,88.425,56.808,22.919,-15.110,42.516` | 1 to 3 px at 1280x720 |

They show the settings of their time: soft shadows, ambient occlusion, smooth edges. Some are older than the maps: "Blueline" has green grass where level7 has white, and "Snowtop" has no clocks yet. So they are good for light, water and fog, but not for every object.

They were made in Unity's editor, where surfaces mirror the sky. The walls of Desert and Plains, whose material has `_GLOSSYREFLECTIONS_OFF`, are 5, 13 and 22 of 255 brighter in them than here, all over and whatever their texture shows, and the black clocks 6, 9 and 13. The finished game cannot do that: of its 70 scenes only the main menu has a generated cube. All others, the dorm and all maps, have neither a generated nor a custom one, and their specular colour is black. (The dorm's probe is on an object that is switched off.) `RenderSettings::UpdateDefaultReflection` then leaves the default probe without a texture, and `ReflectionProbes::GenerateDefaultSample` takes "UnityBlackCube", a cube of zeros (read in the player of Unity 2022.3). Beyond this constant the walls, the darkness in their corners and the sky agree. In "Toxic Train" the fog is thinner than the 0.01 in level25.

## Maps, light and picture

### Colours

- The original computes light and blends colours as they are written, and so does everything here that draws into the world (see "Light and surfaces"). Only the last step of the picture turns them into light.
- The interface is drawn after that step, and Bevy blends it as light. Over a background `b` the original shows `a·c + (1 − a)·b`, and Bevy `light + (1 − strength)·b` with everything turned into light. `light::finish` in Rust takes the light of `a·c` and the strength that is exact over black and over white, averaged over the three channels. In between it is up to 0.1 darker (light layers over middle grey). Windows use it (`kit::glass`).
- Black pictures over the screen keep `(1 − a)^2.2` of the light. Three ordinary layers with 1, 1 and 0.2 of the darkness give `(1 − a)²·(1 − 0.2a)`, within 0.01 of it (`kit::spawn_shade`: loading, pause, win screen).
- Suns and ambient light are kept in Bevy's units: 1 of the original is 3135.6 lx and 998 nits, because with Bevy's default exposure these make a white surface exactly 1.0 (both measured by rendering). `standard.wesl` divides by them again.
- Blend rules, read in the disassembled shaders: "Sprites/Default" and "TextMeshPro/Sprite" are ordinary; "Legacy Shaders/Particles/Alpha Blended Premultiply" (`Default-Line`) shows `c·a + b·(1 − a²)`; "Mobile/Particles/Additive" adds `c·a` and ignores the material's colour. "Standard" ignores vertex colours, so lit particles have the material's colour, whatever their start colour says.
- **Reliefs of the maps.** Unity packs normal maps as DXT5nm: the red is 1, the lean to the right is in the alpha, the lean upwards in the green. The maps took the red for the lean, so all 804 surfaces with a relief, in every one of the 67 maps, leaned far to one side: floors in the sun looked as if in the shade and took no shadows. `map::paint::unpack_relief` takes the two directions out of the picture (`Rg8Unorm`), and `standard.wesl` does what `UnpackScaleNormal` does, with the material's `_BumpScale` (0.2 to 3, and -5.86 for `IceWall`). The dorm and the menu already unpacked theirs. The figures had a second gap: Bevy leaves a normal map out if the mesh does not say which way the texture lies. 19 parts have one (crab, bat, bomb, pipe, stick, ball of fire, buckles of the backpacks, three hats), and `models::has_relief` gives them their tangents.
- The textures of the maps have smaller copies now, as in the original, so far floors do not flicker. `QualitySettings` of the build starts with the level "Very Low", where anisotropic filters are off. No readable class calls `SetQualityLevel`, and the recording confirms that nothing chooses another level: with lamps that are computed at corners, as this one asks for, its first frame was 11.85 of 255 away, with lamps at pixels 17.61 (both without bloom and occlusion).

### Light and surfaces

- **Colours as they are written.** The colour space of the build is "gamma" (`m_ActiveColorSpace`): the original multiplies, adds and mixes colours as they are written, and never turns them into light. `source/light/` does the same for everything in the world. Textures hold their colours as they are (`Rgba8Unorm`), so filters and smaller copies mix them like the original's. Every shader ends with `finish` of the module `CBRW::light::finish`, and a surface that reads the picture behind it does so with `read_back`. These two are the only places that know what the picture holds.
- **"Standard".** The formulas come from the game's own compiled programs (sharedassets0 #501, pass "FORWARD") and are written anew in `source/light/standard.wesl`, and once more in `source/light/formula.rs` with tests whose numbers were worked out by hand. In gamma space they are not what one expects from physics: what is no metal reflects 0.220916 of the light, the bright spot of a sun gets the root of it, its diffuse light is not divided by pi, and lamps and the ambient light are added up as light and turned back with `1.055 · x^0.41667 − 0.055`. `--light-preview` draws 44 plates in a hidden window and compares them with the formulas, first as in a map and then as in the main menu: the largest error is 1.4 of 255 (a steep relief), most are below 0.5.
- **Only one sun counts at every pixel.** The build runs the quality level "Very Low" with `pixelLightCount` 0. The engine shares the lights out for each object (`UnityPlayer.dll` `0x608720`): the first directional light is computed at pixels (`light::sun`), other suns go into the spherical harmonics, and up to four other lights shine on the corners of the object's mesh, without shadows, with `1 / (1 + 25·d²/range²)` (`Lamp`). When there are more, the last of the four fades as the next one gets as strong (`0x608350`), and the rest goes into the harmonics. Here up to 32 lamps shine on everything instead of four on each object; only the dorm, the win screen and effects have any. The second suns of levels 18 and 33 (0.1) are lamps very far away here, less than 0.2 of 255 different.
- **Spot lights have no edges.** For such a light the shader only learns place, colour and range (`0x609DB0`), and the harmonics know no cone either (`0x607710`). The cone only decides which things get the light at all, by their boxes (`0x60FFF0`; a ball for the others, `0x60FE80`), and those get it from all sides. Only the win screen has spot lights that are on.
- **Lights of the scenes.** Suns have an intensity of 0.5, but 0.6 in level19, 0.7 in level43, 1.08 in levels 5 and 45 and 0.4 in the dorm. Their shadows have a strength of 1, but 0.635 in levels 3 and 46 and 0 in levels 19, 31, 32, 38, 39, 40 and 41; the dorm's sun has none. The ambient light is 0.943 of white, but 0.945 in level10, 0.774 in level43 and the dorm, 0.208 in levels 5 and 45, (1, 0.59, 0.59) in level65 and nothing in the win screen. Lamps besides suns: one of 0.2 with a range of 150 m in the dorm, three in the win screen, none on any map. Code only changes shadow strengths in `DeathFromAboveBlockManager`, so the Block Drop maps 19, 31 and 32 really have no shadows of their sun.
- **What does not count.** `m_AmbientIntensity` for a flat ambient light: the first frame of the recording, from its exact place, is 11.85 off with the full colour, and 13.71 or 19.99 with 0.8 of it (as light, as written). Reflections: why they are black outside of the main menu is told in "Pictures of the original's maps". The recording agrees: the dark frame of a bed is (40, 40, 37) and has nothing of the blue around it. Only the scene of the main menu has them (`light::ambient_in_haze`).
- **Shadows and light that goes through.** Whatever has a render queue above 2500 gets no shadow. It does cast one, with as many holes as its opacity says: each group of 4 × 4 pixels of the shadow map has one of 16 patterns that the engine draws at its start (`UnityPlayer.dll` `0x6AD280`), and the filter blurs them (`light/holes.wesl`). Shaders without light have no pass for shadows and cast none. The strength of a sun's shadow travels in the opacity of its colour (`light::sun`). Graphics cards that cannot switch off the clipping of depth (`DEPTH_CLIP_CONTROL`) need Bevy's own shader for shadows (`light::make_holes`). Glass counts as solid there, which makes the middle of its shadow up to 23 of 255 too dark.
- **Walls of light** ("AdultLink/HoloShield", sharedassets43 #19) cast shadows, too: with `(1 − N·V)²` as the opacity, where V is the way to the player's eye and not to the sun, and N comes as it is between the corners, so it is shorter than one in the middle of a large face, and solid where they look away from the player. These are the domes of King of the Hill in levels 50, 59, 60, 61 and 63 and the crab's ring.
- **Fog** (`RenderSettings`, mode 3) is `exp(−(density·depth)²)` at every pixel, with the depth along the look and not the distance. 34 maps have it. Its density is 0.002 in levels 6, 10, 11, 14–17, 20, 34, 35, 37, 42, 44, 48, 49, 51–53, 56 and 65, 0.001 in 18, 27, 30–33, 38, 39, 47, 54, 62, 64 and 66, and 0.01 in 25. Lights Out sets black fog of 0.1 and ambient light of 0.09 (`GameModeLights.ToggleLights` `0xD69280`).
- **Water, lava and milk** ("Stylized/Water", sharedassets6 #22; Underwater in 24 maps, Stylized Watertest in 29, Lava in 8, Milk in level37): no light touches them. What is below is multiplied with the shallow colour and fades into the deep one with `exp(−metres of water · _DepthDensity)`, far away it all fades into the far colour, foam runs in four directions, an edge of light stands around whatever is in it, and two waves move the corners of the mesh. Fog is computed at the corners, which are hundreds of metres apart, so it gets thicker in a straight line between them. The sparkles, the bending and the light from below of the shader are switched off in all four materials. `MaterialOffset` moves nothing on water in the original either, because the shader has no `_MainTex`. Cameras keep the depth (`DepthPrepass`) and a picture of everything solid (`ScreenSpaceTransmission`) for it.
- **Materials.** 326 of the maps' materials use "Standard", 9 its "Specular setup" (their own `_SpecColor`, no metal), 8 "TextMeshPro/Sprite", 4 water, 4 walls of light. The importer writes height maps (`_Parallax`, only with `_PARALLAXMAP`), occlusion with its strength, maps of metal and smoothness, reliefs with their strength, and tiling and offset of each material; whether something is solid says `_DstBlend` and not the opacity of its colour. "Standard" always culls the back, shaders without light never do. 12 of 163 textures are larger than 1024 pixels; an earlier importer had made them smaller. Signs do not repeat their textures.

### The sky (`source/map/sky.wesl`, `sky.rs`, `importers/map_sky.py`)

- The 66 maps with players, the dorm and the main menu use the shader "Skybox/Cubemap Extended" (sharedassets0 #519, read in its compiled programs). The win screen (`level55`) has no sky, the loading scene (`level1`) Unity's own. For a direction `v` in Unity's world: `a = 1 − radians(_Rotation + _Time.y·_RotationSpeed)` (one radian is added to every angle); place in the picture `(v.x·cos a + v.z·sin a, v.y, v.z·cos a − v.x·sin a)`; `c = picture·2·_TintColor·_Exposure`; `f = min((|v.y|/_FogHeight)^(1 − _FogSmoothness), 1)·(1 − _FogFill)`, then `f = 1 + _FogIntensity·(f − 1)`; result `unity_FogColor + f·(c − unity_FogColor)`. `_Rotation`, `_CubemapPosition` and `_FogPosition` are 0 everywhere. `_Time.y` starts with the scene; the speed is 0.2 degrees a second.
- Four materials. Day (sharedassets2 #13; levels 2–5, 7–9, 12, 13, 21–26, 28, 29, 36, 41, 43, 45, 46, 50, 57–61, 63, 67–69): tint (0.378, 0.529, 0.594), no fog. Fog (sharedassets6 #4; 6, 10, 11, 14–17, 20, 34, 35, 37, 42, 44, 48, 49, 51–53, 56): tint 0.5, intensity 1, height 0.492, smoothness 0.236. Lava (sharedassets18 #11; 18, 19, 27, 30–33, 38–40, 47, 54, 62, 64–66): fill 1, so the fog colour everywhere. Main menu (sharedassets0 #20): exposure 0, white fog, `1 − 0.713·|y|^0.99`.
- The sky takes `m_FogColor` also where `m_Fog` is off. The reflection picture baked into `level0` shows it: it is that sky within 2.4 of 255 (mean 0.73).
- The game never sets the sky or the fog colour while it runs, so the sky stays bright in Lights Out.
- All share one picture, "Polyverse Skies - Blue Sky" (sharedassets0 #602, six faces of 2048², no smaller copies, so the setting for the texture size does not touch it). It is kept as BC7, 25 MB instead of 75: mean error 0.018 of 255, more than 2 at one place in about 3700. Lava maps do not load it.
- It is drawn as one triangle over the whole screen at depth 0, the far end of Bevy's reversed depth, in the pass of the opaque things, without writing depth. Bevy gives everything at depth 0 the motion of the turning camera. Colours are mixed as written; the last line of `sky.wesl` is the only one that turns them into light. The clock of the shaders starts anew after 3600 s, which is exactly two turns.
- Unity's (x, y, z) is (x, y, −z) here. The developer's pictures of the loading screen confirm it: clouds of levels 52 and 51 correlate with 0.91 and 0.87, mirrored with 0.50 and 0.52. The sky of level 10 is within 7 of 255 of its picture.
- `importers/check_sky.py` compares ten directions with the game's files: middle within 1 of 255, mean at most 0.05, at most 0.02 % of the pixels off by more than 2.
- A full screen of sky costs 0.06 ms on the graphics card (RTX 2070 SUPER) and 0.12 ms a frame.

### Shadows of the sun

Read in the game's own engine (`UnityPlayer.dll`, Unity 2020.3.21; its functions were found by comparing them with a player of Unity 2022.3 whose names are public). `source/shadow` does the same.

- `CurrentSettings.UpdateShadowDistance` (`0x1053170`) sets 40 m for each step, so there are no shadows at "Low" and they end at 80 m in a new game. `UpdateShadowCascades` (`0x1053080`) sets 0, 2 or 4 pictures, `UpdateShadowResolution` (`0x1053360`) their size, `UpdateShadowQuality` (`0x1053270`) none, sharp or soft edges. `OverrideShadowSettings.Awake` (`0xDEF3B0`) in levels 19, 31, 32, 38, 39 and 40 asks for 160 m and shadows whatever the player has set. The suns of levels 18, 19, 31, 32, 33, 38, 39 and 40 have sharp edges, all others soft ones. All lights have the bias 0.05 and the normal bias 0.4.
- The shadows end in a sphere with the radius `(1 − o)·D`, whose middle is `o·D` in front of the camera, with `o = 0.4·(1 − fov/180)` (`0x5CD6C0`). They get lighter over the last fifth of `D`.
- The view is cut into slices that end at `near + (D − near)·s·f`: `s = (o + √(o² + L²·((1 − o)² − o²))) / L²` is the share after which the corners of the picture leave that sphere (`0x5AE22F`), `L²` is `1 + k²` with `k` the slope of a corner, and `f` is 1/3 and 1 for two pictures and 1/15, 1/5, 7/15 and 1 for four (quality level "Very Low"). Around each slice is the smallest sphere (`0x5D4B7C`), its middle at `min(end, (start + end)/2·L²)`. In a new game at 16:9 the slices end after 11.05 and 32.80 m, and the spheres have radii of 20.66 and 61.30 m.
- The sun takes a picture of each sphere, 10 texels wider than it (none with one picture), which moves by whole texels. Its side is the next power of two of 3.8 times the longer side of the window, halved for every step of the resolution below the highest, from 32 to 4096, and halved again for two or four pictures. At 1920x1080 a new game has two pictures of 2048 texels, 2.0 and 6.0 cm each.
- What casts a shadow is moved 0.05 m away from the sun, and inwards along its normal by 0.4 texels times the sine of the angle to the light, 3.65 times as much for soft edges (`0x5AA650`). Nothing is done where the shadow falls.
- Soft edges are a tent of 7 x 7 texels, looked up at 16 places. Sharp ones are one comparison of 2 x 2 texels.
- Differences: the original first makes a picture of all shadows on the screen from the depth of the scene and then lights with it. Here each surface looks them up itself, which gives the same number for the same place. Things that let light through get no shadows from the sun, as in the original. All cameras take the size of their pictures from the window.
- Inferred: that the light fades over exactly a fifth, and that it ends at the sphere, was read in the 2022.3 player only.

### The grass of Desert and Plains

- `GeometryGrassPainter` holds 9941 points in level3 and 16422 in level4. The shader "Custom/Grass Geometry Shader 3" grows up to four blades of 11 corners out of each. `map::grass` grows them once, while the map loads; `grass_wind.wesl` does what changes with time.
- Height 2 m, less by up to 15 %; width 0.25 m; a tip leans over by up to 0.38 m. Which blade gets what is decided by `frac(sin(dot(p, (12.9898, 78.233, 53.539)))·43758.5453)` with the place `p` inside the object. Graphics cards compute such a sine differently, so the tufts of the original look a little different on every card.
- Wind: `(sin(t + x) + sin(t + 2z) + sin(0.1t + x), 0, cos(t + 2x) + cos(t + z))·0.05` metres with `t = 2.5·seconds`, more at the tip than at the foot. The player pushes away what is nearer than 5 m, by 0.8 m at most, and tips half as far again. `ShaderInteractor.Update` says where that is and is never told of a death, so the grass stays bent where a player died.
- After 40 m (Desert) and 15 m (Plains) blades disappear one by one over the next 100 and 194 m.
- Colour: `c·sun·shadow + 0.2·c·(1 − shadow) + 0.4·c·ambient` in written colours, with `c` from the lower to the upper colour. The sun's direction does not count, and shadows do not fade with the distance on it. The shader's own shadow pass knows no bias, so blades have faint stripes of their own shadow, in the original's pictures too.
- Check 1: the eight compiled geometry programs of the original (four for the picture, four for the shadows) were run by an interpreter for random tufts, cameras, players and times. 21461 corners are at most 0.025 mm from ours, and the number of blades is always the same.
- Check 2: pictures from the same place, colours at the 25th, 50th and 75th percentile of brightness in the grass in front (600..1080, 760..1030):

| | 25 % | 50 % | 75 % |
|---|---|---|---|
| Desert, original | 186 169 111 | 199 182 115 | 207 192 118 |
| Desert, ours | 196 179 116 | 199 181 118 | 207 192 117 |
| Plains, original | 63 158 58 | 74 172 68 | 82 187 75 |
| Plains, ours | 67 167 61 | 74 178 67 | 80 191 73 |

  The darkest quarter is the feet of the blades, which ambient occlusion makes darker in the original.

### The finished picture (`source/effect/picture`)

The original uses Unity's "Post Processing Stack v2". These are the same steps in the same order, read in the game's code, its compiled shaders and the profiles "GamePP" (`sa0#901`) and "LobbyPP" (`sa0#902`). `importers/import_picture.py` takes the lens dirt, 64 pictures of noise and the two tables of SMAA from the installed game.

- **Written colours.** Every shader of the world ends with `finish` (`source/light/finish.wesl`), which leaves a colour as it is written. Blending, multisampling and all steps work with these numbers, as in Unity's gamma space. The last step turns the picture into light, because Bevy draws the interface on it in light. A new material ends with `light::finish` and has textures without an sRGB format; a new camera is `picture::camera(Lens::...)`. Two tests read all sources for `finish` and the camera; nothing checks the format of the textures.
- **Cameras.** "Main Camera" has a far plane of 3000 and only multisampling. "MapCamera" (the flight over a map) and the cameras of menu and win screen have 1000 and SMAA. "GunCam" draws the item in the hand after all steps. The object "Managers" (`level0` #65) survives every change of the scene (`Awake` `0xDE02B0`) and brings "GamePP" along, so menu and win screen have its occlusion and bloom, and "LobbyPP" adds the depth of field.
- **Order** (`PostProcessLayer.RenderOpaqueOnly` `0x458A70`, `Render` `0x458BF0`, `RenderBuiltins` `0x456AB0`, `RenderFinalPass` `0x457630`): occlusion after everything solid and the sky, before water and whatever lets light through; depth of field; motion blur; bloom; SMAA; noise.
- **Occlusion** (`MultiScaleVO` `0x812BD0`, `0x814650`, `0x8152B0`, `0x815CE0`, `0x816340`): intensity 0.37, thickness 1.85, tolerances `10^-4.6` (blur) and `10^-12` (upsampling). Fog takes it away again. Its reach is a number of pixels, so only pictures of the same size can be compared. Unity's pictures begin with the lowest row. Where the rows do not divide by 64, the second step reads zeros beyond the last one, like something right before the eye: at 1440 rows a band below the upper edge is up to 5 % darker, in the recording as well.
- **Bloom** (`BloomRenderer.Render` `0x804870`): threshold 1, knee 0.5, diffusion 7.5, lens dirt 1, strength `2^(1/10) - 1 = 0.0718`. It is made of written colours and added as light. `PPController.SetBloom` (`0x12D0FF0`) only compares with 2 ("Fancy"), so "Off" shows the same as "Fast".
- **Depth of field** (`0x80C240`, `0x80BDE0`): 12.8 m, f/0.5, 46 mm on a film of 24 mm, whatever the field of view; 22 places in a disc of at most 10 pixels.
- **Motion blur** (`0x8115B0`): 270 degrees, 10 samples, no way longer than 5 % of the height. The sky is smeared, too. Bevy's motion vectors are only drawn while it is on.
- **Edges.** `UpdateAntiAliasing` (`0x104F2D0`) asks for 0, 2, 4 or 8 samples; a card that has fewer takes the next lower number. SMAA (`0x469A50`, "High") finds edges by colour from 0.1 on, with 16 steps along a line and 8 along a diagonal.
- **Noise** (`Dithering.Render` `0x80D3A0`): one of 64 pictures of blue noise, placed anew in every frame, moves a colour by less than 1/255.
- **Hits** change nothing here: `SetChromaticAberration` (`0x12D1070`) is only called with 0 (`Reset` `0x12D0FA0`). Red edges belong to the interface.
- **Settings.** Another number of samples, or motion blur, needs other shaders for everything. The last finished picture stays until the graphics card has them.
- **Differences.** The item in the hand has no occlusion and no motion blur, but it shines, which it does not in the original. With several samples the occlusion reads the first one, the original a depth of its own with one sample; that only shows at edges. The interface is blended in light by Bevy.

### The recording's colours and camera

- Its header says BT.709, but its colours are stored with the matrix of BT.601. Only then do known colours of the interface come out right: the label (255, 127, 113) reads as (254, 128, 114), with BT.709 as (255, 140, 112). The ring of the health, 0x40FF00 in the game's files, reads as (60, 255, 8) and with BT.709 as (46, 224, 0). `ffmpeg` and players believe the header, so they show grey rightly and strong colours up to 18 of 255 wrong. Right: `ffmpeg -i <recording> -frames:v 1 -vf "scale=2560:1440:in_color_matrix=bt601:in_range=tv:out_range=pc" ref601.png`.
- The camera of its first frame: `--dorm-preview --from -24.9932,-16.3645,14.8834,-58.6682,-1.1521,85`, found from 517 corners (median error 0.13 px of 2560). From there the dorm is 2.1 of 255 away on average, drawn at 2560x1440 and compared at 1280x720. The places of five more frames are in `source/world/dorm/mod.rs` (`VIEWS`), see "Visual comparison pass".

### What moves by itself

- **Snow, wind and dust** (`importers/map_air.py`, key `air`, `source/map/air.rs`). Wind: 3, 4, 10, 14, 16, 25, 27, 30, 34, 42, 44, 47, 49, 51, 52, 54, 56, 62. Snow: 6, 11, 13, 15, 17, 20, 21, 28, 29, 34, 35, 37, 46, 48, 67. Dust: 25. `FollowPlayerCamera.Update` (17f8da0) moves wind and snow to the first active camera in every frame, the snow 10 m above it; the dust stands still. Particles live in the world and touch nothing.
- Snow: 50 flakes per second for 5 s, 0.15 to 0.5 m, from a box of 75 x 15 x 100 m, pulled down by 2 m/s². In 11, 13, 21, 28, 29, 34 and 67 it is 75 per second and 1.3 times as fast. Wind: 15 per second for 5 to 7 s from a box of 167 x 18 x 167 m, pulled along x by 4 to 7 m/s² (3 and 4: 2 to 4). Over lava (27, 30, 47, 54, 62) glowing sparks only swirl. At the train the wind has 200 m/s and shows only its trails, the dust 120 m/s.
- **Film of level7** (`importers/map_screens.py`, `source/map/screen.rs`): "KarlsonVibe" (`sharedassets7.assets` #9, 1280x720, 60 pictures per second, 259 pictures) runs into a 640x360 texture on a canvas of 4.294 x 2.495 m, without light and fog. The canvas faces the wall behind it, so everybody sees it mirrored. All pictures lie on one BC7 sheet of 60.8 MB, in memory only while level7 is loaded. BC1 would be half as large, but has 32 to 35 dB instead of 41 to 48.
- **Loading film** (`importers/unity_films.py`, `source/lobby/waiting.rs`): "Buffering" (`sharedassets0.assets` #620, 38 pictures, 0.633 s) has its colour in the left half and its opacity in the right half. `VideoPlayer::Render` lays it over transparent black, so the texture holds colour x opacity and the square of the opacity. "Hidden/VideoDecode" computes in 64ths: R = 74(Y−16) + 102(Cr−128), G = 74(Y−16) − 25(Cb−128) − 52(Cr−128), B = 74(Y−16) + 127(Cb−128).
- Films are decoded by Windows' Media Foundation, otherwise by `ffmpeg`.
- **Doors of the saloons** (`importers/map_loose.py`, `source/online/doors.rs`). They have no script, so every computer swings its own. Body: 2 kg, no gravity, angular drag 0.05. Hinge: spring 30, damper 1, limits ±90°, bounciness 1 from 0.2 rad/s on. Unity makes a PhysX D6 joint of it (2022.3: `ReleaseAndCreateJoint` 0x6C2850), whose pull is −30·2·sin(θ/2) − ω. With 5.61 kg·m² around the hinge the period is 2.72 s, and the swing fades by 0.15 per second. A door that is pushed against its limit harder than its spring pulls back stands like a wall for the next step.
- **Balls of level48**: `Ball` is on layer 6, `Ball (1)` on layer 0, and neither meets the ground (6). They fall through it after about 0.5 s and 2 s, so they are left out.
- **The sun's `Animator`** has one clip, "Speak", which moves a muscle of a humanoid. The sun has no avatar, so nothing happens.

### Map data (`scene.json`)

- Every batch, collider and sign of something that moves, breaks or belongs to one mode names its `part`. Colliders also name the material they are drawn with (`look`), because the pieces of a hit wall are made of it. Of the 2573 solid colliders 36 have none.
- Signs (`importers/map_signs.py`): 69 round clocks, 69 freeze clocks, 68 hat boards, 15 hill boards, the three texts and the coloured panel of Bustling Buttons and the countdown of the dorm. The coloured panel covers the texts in the original too, the round clock of the dorm hangs inside the large screen, and that of the tile map level41 behind the wall of clouds.
- Kinds of parts by level: statue 3, 4, 46; stones 5, 6, 15, 16, 17, 35, 45, 49; platforms 10, 51, 52, 54; falling blocks 19, 31, 32; slab 38, 39, 40; stage 43; boulders and rising lava 47; pulsing lava 62; crab 64, 65, 66; walls of light 43, 50, 59, 60, 61, 63; a shaking camera on the train 25. The shadow of the slab grows only below the slab.
- 38 levels have a surface that splashes (`WaterSplash` 1296950), all of them boxes: lava in 47 and 62, which rises and falls with its box, and water in the others, in 50, 59, 60, 61 and 63 only for King of the Hill. Whoever comes in with at least 2 m/s splashes, once in 0.5 s for each player and surface, if the camera is within 50 m. Every computer finds that out alone.
- 23 levels have snow piles (6 to 41 each). Other shared objects are the ready button of the dorm, the stones, and leftovers in 23, 46 and 53.
- "AdultLink/HoloShield" (the walls of light and the crab's ring) is repeated: with `f = (1 − N·V)²` as the opacity its colour is `main · brightness(pattern at 0.1·uv + t·(0.1, −0.1)) + edge · f`; the four materials of the game differ only in the two colours, which reach 7.1 times white. On top comes the spot that the sun leaves on a rough surface without a colour (`gloss`), up to 0.16 of the sun at the rim that looks towards it, without shadows. For the opacity N is not made as long as one again (program 7 of the pass "FORWARD"): on the domes, whose faces are large, it is 0.954 long on average, and with N made one long they were up to 0.067 too clear. The noise and the second pattern of the shader have a strength of 0 in all four. The original also lays fog over the crab's ring, 1 % at 100 m in levels 64 and 66 and 4 % in 65; here it has none.
- **Sounds** (`importers/map_sounds.py`, key `sounds`): every `AudioSource` that plays on its own, 127 in the 67 maps, with clip, loudness, pitch, loop, share of its place (`blend`), Doppler level, roll-off, place, part of the map, filter with all values, and `walls` if it has `DiffuseAudio`. The 14 clips are written once for all maps into `target/maps/sounds` (58 MB).
- All of them loop at pitch 1. Without a place: City 0.35 (level 7, 8, 9, 12, 13, 21, 22, 24, 26, 28, 29, 36, 41, 50, 57, 59, 60, 61, 67, 69) and 0.45 (63); Wind 0.25 (10, 14, 27, 30, 31, 34, 38, 42, 44, 47, 51–54, 56, 62), 0.35 (6, 11, 15–18, 20, 32, 33, 35, 37, 39, 46, 48, 49, 64–66), 0.4 (58, 68) and 0.5 (25); water 0.25 (10, 14, 34, 42, 44, 51–53, 56) and 0.35 (6, 11, 15–18, 20, 32, 33, 35, 37, 39, 48, 49, 64–66); Lava 0.55 (27, 30, 31, 38, 47, 54, 62); Lobby 0.35 (2, 43); Room 0.17 (19, 40) and 0.05 with reverberation (5, 45); Seagulls 0.15 (18, 33); Train 0.7 and traintracks 0.6 (25); the film's music 0.35 (7).
- With a place: radios 0.65 behind a high pass at 2000 Hz, up to 10 m (2, 3, 7, 16, 21, 43, 49, 57, 58, 62, 63, 68), 6.25 m (59), 6 m (12) and 5 m (24); the walls of light 0.2 up to 40 m (50, 59, 60, 61, 63); the statue's hum 0.4 up to 500 m (3, 4, 46); a fuse 0.35 that was left over in 23 and 53. `level55` has none.
- `level55`, the win screen, is imported like a map but is not in the catalog.

## Online play

The code is in `source/net` (the protocol, without Bevy's schedules), `source/voice` (the same for the voice chat), `source/online` (the running game, without a window) and `source/lobby` (everything that is seen and heard). It follows Crab Game 1.362 (`Application.version`, Steam app 1782210): the readable C of 422 classes from Il2CppDumper and Ghidra, doubtful places in the disassembly, and the serialized scenes, prefabs, clips, materials and script fields read with UnityPy. Every topic was worked out twice without knowledge of the other result, and the two were compared. The open host mods of lammas321 (MIT) served as a second opinion on packets and on what hosts do to clients; no code was taken from them. The address of the original's function stands beside every constant in the source. The obfuscator's dead copies are a trap here too: the call counts, not the name.

### Function map

| Game (RVA) | What it does | Rust |
|---|---|---|
| `Packet` (12a4280, 12a2980, 12a3bc0) | `i32` length, `i32` id, fields without padding, little endian. Texts are a count and ASCII; every other UTF-16 unit becomes `?` | `net::wire`, `net::packet` |
| `SteamPacketManager` (9dcfb0, 9be290, 9b56e0) | Channel 0 host to client, channel 1 client to host **and player to player**. Clients listen only to the owner of the lobby, except for ids 0, 13 and 14. A packet to oneself is handled at once | `net::transport`, `net::session` |
| `SteamManager.Start` (114f5f0), `OnEnable` (114ef90) | 250 000 bytes/s, a look for broken connections every 10 s, handshake with id 0. The original leaves the search for Steam's relays to the first message, here it begins with Steam itself | `net::steam` |
| `SteamManager.LobbyEnter` (1154970), `LobbyManager.StartLobby` (d123d0) | The nine settings of a lobby, version check, refusals | `net::lobby` |
| `ClientHandle.ActuallyLoad` (d47df0), `LoadingScreen` (12ac400, 12ae680), `GameManager.RequestSpawn` (e2b0f0) | Load, ask every second to be let in (at most 10 s), ask for a body every 5 s | `net::session` |
| `PlayerServerCommunication` (d8b920, d88880, d8c920) | Own position and view, unreliable, straight to every member: 10/7/4 positions and 5/2/1 views a second below 45 m, between, and from 80 m on, only after 0.1 m or 4 degrees | `net::movement` |
| `OnlinePlayerMovement` (ae7090, ae8110, ae74d0, ae73b0) | The others glide after the last position with 13/s and bend with the view | `net::movement`, `online::others`, `lobby::figures` |
| `GameManager.PlayerTookDamage` (e29340), `PlayerStatus` (103b3b0, 103c8c0) | Health counts only while the round is on and is known only to its owner | `net::round` |
| `CosmeticsManager` (fea150, fe8a70, fe9190, fe9ba0, fe9cd0), `PlayerSave` (`save_h2088338340` in the registry) | What is worn at the six places, and that something sold is not worn any more | `net::wardrobe`, `lobby::inventory::choice` |
| `SteamInventory` (d8fd60, d902e0, d90420, d90f70, d93010; d997d0, d8d1d0, d923a0, d945c0) | What belongs to the player; and everybody sends the items that they wear as a list signed by Steam, and Steam says whether it belongs to its sender | `net::steam::belongings`; `net::outfit`, `net::steam::items` |
| `OnlinePlayerCosmetics` (fa6900, fa6120, fa6750, fa7100, fa7230, fa74a0) | What the lists look like on a figure | `figures::wardrobe` |
| `GeneralUiInventory` (ae9bf0, ae9b20, ae9fd0, aeab00, ae94d0, ae9510, af6eb0, af3840), `UpdateInventoryInGame` (17f4190, 17f40f0), `TopNavigate` (14d8de0) | The page "Inventory" in the menu and in a lobby | `lobby::inventory::{page, shelf}` |
| `MenuUiItemsDisplayDetails` (13e6140, 13e5f20, 13e6060, 13ff8a0), `CosmeticItemUtils` (17aa720, 17a9590, 17a9a80, 17aa410) | A thing on the page, and its colours | `inventory::page`, `lobby::goods` |
| `GeneralUiInventoryItemHover` (15e0af0, 15ea170, 15dfc40, d945c0), `GeneralUiInventoryItemClick` (1460140, 146dd20, 145fa20, 145fc90) | The box that describes a thing, and the menu after a click | `inventory::details` |
| `MenuUiRecycleItemDisplay` (eb0c60, eb0d90, eb1a10), `MenuUiRecycleItemDisplaySpin` (18054c0, 1807140) | The window in which one thing is looked at | `inventory::inspect`, `figures::exhibit` |
| `Settings.ResetSaveFile` (ea69e0), `SaveManager.NewSave` (1060bf0) | Forgets the own clothes as well | `settings::ui`, `inventory::choice` |
| `PunchPlayers.Punch` (ceb020), `ItemGun.TryUse` (118c560), `ItemMelee.TryUse` (14191a0), `ThrownSnowball` (172ff00, 172f5b0, 172f680) | The attacker decides what was hit and tells the host | `online::combat`, `online::aim` |
| `DetectItems` (be4710, outline bddf00), `PlayerInventory` (1019530, 101a4c0, 101aee0) | What can be used, four slots, 0.5 s until an item is ready | `online::things`, `net::hands` |
| `MoveCamera` (136c720, 13724c0, 136fa40), `MapCamera` (124f3f0) | 4 s with the own body, then orbit or free flight; the flight over the map before a round | `online::view` |
| `GameLoop` (e15aa0, e15680, e16180), `GameMode` (105cb90, 105c450, 105d330), `ServerHandle`, `GameServer` | The host: rounds, spawns, items, all modes | `net::host` |
| `SteamworksP2PCommsNetwork` (114a7c0, 120fd60, 1359f30) with the library Dissonance 8.0.2 | The voice chat has messages of its own: big endian, on Steam's channels 144984105 (to the voice server, which is the host) and 144984106 (to everybody else) | `voice::wire`, `voice::session` |
| `VoiceBroadcastTrigger` (f30490, f30920), `DissonancePlayer` (17f6040), `VoiceChatTransform` (151e230), `PlayerManager` (ee25c0) | To whom this player speaks, and where voices come from | `net::round::voices`, `online::voice` |
| `PlayerVoice` (1529240, 1529070), `MicIcon` (1711da0) | Mouths that move, and the microphone beside the health | `figures::jaw`, `hud::status` |
| `MenuUI.Start` (12a47d0), `MicSetting` (1519640, 151aee0), `ScrollSettings` (1037f10, 103a940) | The first start asks how the microphone is to be used (here until somebody has answered). A setting with a few values stands between two arrows, and there is none where the values end | `lobby::welcome`, `kit::Chooser` |

`source/net/packet.rs` lists all packets (0–36 from clients, 1–78 from the host) with their fields and says who sends them.

### What a guest has to know

- **Movement never goes through the host.** Whoever has no connection to a member does not see them. The first messages of a new connection are often lost on today's Steam, so the client asks for the map every 3 s (the original every 10 s), greets the host first and the others once it has answered.
- Lobbies of the community's FloatingPlayerPatch have the setting `lammas123.FloatingPlayerPatch`: their host passes movement on as packets 22 and 23. The client then only talks to the host.
- The host counts whoever lives when packet 9 arrives as a starter of the next round. Late comers watch until the lobby is back in the dorm. The map is played as long as the host says; only the host ends rounds and the win screen (11.0 s).
- Kicks and bans come as packet 8, but whoever comes back after a ban hears nothing any more, and the original then stays on the loading screen. This client leaves after 15 unanswered questions in a row, for the map or for the door, or when Steam no longer lists it as a member.
- **How many players may come** is asked of Steam (`GetLobbyMemberLimit`), as in the original. It counts for "Players: 3/15", for the player list, and for the countdown, which is short when a lobby is full. An original host also names it in packet 6, but only once, and nobody hears it when that gets lost.
- **What a host punishes:** using or reporting damage with the Rifle (0) or the Double Barrel (3), damage sources below −2, and negative sources against somebody else lead to an automatic ban by the original (`ServerHandle.UseItem` bfb4e0, `PlayerDamage` bebb60). The client cannot send any of them (`FORBIDDEN_ITEMS`, tested). Hosts with CrabGameAntiCrasher also drop non-finite numbers, directions that are neither zero nor of length 1, and too frequent packets (positions 10/s, views 5/s, held item 5/s, drops 0.5 s apart, item uses at the weapon's own rate); the sending rules stay below all of these.
- **Changed and unchanged installations.** The lobby setting `AllMaps` does not speak of maps: it is `False` when the host's game has no traces of mods, and the original then refuses clients that have some. This program is not the original, so it never pretends: it hosts with `AllMaps` = `True`, hides unchanged hosts in the list unless asked, and asks before it joins one. The hidden fields with which the original reports mod loaders are not imitated.

### Evidence without a live lobby

The protocol has not met an original game yet; that needs a private lobby with people who agree. Until then:

- `tests/net.rs` compares bytes with packets worked out by hand from the original's writers. `tests/net_session.rs` checks the times and answers of one player. `tests/net_host.rs` plays every mode from the dorm to the winner with a host and seven players in one process and fails when anybody sends something a host complains about, or when two players disagree on scores, roles, clocks or who is alive.
- `tests/online.rs` and `tests/online_modes.rs` run the game's schedules without a window: moving parts, stones, tiles, slabs, lava, the crab, snowballs, melee, pick up and drop.
- `--lobby-preview` walks through the windows and one round of any mode with a made-up host and writes pictures; the pictures were compared with the recording of the dorm and with the original's layouts, not with recordings of the modes, because there are none.
- `--demo-monkey <minutes>` presses random keys and buttons in made-up lobbies. It accepts invitations at any moment, leaves, comes back into rounds that go on, and hosts lobbies of its own. Meanwhile the ping is between 10 and 250 ms, one of twenty unreliable messages gets lost, guests come and go, the line between two players breaks for a while, hosts vanish or throw the player out, and the window changes its size (a minimized one has none). It fails when the program ends early, stays on one screen, or puts something at a place that is no number, and the log counts entities, meshes, materials, images and sounds after each change of the screen, so that a leak shows. One did: Bevy never gives up the letters of a font of the system, and each new text in one can leave 2 MiB behind (`forget_unused_letters` in `source/ui/caption.rs`). Automatic runs save no settings, and hidden ones have no loudspeaker; with `--record-sound` they write what would have been heard to `target/sound.wav`. Its first find: whoever accepted an invitation while they were in a lobby ended the program, because a system lost the lobby in the middle of a frame. Lobbies change between two frames now (`change_lobby` in `source/lobby/journey.rs`).

### The first test with the original

One person hosts a private lobby in the original (a host with mods, or one who knows that this program joins) and gives its number to the other, who enters it under "Find Game" or starts with `+connect_lobby <number>`. With `--record-packets` the program writes every message into a file, and the lines of the console between them, so that the test can be looked at afterwards; bytes stand behind those messages that this program would have written in another way. The console names every step, and the last line that appears tells where to look:

| Line | It comes | If nothing follows |
|---|---|---|
| `Steam knows this program as Crab Game` | when Steam has accepted the program | |
| `No Steam: …` | instead, when Steam is not running or the account does not own the game | the window says the same |
| `In lobby …: … host Modified, …` | when Steam has let this player in, with the lobby's settings | `Not staying there` names the reason: the version, or a host without mods |
| `The host has not named a map yet. Connection: …` | every 3 s until the host answers packet 6 | `Closed` or `Opening`: Steam finds no way to the host, and `No connection to player …` has Steam's own words and the state of its relays (`Current` is good). `Open`: the host ignores packets 0 and 6 |
| `The host goes to map … with mode …` | with packet 9 | `The host's packet … is of no use` names what could not be read |
| `Map … is loaded` | when this computer is done | from here on it sends packet 9 every second |
| `The host lets this player wait: …` | with packet 10 | the host itself still loads |
| `The host lets this player in` | with packet 11 | |
| `Player … wears the items […]` | when Steam has read a list, first the own one | `Steam cannot say …`: the usual clothes stay |
| `Nobody knows what was in the crate of player …: …` | when somebody has opened a crate and Steam could not read its list | there is no line in the chat about it |
| `This player stands in the map` | with the first packet 17 for this player | `The host has not placed this player …`: it ignores packet 11 |
| `This player watches the round` | instead, with packet 18, for everybody who comes while a round is running | |
| `Movement comes straight from player … to …` | with the first packet 13 or 14 of each connection | whoever stands still while others see them walk has no connection to this player |

Players appear only with the last four digits of their number. Whoever hosts reads the lines above about their own player, and `In lobby …` without the settings, because these are written right after it. The guest is in the lines that begin with `Player …`, in `No connection to player …` and in `Movement comes straight from player …`. A host's own console says `Ignored … of player …: it …` once for each kind of packet that breaks a rule.

The voice chat has lines of its own. The first two come in every lobby, also in one without voice chat, because the original does the same:

| Line | It comes | If nothing follows |
|---|---|---|
| `Voice chat: the host has given this player the number …` | within 2 s after the way to the host is open | the host's game answers nobody on channel 144984105 |
| `Voice chat: player … takes part` | once for everybody whom the host names | whoever is missing has a client without voice chat |
| `Voice chat: listening to the microphone "…", …` | with the first other player who takes part | the lobby has no voice chat, `Microphone usage` is "Off", or this player is deaf |
| `Voice chat: the microphone does not work: …` | instead, with the system's own words | the others are heard all the same |
| `Voice chat: the host has begun a new session` | when the host's game has started its voice chat anew and no other player can be reached directly | the number comes again within 2 s |
| `Ignored a voice message of player …: …` | once for each kind of message that cannot be read | |

What to look at with the voice chat: whether the original hears this player at 5, 20 and 40 m as loudly as it hears the others; whether its own voice arrives, first through the host and, once it has greeted this player (every 23 s), straight from it; and whether both see each other's mouths move and stop.

### Physics

- **Layers.** Player (8) meets 6, 7, 8, 13, 14; Ground (6) meets 7, 8, 10, 16, 17; Object (7) meets 6, 7, 8, 10, 17; Item (10) meets 6, 7, 10; Projectile (17) meets 6, 7, 13; GroundOnly (16) meets 6; Default (0) only itself; Water (4) and Interact (9) nothing. Bullets see 6, 7 and 13, "ground" is 6, 7 and 8. Unity's rays ignore what they start inside of, sphere casts do not.
- **Avian loses contacts when it recycles them.** With the default `recycle_distance`, 87 of 300 pushes against a player standing at a wall were swallowed; with 0 none of 300. `FpsControllerPlugin` therefore sets it to 0.
- Moving platforms, hammers and doors are kinematic bodies that get the speed (goal − now) / 0.02 s in every step and jump when that is more than 1 m or 0.8 rad. Their goals come from the clock that the host sends every 5 s, so all players see the same.
- Dropped items get the original's box, the material "Item" (friction 0.6, the larger one counts), Unity's largest spin (7 rad/s) and sleep threshold. Every computer rolls them alone, as in the original; only the start and the pick up go through the host.
- **Weapons push nothing.** `BulletPrefab.SetBullet` (100d6f0) and the blade (141eb50) only push objects with a `PhysicsObject`, and no online map has one that a bullet can hit. Bodies and their parts do stop bullets.
- **Ladders exist.** 31 maps have 358 of them, 39 in the dorm. The climber is compared with the origin of the object, which is mostly 3 m above the lower end, not with the middle of the box. The worst difference to the importer's places is 0.005 m.
- **What is ground for marks and blasts:** only layer 6. The crab and dead bodies are Object, so its spikes and marks come out of the floor below it, and a fire ball that bursts on them has its full strength.
- Snow piles and four decorations of the dorm are on layers that no player meets; one can walk through them.
- `Mathf.RoundToInt` rounds halves to the even number, and `System.Random` of the .NET Framework is rebuilt in `online/modes/blocks.rs`, because the falling blocks of all players come from one seed.
- A light that Bevy moves in `PostUpdate` must not be despawned in the same schedule afterwards: `update_point_light_bounding_spheres` queues a plain insert for it and panics. Effects end in `Last`.

### Figures

- A humanoid pose of Unity says where the centre of the body is. That centre is `Σ mass(b)·centre(b)` over the 20 body bones, where the centre of a bone is the mean of certain joints (`MIDDLES` in `figures/human.rs`). With it the avatar's own rest pose comes out with an error of 5e-7. How a twist is shared between a bone and its child follows public descriptions of Unity.
- **One joint for each corner.** The game's quality level is "Very Low" (`globalgamemanagers`: current level 0, `skinWeights` 1; the other levels have 2 or 4), no code changes it, and all 145 `SkinnedMeshRenderer`s of all files leave the number of joints to it (`m_Quality` 0). So each corner of a figure follows only its strongest joint, wholly. `figures::models::build_skin` does that for bodies, clothes and crabs in every scene, and `posed_geometry` in `importers/unity_assets.py` for the figures that stand around in levels 3, 4 and 46 (3200 corners each, up to 0.23 m). Of 51,239 corners 45 % have more than one joint. Elbows, knees and shoulders get edges, and in some poses a thin strip of skin shows at the crotch of the trousers (dance of the winner). No recording shows a figure of the original, so this rests on the files alone.
- `OnlinePlayer` (sharedassets2 go332) uses the controller "PlayerModel": walk and run blend by speed (13 m/s is full, followed with 5/s), crouch, slide from 10 m/s, jump and fall; the arms reach for the grips of the held item with two bones, and swing with the clip "Melee0". `PlayerEyes` (174a0b0, 174ad00, 174a130) looks at the nearest head within 30 m and 70 degrees, chosen every second, no matter whether its owner lives.
- **Where weapons hit** (`source/online/aim.rs`). Twelve boxes hang on the bones (`Hurtbox`, layer 13) [SA2 #641 to #652] and go with the motion, because the others' Animator always runs. They are taken from the last picture; Unity's colliders have the places of the last physics step. Head and neck count twice, thighs and the right shin three quarters, everything else once, also the left shin, whose tag is "Foot". As long as nobody draws a figure (tests without a screen, the first moment of a new player), the boxes stay where they are at the beginning of the motion "Idle", and those of the legs in front of the body if it crouches.
- Names hang 0.027 m above the head, 0.408 m high, and are cut with an ellipsis at 3.97 m. Streamer mode (one's own or that of the named player) empties only these. The list of players, the board in the dorm and the signs of Bustling Buttons always show the name from Steam (`PlayerManager.SetPlayer` ee08e0), and also those of dead players.
- **Clothes.** The 78 things to wear are the `CosmeticItem`s of the game's files, by the numbers of Steam's item definitions: hair 1 to 12, hats 200 to 224, faces 400 to 420, shoes 600 to 612, tops 0, 800 and 801, backpacks 900 to 903. A list names up to one of each; what it does not name is taken off, except that everybody has hair (item 1) and that a top stays. Until the list is known, the prefab's hair is darker (0.1533, 0.1063, 0.0861 instead of 0.4151, 0.2350, 0.1351). A number that this program does not know is left out, where the original stops with an error.
- The tags of a copy, `color:red;shiny:0.5;brand:x`, colour one of the materials (`materialToChangeColorOn`), let it glow with 4 × shiny in a colour of its own, and add the two materials of a logo. Unity draws the last part of a mesh once more for every material that is left over, and leaves out parts without one. The glow is added to written colours.
- A hat sits as far above its place as the hair says (`hatOffset`) minus what it may sink into it, but never below; three hats stay where they are. The crown of Hat King sits on the hair, too, and on three quarters of the hat's height (`GetTopOfHeadOffset` fa6750); before, it was 6 cm too low here.
- Teams wear the clothes of `TileManager.TeamToClothes` and `DodgeballSpawnManager.TeamToClothes`: only the texture of the first material of top and trousers changes, also on a suit.
- **The own choice** is the one in the original's save until the player has put on or taken off something with this program. From then on `target/wardrobe.json` counts (hat, hair, face, shoes, top and backpack, each with Steam's number of the copy, the item and its tags). The original's save is never written. A copy that Steam does not name any more is taken off (`CosmeticsManager.InventoryUpdated` fe9190) and stays away as long as the program runs, although the save goes on naming it until the original starts again. "Reset save file" deletes the file, so that the original's choice counts again; the original shows the usual clothes from its next start on. Fallen bodies and the winner wear the same as the living player, but never a team's colours.
- Outlines (`DetectItems.Outline` bddf00, "Custom/Outline Mask" and "Outline Fill") are as wide as 7 thousandths of the distance, so they look the same from everywhere: things that can be used are outlined through walls, tagged players and the crown only where they are seen. The original marks the inside in a stencil buffer, here the picture's alpha does it.

### The player's things

- **The page** (`GeneralUiInventory`: `level0` #924 over the menu, `level2` #946 in place of the pause menu's logo and buttons) shows 6 x 4 things at once. Tabs: All, Boxes, Hair, Hats, Face, Shoes, Back, Other; in a game the last two have changed places. "Other" has the tops, and the rags are only under "All". Sorting: as Steam lists them, or by the score of `GetRarity` (f77b70). The page shows what is known and asks Steam again each time when it opens (ae9bf0).
- **Rules of wearing.** A click on a thing opens a menu. "Equip" puts it on at one of six places (hair, hat, face, shoes, top, backpack) instead of what is there, "Unequip" takes it off (ae9510, af6eb0). Boxes and rags cannot be worn. Who has no hair of his own has "Jeff Hair". Taking off a top leaves it on the figure until the scene begins again, because `SetTop` (fa74a0) does nothing without one. In a lobby the line is grey except in the mode "Waiting" (1460140).
- **What the others see.** The page in a lobby remembers what is worn when it opens and lets Steam sign a new list when it closes, if something has changed (`UpdateInventoryInGame` 17f4190, 17f40f0).
- **Pictures** of the things are textures in the files (`CosmeticItem.icon`, 200 x 200), not rendered. Kinds and descriptions come from the same objects. `target/online/goods` has them since format 9.
- **Colours** (`CosmeticItemUtils` 17aa720, 17a9590): common #EAEAEA, uncommon #52ADFF, rare #FF3D39, extraordinary #FF62D1, legendary, original and every brand #FFEB39, unique #75C32C. "HatMaterial" is green, so a hat without a colour in its tags is green on a figure although its picture is white. Copies out of crates have a colour.
- **The box beside a thing** comes after 0.7 s; the menu after a click has the original's lines. "Open", "Sell on Market" and "Recycle" are always grey here, "Buy / Sell on the market" and "Item Store" only say that this program does not change what belongs to the player. A test (`nothing_changes_what_belongs_to_the_player`) reads all sources and allows only the nine calls of `ISteamInventory` that read.
- **"Inspect"** (`MenuUiRecycleItemDisplay`, `level0` #382, which the original takes along into every scene): the thing hangs in a room far away from the world (#106, seen from inside, layer 7), and a camera with 900 x 600 pixels and 34.8° looks at it. The room has no light of its own: the sun, the ambient light and the fog of the scene count, and in the main menu the white haze as well. (Its walls are the only surfaces of the menu with `_GLOSSYREFLECTIONS_OFF`: the original gives them the scene's constant 0.6838 instead of the cube. On what the camera sees of them the haze has 0.679 to 0.686, at most 0.2 of 255 away, so they have no case of their own.) The mouse turns the thing by one degree for each pixel of the screen; what is left of a turn (at most 300°) goes on with 4 times itself per second, at least 40 and at most 1500 degrees per second (1807140). Escape closes this window and the page together, its cross only the window.
- That camera has a profile of its own, "Cinematic" (`sa0#900`): occlusion 0.85 with thickness 1.53, bloom 1.3, motion blur 232° with 9 samples, an exposure between 0.8 and 2.4 steps, which for so dark a picture always is `2^-0.8` = 0.574, and a contrast of 6 (a straight line of the slope 1.06 through 0.4135884 in LogC, `effect/picture/finish.wesl`). It has no edge smoothing, and the player's settings do not reach it (`PPController` only knows "GamePP").
- **Steam.** `GetAllItems` once when Steam starts for something else (as `SteamInventory.Start` d8fd60) and whenever the page opens. If the list is empty, it is asked again after a second (d90420), here at most five times, and nobody waits longer than 20 s. An empty list changes nothing. Without Steam the page shows what everybody has and what is worn, and says so. If Steam falls silent later, the last list stays, and the message says that it may be out of date.
- Different on purpose: the last page is computed from the present list (the original keeps the number of an earlier one); equal things keep their order (the original's sort mixes them from 17 things on); tabs and things tick when the pointer comes; a mark turns while something is on its way; what is left of a turn in "Inspect" is forgotten when it closes. Kept: after another tab was chosen, the list is not sorted by rarity although "Rarity" stays chosen, until somebody chooses it again (ae9fd0).
- Approximations: "Inspect" has the size that it has on a screen with 1080 lines (the original's room grows with the canvas), and the exposure does not fade in. Italic letters in descriptions stand upright. Usual things (Jeff Hair, the sweater) that are worn have a grey "Unequip".

### The item in the hand

- `Gun` keeps it at (0.79, −0.79, 1.52) + (−0.45, 0.25, −0.54) below the camera. `SpeedBob` (11441f0) shakes it by (0.12, 0.08, 0.1) m from 4 m/s on, `1146ad0` lets it lag 0.01 m for every m/s (at most 0.6 m), the mouse drags it by 0.012 m a unit, and `Rotation` (1145520) turns it by (80, −40, 1.5) degrees for each metre. Everything follows with 10, 15 or 20 per second.
- Its own camera sees 60 degrees. `standard.wesl` with `IN_HAND` moves the vertices as if the main camera did, and into the nearest tenth of the depth range; light, fog and lamps are those of the item's true place. No shadow falls on it: a camera draws only the shadows of what it can see itself (`UnityPlayer.dll` `0x60AE0E`), and "GunCam" sees nothing but the layer of the item. The small shadow that an item throws on itself is missing.
- **Check against the recording** (2026.12.20, a snowball is taken at 14.4167 s): the upper edge of the ball in pixels of 1440, one value for each 1/60 s.

| | | | | | | | | | | | | | | | | |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Recording | 1131 | 1235 | 1269 | 1248 | 1211 | 1144 | 1101 | 1072 | 1040 | 1027 | 1003 | 989 | 979 | 960 | 952 | 941 |
| Rust | 1148 | 1262 | 1288 | 1265 | 1219 | 1166 | 1115 | 1069 | 1031 | 1000 | 975 | 956 | 941 | 930 | 921 | 914 |

  The player moved the mouse meanwhile, which this comparison leaves out.
- Recoil: `ItemData.recoil` (Rifle 10, Pistol 6, Revolver 40, Double Barrel 35) turns the view and really moves the aim; it rises with 40/s and comes back with 4/s. `viewModelRecoil` (1, 1), (1, 2), (1.5, 3), (1.5, 2) throws the gun back by 0.5 m and up by 20 degrees for each unit.
- `EquipItem` (1019530) makes a new object even when the key of the held item is pressed again: it comes up anew with its sound, rests for 0.5 s, and a blow that was on its way is lost. An empty gun or hand rests after a click as long as after a shot.
- The Revolver, which no mode of the list hands out, looks for bodies within 0.7 m of the aim when the ray itself meets nobody (`ItemGun.LocalUse` 118b830), and throws its shooter back with 8 m/s.
- A shot starts at the tip that is drawn in the hand (`Muzzle`). The tips of all guns are turned by 180 degrees in the prefabs. All guns use `BulletPrefab` (go268), only the Revolver the one with paint (go269); they fly 500 m/s, and 200 m/s when a shot has several.

### Particles and marks

`importers/unity_particles.py` exports every value of the 33 effects that online play shows, of the snow, wind and dust of the maps and of the menu's snow, and `source/effect/particles` runs them. Rules that are easy to get wrong:

- `moveWithTransform` 0 means that particles live in the space of their object, 1 in the world. Scaling mode "Local" only counts the object's own scale. Steps are at most 0.03 s (TimeManager), whatever the simulation speed.
- What a speed has above its limit shrinks by `(1 − dampen)^(60·dt)`. At a surface (`UnityPlayer.dll` `0x1EF8C0`) the whole motion u counts, the speed plus what noise and the other velocity modules add: `u' = (u − n(u·n)(1 + bounce))·(1 − dampen)`. The stored speed becomes u' minus that addition, and the rest of the way is thrown back by the same formula. So what has lost everything lies still in the wind, and falls on when what it lies on goes away. It touches things with `radiusScale` times half of its size (0.6 for the money, 1 for all others). A point of a trail lives for its share of the life of its particle. Billboards never fill more than half of the picture's height.
- `BulletPrefab` lets the tracer and the smoke line run from the tip to the hit; `ItemMelee` (141eb50), not its copies 1420ac0 and 141c890, puts the marks. `Decals` (117ce40, 1174440) keeps 50 marks for each map; a cut and a bullet hole are 0.2 m wide, paint 0.6 m.
- `GlassBreak.BreakGlass` (1087450), `LavaPiece.Break` and `FinalBreak` (17b7b80, 17ba580) choose the pieces by the map: glass in 5 and 45, ice in 6, 35 and 52, rock in 15, 16, 17, 49, 51 and 54, sand in 10.
- Engine functions have their names from the 2022.3.22f1 player's symbols; the game runs on 2020.3.21f1. Noise, gravity and touching were read in the game's own `UnityPlayer.dll`, everything marked "2022.3" only in the newer one.
- **Noise** (`Perlin3D` 0xDEF010, its job 0xDEB4F0). p is the place in Unity's axes plus a random offset of 0 to 100 m for each axis and system. With the frequency f, S1 = noise(f·(z, y, x + scroll)), S2 = noise(f·(x + 100, z, y + scroll)) and S3 = noise(f·(y, x + 100, z + scroll)), the wind is (∂S3/∂y − ∂S2/∂z, ∂S1/∂z − ∂S3/∂x, ∂S2/∂x − ∂S1/∂y) · strength. The derivatives contain f, and `damping`, which all systems have, divides by it again.
- **Gravity** (`InitialModule::Update` 0x2051D0) is turned into the emitter's space together with its scale (2022.3: 0xD78B50), so everything falls with 9.81 · modifier in the world.
- 2022.3: each axis of size and rotation has its own random number (0xD49F10). Prewarming simulates only the longest life and ends at a whole cycle (0xD7D630).
- 2022.3, particles in the world with the scaling mode "Local": the emitter's scale stretches the places of birth along its own axes and pictures along the world's axes, but not speeds and forces. Trails get the cube root of |sx·sy·sz|.
- 2022.3: the oldest point of a trail goes when the second oldest is too old, so the dust's trail of 0.15 ms is never seen.
- Never shown in the original, so left out: `ObjectHitFx` (go225), the swing trails of Katana and Bomb, and the projected circle below the crab's marks, whose projector ignores the ground.
- A material that is drawn for the first time is missing for some frames, because its pipeline is still being built. In a lobby, a figure, the outlines, a text, the own hand and, in its maps, the crab therefore hang 1000 m behind every new camera for two seconds, except that of the win screen, which looks at the whole playground until the curtain opens. The materials of particles are on pictures without an area. The smoke of steps is shown to every camera of a player, also without a lobby.

### Texts

- TextMeshPro's pictures hold the distance to the edge of 95 letters; everything else comes from Liberation Sans, which is drawn into such a picture by the importer. The distance grows by about 1/12 for every point of the font, and the shader blurs the edge over √2 pixels. Texts of the world are drawn with exactly that on the graphics card (`ui/writing.rs`), those of the windows on the processor (`ui/caption.rs`). A bold text without a bold font moves the edge from 0.5 to 0.416 and adds 0.07 em between letters.
- Children and pictures of interface nodes must exist before `UiSystems::Prepare` and before the asset events of the same frame, otherwise they are missing for one frame: every changing number blinked.

### Sounds and music

- `source/lobby/effects/sounds.rs` lists every sound of a round with its loudness, pitch and range from the audio sources in the prefabs.
- **Loudness, sides and pitch** (`sound/placed.rs`) follow `UnityPlayer.dll` (`AudioSource` `0xAAE3F0`, `0xAAFE70`; FMOD `0x111DB20`, `0x1130E40`). A logarithmic source has `near / distance`, at most 1, and does not stop at its greatest distance, although the handbook says so. A curve is read at `distance / far`. With `p` as the share of its place, the loudness is `p · law + 1 − p` and the pitch `p · (340 − level · v) / 340 + 1 − p`. Without a place a clip keeps its two channels, and a single channel has √½ on each side. In its place both channels are added, and with `s` from −1 (left) to 1 (right) the sides get `(√(2 − s²) ∓ s) / 2`, always equally strong together.
- **Soft beginnings and ends.** Every sound has its loudness after 64 frames (`0x10A3D80`, `0x10A3CE0`), otherwise some loops would click. What is cut off here fades with a time constant of 5 ms and ends in the mixer itself, however long a frame takes.
- **Sounds of the maps** (`map/sounds`) begin when the curtain opens and end with the scene. In the original the scene begins behind the closed curtain, which opens at once (`LoadingScreen` `0xF790B0`). Nothing makes sounds quieter while it closes, only the main volume changes them, and radios have no script. The statue's hum pauses while the light is red (`0x1450BD0`, `0x1450AE0`).
- **`DiffuseAudio`** (`0x11E3B10`, `0x11E3C20`, `0x11EAFA0`): every 0.1 s the music of the film in level7 looks for a wall between itself and the camera. Behind one it falls silent with 5/s, and its low pass goes from 22,000 Hz to 9 % of that with 4/s.
- **Reverberation** (`sound/reverb.rs`) is FMOD's "SFX Reverb" behind `AudioReverbFilter`, read from levels `0x10C8FF0`, decay `0x10C79B0`, density `0x10C7BC0`, diffusion `0x10C7C70`, delays `0x1119EF0`, `0x1119FF0`, `0x111A320` and the sound `0x1118DC0`: eight echoes behind two all-passes, and eight delay lines that feed each other. Given the same sound it answers as the engine does. A `decayHFRatio` above 1 counts as 1 (cave), and with a diffusion of 27 % (mountains) the decay is 0.95 s instead of 1.49 s.
- **Who has it:** cave: start and end of a round, and the siren (47, 62). Arena: clock, riser and the three sources of the slab. Hangar: Lights Out and the lamps of the win screen. Room: the four sources of the stage. Mountains: the three sources of the statue. Own values: the statue's hum and the room of 5 and 45. Each of these sources plays one sound at a time. The filter works only while a clip of its source plays (`0xABEE90`), so the tail ends with the clip; the original cuts it off at the next block of 1024 frames, here it fades over so many. The next sound of that source still has the rest in its room.
- One source has reverberation in the original and none here: the rumbling before the crab's spikes (sharedassets64, preset 20 "Plain"). Measured with this clip it is 25 dB below the rumbling itself. For whoever hosts, the original breaks the rumbling off after 4.8 s, because its object goes with the sixth spike; here it always fades out by itself, as for all others.
- **High and low pass:** the low pass (`0x10CAF00`, `0x10CB1B0`) is a Butterworth filter of fourth order whose dampings 0.765 and 1.848 are divided by the quality, so a tone at the edge is `0.707 · quality²` times as loud. The high pass (`0x10C4270`, `0x10C4530`) has second order.
- **Under water** (`sound/listener.rs`, `AudioFreqController.Update` `0x12AAD40`): a low pass behind everything goes from 22,000 to 1100 Hz with 8/s. It asks whether the own body is under water and still switched on, so it opens again as soon as somebody dies there (`PlayerDied` `0xE28C10` switches the body off).
- Reverberation is computed while it sounds, because the room of a source remembers its last sounds. It takes 2.9 ms of one core for each second.
- `FallDamage` (0.65, pitch 0.9 to 1.1) is played by `PlayerStatus.DamagePlayer` (103b3b0) for all damage with the source −2, so also for lava, blocks and the train, and not when somebody lands.
- `MusicController` (13a9aa0, 13aabb0): the loudness is the setting squared, songs fade. The song belongs to the mode; Bomb Tag speeds it up towards the end, Lights Out changes to "Scary" with the light. Alerts come before the music starts, and the music stops at once when a round ends.
- `RedLightStatue` (1450bd0, 1450ae0, 1450b90): the alarm sounds only at the host, for everybody who is caught or does not arrive in time.
- **One source, one sound.** Where the original plays through one audio source, a new sound cuts off the last one: `PunchPlayers.sfx` for this player's punches and for every push (`PushPlayer` 17c07f0: fists, bouncing things, rings, blasts), the statue's `otherSfx`, the source of each falling block, the two of the ready button (`LobbyReadyInteract` `0x15EA270`), and `PlayerInventory.itemAudio` for what the own hand takes out or finds empty. When the crab appears, all of its sources sound at once, because they play on awake.
- `GameMode.Update` (105d330) ticks with each of the last five seconds, before the round as well, with a loudness of (1 − s/5)/2 + 1/2; `Riser` begins with the first of them in a map. The clock on the screen follows only once a second and is no measure for it.
- A round's music gets faster with `totalRoundTime`, the time that was planned at the start, also for somebody who comes later.
- Sounds that loop, and the whistling of a snowball, end with their thing; a shot outlives its gun.
- **The loudspeaker** (`sound::loudspeaker`): Bevy opens the sound device at the start of the program and never again, so everything stays silent once it has vanished. That happens when a headset is unplugged, and it may happen when the voice chat opens the microphone of a Bluetooth headset, because Windows then changes how it talks to it. Here all sounds go into a mixer that belongs to the program, and the device that the system uses by default reads it. Somebody looks every second whether that is still the right one. While there is none, the program reads the mixer itself: every sound ends in its time, and the next device does not begin with all that nobody has heard. The mixer has 48 kHz, or 44.1 kHz if the device has that at the start of the program, because a headset whose microphone is open offers no more than a telephone, and above 90 kHz `rodio` counts beyond 32 bits for sounds with another speed and then needs many seconds to find their next sample. The speed belongs to a sound from its first sample on; `Player::set_speed` only reaches the 513th. A device with one channel gets both sides together; `rodio` alone would leave out the right one. Measured with `--record-sound` in a tour of 133 s with six guests who babble all the time: -18.9 dB on average, no gaps, and 0.03 % of the samples beyond the limit (at most +4 dB), where Windows' own limiter takes over. The recording of the original, 22 s without voices, has -23.8 dB.
- **Shaking** (`CameraShaker`): hits, pushes and shots ask for the setting "Camera Shake". Shaking ground (`ShakeWithPresetAndRatio` 11eb390: landing blocks, the crab) does not, and reaches every camera by its own distance, also that of somebody who watches.
- Steps of others (`FootstepOnTouch` 1703c70): a ball of 0.166 m on each toe; every collider that it newly touches is one step, with smoke, and heard up to 20 m (10 m from 20 living players on). No map has an object with the tag "Grass", so the grass steps are never heard.

### Voice chat

- **The speaker decides who hears them.** Two players have a sphere around them, and while the spheres touch, the speaker keeps a channel to the other one. The radius is 40 m with up to five living players and shrinks with every further one: in a round to 10 m (35 players), in the waiting room to 5 m (27). The listener plays whatever arrives, from the body of the speaker: in full up to 9.2 m, with 0.82 at 20 m, and with 0.2 from 42 m on. The own voice makes the others half as loud.
- The dead are heard for 3 s more and then not until the next map. They hear what is said near the player whom they watch, because their client tells the others who that is (packet 30). Lobbies without voice chat do not send it.
- Everybody asks the host for a number (`0xAB52F0`), and the host names them to all (`0xFA5940`). Speech goes straight to each listener who can be reached, and through the host to the rest. **A message that ends too early ends the voice chat of an original** (`0xAA6D10`, `0xC06250`): it begins anew, and if that happens to a host, everybody else stays in the old session and goes on talking there directly. So does this program as long as it reaches anybody, even if the new server gives it a number. It sends nothing incomplete, and as a host it looks into everything before it passes it on. Whoever has lost the connection to the host asks for another number, because the host gives the old one to the next who comes.
- Speech is Opus in pieces of 40 ms, and the number of a piece is its time. Nobody hears a speech whose first piece says that it is the last one, and a speech without a last piece blocks its line for a while.
- **Mouths**: the jaw goes up and down between 87 and 125 degrees with 230 degrees per second as long as a voice sounds, however loud it is. Whoever is silent has it at 87 degrees. In lobbies without voice chat it hangs open at 100 degrees: no motion says anything about the jaw, and Unity puts the jaw of a human skeleton to the middle of its muscle then (worked out from the avatar, SA0 #603).
- The original cleans the own voice with WebRTC. Its library was fed with noise, hum and speech of different loudness, and `voice::clean` comes close to what came out: the filter against rumble follows within 0.3 dB, noise gets 12 dB quieter, and speech leaves with -17 dB whatever the microphone gives. Noise and voices are told apart by RNNoise.
- Of five versions of Opus for Rust, `opus1` behaved like the original's `opus.dll` in all measurements, also with lost and damaged pieces.
- **Better than the original on purpose:** speech has 24 000 bits per second instead of 2400 (the library's quality "Toaster"), which every original can unpack; everything is sent reliably except speech, the first question, which is repeated, and the answer to a message of an old session; whoever's introduction got lost is known from their own messages; a speech that is held up pauses and goes on instead of losing its rest; the reach follows the number of living players at once instead of every 15 s; whoever comes back to life in Dodgeball can speak again; the key does nothing while one writes a message; the settings name the microphone that is really used and not the first one of the list (`DisplayMic` `0x11BE0A0`); and the microphone is only open while somebody else takes part, the setting is not "Off" and the player is not deaf. The original opens it in every lobby.
- Whoever is sent away by the host, but stays in the lobby with a changed client, can still talk to the guests, as in the original. Everybody can mute them.
- A microphone that vanishes or stops is opened again, and when the system uses another one by default, the program changes over to it within 2 s. Nobody has counted how long that takes, so what is said afterwards is a new speech: in the old one an original would take every later piece for late and throw it away. The original begins anew when Unity reports another sound device (`0x130FA10`) and when the recording has stopped (`0x131C390`). It also throws away what it has recorded in a frame of more than 0.15 s (`0xF28E50`); here that is only so when the key has been let go in it, because nobody knows at which moment.
- Windows does not tell a program about a mouse button that is let go over another window. A microphone on such a button would stay open after Alt+Tab, so all buttons come up when the window loses the focus.
- The low pass behind every voice (6493 Hz, quality 2.0) has fourth order in the engine: voices are 2.83 times as loud at the edge and fall by 24 dB per octave above it. A voice has one channel and is 3 dB quieter on each side than its samples.
- The tests never open a microphone. `--demo-voices` lets the made-up guests babble and gives this player a made-up microphone, and the tour takes pictures of the icon, of a mouth in four phases, and of the button to mute somebody.

### Damage and deaths

- Numbers (`CombatUtility.DamageNumbers` 11be1f0, prefab go237) rise 1.5 m, 0.4 m towards the shooter and up to 0.5 m aside, following with 12/s, and fade from 0.5 s to 1.25 s. A snowball's number goes straight up.
- `GameManager.PlayerDied` (e28c10): the killer 1 means "burst", in every mode; any other killer leaves a body that falls, except in Practice, where nothing is left. The body flies away from the attacker with 12 m/s (`MakeRagdoll.CreateRagdoll` 1073fa0, 1074d00).
- **Bursting** (go345): ten parts of 10 kg get 650 Ns outwards, that is 65 m/s, and stay until the scene ends.
- **Falling** (go224): 23 balls of 1 kg and 0.17 m, joined by character joints. The joints' limits (twist −20 to 70 degrees, swing 40) are Unity's defaults and were not measured; that the 70 degrees bend forwards is inferred. The ball of the neck is 0.133 m here, because the full one overlaps the shoulders at rest.
- Bodies held by Avian's joints keep trembling with up to 0.15 m/s and 3 rad/s and would never sleep. Their sleeping thresholds therefore start at Unity's 0.1 m/s and grow by 0.05 m/s and 1 rad/s each second. Of 24 falls from 1.9 to 6.7 m, 20 came to rest with fixed thresholds and all 24 with growing ones, after 4 s on average and 6 s at most.
- The ground of the Toxic Train (`ScrollingGroundCollider` 14ccb00) pushes bodies back with 1000 N in every step and removes them after 4 s.
- The joints need Avian's feature `xpbd_joints`, which is why it was switched on.

### The crab

- It appears 2.5 s after the start and attacks 5 s later. Damage per snowball is c / (living players), with c = 5, 6, 7, 8 and 5 for 1, 2 to 4, 5 to 10, 11 to 20 and more players; the difficulty rises at 75, 50 and 25 health.
- Fire balls fall with 90 m/s along a ray of 5000 m; the mark on the ground closes in the time that this takes. The mark is a ball of red glass (sharedassets64 #55, opacity 0.102), so it also takes a quarter of the sun away from the ground and from whoever stands in it. At the outer rim of a blast the push is slightly negative, so it pulls.
- The clips "CrabDeath" and "Dead" switch the push of the hips off. Places of its attacks, seen from its middle: slam (0, −5.074, −26.523) at 1.9833 s, spikes (0.005, −4.708, −21.87) at 0.7333 s and (0.005, −8.044, −21.482) at 0.8333 s. An ignored test compares them with the clips.
- Its landing and its claw shake with `HeavyShake`. The ring throws from its lower child at (0, −0.18, 0) times its size. The host's crab goes on after the end of the round until the next map is loaded.
- Quirks that are kept: its legs walk all the time while it has a target, because the original asks for a timer by a name that the obfuscator has changed; its health bar never goes away.

### Win screen (`level55`)

- `WinManager.Start` (14251e0) and `CameraController` (1402cf0, 14063c0): four cameras, the first three for 1.0 s each. 0.2 s after every cut a lamp goes on with the sound "Lights" at pitch 1.0, 0.96 and 0.99 (`EnableAudio` 124f630). With the last one come music, cheering, the dance "Shuffling" and the money. The host ends it 11.0 s after its own start; the clip's hanging arms at about 6.5 s belong to the dance.
- Depth of field, bloom and occlusion: as in the main menu (see "The finished picture").
- The three lamps are spot lights, but "Very Low" computes them at the corners of meshes, where they have no edges (see "Light and surfaces"). The first two are 0.5 and 0.75 strong with a range of 60.88 m, the third 0.75 with 320.4 m. Their cones only touch the boxes of the winner and of the room around the playground (the materials Blue, SandSnow, Red and Gold), so the whole winner and the room are lit, and climbing frame, swings, slide and ball stay black. In the third picture the wall behind them is (50, 11, 11).

### Host

- All 17 modes of the lobby settings, the dorm and Practice are run by `net::host`, with the rules, spawns and choices of `GameServer` and `GameLoop`: 20 s countdown (3 s when all are ready) from 60 % and at least two ready players, 11 s freeze, 7 s after a round, 10 s for loading, prize 1,000,000 for each living player.
- Changed on purpose: questions of players who are in a map before the host are kept, not lost; whoever is let in by the time limit counts as loaded; packets that would break clients in their loading screen are left out; Bustling Buttons skips players who are dead or gone; a round whose last bomber left ends 5 s after the fuse. Money does not exist.
- **Limits that the original lacks.** The host reads messages of up to 16 KB, and from each member 300 packets at once and 100 more every second; it answers the same question for all players once a second. Names are cut to 32 letters, versions to 16, captions to 4000 letters or 8192 pixels. A host that names one map after the other starts one loader at a time. Steam cannot remove anybody from a lobby, so whoever is kicked is treated as gone until they really leave.
- Kept although odd: a seeker who catches the last other player is eliminated with them; the sides of Dodgeball are drawn once.

### Pictures of players

- `PlayerManager.SetPlayer` (ee08e0) and `SetSpectator` (ee0c90) load the small Steam picture of 32x32 points (ee22c0; `LoadAvatar` ee16d0 is a dead copy, the medium and large pictures have no callers). Steam begins at the top and Unity at the bottom, so `TextureUtility.FlipTexture` (12102e0) turns the rows. Bevy begins at the top, so the bytes are taken as they come.
- Only the row of the player list shows it (`PlayerListingPrefab.SetPlayer` 10cad90). There is none in the view of the dead, the chat, the win screen, the list of lobbies, the board of the dorm and above heads. Streamer mode does not hide it.
- A row is 30 high, 5 from the next, with 15 around all: picture 25x25 at 15, name at 50 (430 wide), score at 490 (195), ping at 695 (121.74), button at 826.74. The dead have picture and background in half grey and "Dead". Whoever has no body has a grey row without picture and ping (`SetSpectator` 10cb020).
- `PlayerList.UpdateList` (14501d0) runs at opening and every 7 s. It moves everybody with a body to the top one after the other, so the last member of the lobby stands first. On the host's computer, members who have not begun to load or are being sent away are missing.
- The original asks once, at the spawn, and shows a white square until the next map if Steam had no picture. Here one player is asked for in each frame, and again every second as long as there is none. Pictures go with their player and with the lobby.

### News about items

- **Packet 14** carries Steam's signed answer after a crate was opened in a game (`SteamInventory.ExchangeResult` d8d840 sends 34, only for a score above 2). `SteamInventory.PlayerChatDrop` (d8e940) writes all but the first item, which is the crate: `{name} unboxed [Shiny0.5 Brand yike Moustache(golden)]`. The colour follows the score (`GetRarity` f77b70, `RarenessToColorString` 17aa5d0): below 3 #EAEAEA, 3 #52ADFF, 4 #FF3D39, 5 #FF62D1, from 6 #FFEB39. `Chatbox.ForceMessage` (ef5140) keeps the chat open for 9 s instead of 5.
- **Packet 73** names one item (`ClientHandle.ReceiveOtherPlayerDrop` d40540). It waits for the win screen, where `WinScreenUiDropAlerts` (`MakeAlert` de53d0, `NextAlert` deb5e0) shows one every 0.4 s with "Pickup" (0.75, pitch 0.9 to 1.1). `SetItem` (11dda30) cuts names to 12 letters; the header is #74cfe9 for the own name, #68e17f for whoever Steam's `HasFriend` knows with any flag, otherwise white. Entries come 350 units from the right (`MoveAlert` 12d86a0, 10 dt). With two or three tags the lines run into the name, as in the prefab.
- The host sends both to everybody, the sender included, without a check (bec1f0, bec620).
- Names, rarities and pictures come from `CosmeticItem` in `sharedassets0.assets` (86, of which 85 have a picture): `goods` and `goods.rgba` in `target/online/` (format 9: with kind, description and the picture in its full size). The star behind names is drawn as a shape.
- Limits that the original lacks: only news about members counts, lists of 1 byte to 16 KiB, 16 waiting crates with 4 things each, 16 letters for each value, 80 waiting and 80 shown gifts.
- Different on purpose: the original overwrites the stored clothes of whoever opens a crate and mixes up lists that overlap. Its queue for the win screen survives a change of the lobby. Forced lines shorten a long chat here like any other.
- Nothing asks Steam to grant, open, trade or consume items. `TriggerItemDrop(1201)` (d905b0) is left out, and packets 34 and 35 are never sent.

### Known differences

- **Not there:** the mode Standoff, which no lobby can choose, with its vignette, its ring of ammunition and its sounds; opening crates, selling and recycling (only shown, on purpose); the panel "Daily Quest" of the pause menu with its "Quest Complete!", because quests end in a gift that Steam must be asked for; gifts of Steam for this player.
- **Only here:** "Invite Friends" in the pause menu. The original never opens Steam's window for that (`OpenFriendOverlayForGameInvite` `0x114EFE0` has no caller).
- **Rolls differently everywhere, as in the original:** dropped items, bodies, boulders between two packets.
- **Decided by geometry instead of by the solver:** being caught by the slab (more than 0.05 m inside a solid cell), the ring of the crab (a solid ring against a cylinder), what the eyes point at (ready button and snow piles are balls for the search).
- **Left out:** seven of the eight tracers of a Double Barrel, which unmodified hosts punish anyway, the sounds of pushes and splashes in the Map Explorer, the push of the 90 m/s ball itself, the start turn of a dropped Double Barrel, a last tick of the host's clock together with the gong, rounded corners of trails, collisions of particles with anything but the map.
- **Light:** up to 32 lamps shine on everything instead of the four nearest on each object. Second suns (levels 18 and 33) are lamps very far away. Holes in the shadows of glass use the original's 16 patterns; which pixel of the shadow map gets which one was not compared with a picture.
- **Water** is drawn before everything else that lets light through. The original sorts it by its middle, so it paints over such things when they are farther away than that. When ambient occlusion and shadows are both switched off, the original has no picture of the depth, on which shallows and foam rest; here there always is one.
- **Sounds:** at most 32 are heard at a time in the original, here there is no limit.
- Particles are born where the emitter is at the end of a frame, not along its way (a few centimetres). Thrown snowballs do not push the doors of the saloons. A wide open door does not give way at all; in the original it probably does by some centimetres (3 cm at 1 m from the hinge, 14 cm at 2 m, about half a metre at its free end, calculated with PhysX's scheme, not measured).
- Message boxes grow with their text, long names end in an ellipsis, and texts scale with the height of the window only.
- The hosting window starts with "LobbyCodeOnly" instead of "Public". The window of the first start has words of its own, because "HoldToUse" does not say which key that is.
- A client that is still loading when the host lets it in waits 2 s instead of asking at once, asks for the platforms of The Floor Is Lava again every 5 s until they come, and does not send chat lines that nobody could see.
- The original's player collides as Unity's **cylinder** mesh (10206) and not as the capsule (10208) that the controller uses. The controller was left alone; this is a movement question of its own.

### Suggested next steps

1. A private lobby with an original client, with `--record-packets`: movement seen and voices heard from both sides, then one full round. What it writes down is the first reference for the modes that is not read from the code.
2. A recording of the original on a few maps, at the settings of a new game. Snow, wind, doors, water in motion, falling bodies, the main menu and all sounds but those of the dorm were only compared with the game's files so far.
3. The windows of settings, pause and main menu, with the numbers of their scenes. The names of the settings, for example, have 40 units in the original (`level0` #4360) and 32 here, and sliders are 230 wide instead of 195.
4. The item in the hand, drawn after all steps of the finished picture as by "GunCam".
5. The interface, blended with written colours instead of light.
