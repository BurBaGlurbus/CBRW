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
