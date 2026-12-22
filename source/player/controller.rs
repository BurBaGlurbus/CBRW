//! Crab Game's first-person controller, rewritten for Bevy + Avian.
//!
//! Every rule and number here was read out of the game's `GameAssembly.dll` with
//! Ghidra (see `NOTES.md` for the function-by-function map). Where the game uses
//! Unity callbacks, this file uses the matching Bevy schedule:
//!
//! | Unity                                  | Here                                          |
//! |----------------------------------------|-----------------------------------------------|
//! | `PlayerInput.Update` / `Look`          | `Update`: [`player_input`], [`mouse_look`]    |
//! | `PlayerMovement.Update`                | `Update`: [`movement_update`]                 |
//! | `Invoke(..)` timers                    | `Update`: [`tick_invokes`] (frame time)       |
//! | `PlayerInput.FixedUpdate` -> `Movement`| `FixedUpdate`: [`movement_tick`]              |
//! | physics step                           | Avian, `FixedPostUpdate`                      |
//! | `OnTrigger*` / `OnCollision*`          | `FixedPostUpdate` after the step: [`physics_callbacks`] |
//! | camera `LateUpdate`                    | `PostUpdate`: [`camera_follow`]               |
//!
//! Unity force modes are reproduced by changing the velocity before Avian steps:
//! `ForceMode.Force` -> dv = F / m * dt, `ForceMode.Impulse` -> dv = J / m.
//!
//! Coordinates: Unity is left-handed (+Z forward), Bevy is right-handed (-Z forward).
//! Every vector from the game is mirrored on Z. Yaw and pitch keep Bevy's sign
//! convention (mouse right turns right, mouse up looks up).

use std::collections::HashMap;
use std::f32::consts::PI;

use avian3d::prelude::*;
use bevy::{
    ecs::{
        entity::EntityHashSet,
        system::{SystemParam, lifetimeless::Read},
    },
    input::mouse::AccumulatedMouseMotion,
    prelude::*,
    window::{CursorGrabMode, CursorOptions},
};

use crate::capsule_mesh::UNITY_CAPSULE_VERTS;
use crate::shake::{ShakePreset, Shaker};

/// TimeManager "Fixed Timestep" = 0.02.
pub const FIXED_HZ: f64 = 50.0;
const DT: f32 = 1.0 / FIXED_HZ as f32;

pub struct FpsControllerPlugin;

impl Plugin for FpsControllerPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Time::<Fixed>::from_hz(FIXED_HZ))
            // Contacts are looked for in every step. A standing player would otherwise keep
            // those of the first one, before `FloorSeamHooks` has seen where a push goes: a
            // leaning one of them swallowed 87 of 300 pushes on level ground.
            .insert_resource(NarrowPhaseConfig {
                recycle_distance: 0.0,
                ..default()
            })
            .init_resource::<FpsSettings>()
            .add_message::<Footstep>()
            .add_message::<Landed>()
            .add_message::<Jumped>()
            .add_message::<SlideStarted>()
            .add_systems(Startup, set_max_timestep)
            .add_systems(
                Update,
                (
                    // Windows of online games and the game share the pointer in their own way.
                    grab_cursor.run_if(not(resource_exists::<crate::online::Online>)),
                    player_input,
                    mouse_look,
                    noclip_update,
                    movement_update,
                    tick_invokes,
                    sync_collider,
                )
                    .chain(),
            )
            .add_systems(
                FixedUpdate,
                (
                    movement_tick,
                    apply_height_shift,
                    sync_collider,
                    integrate_forces,
                )
                    .chain(),
            )
            .add_systems(
                FixedPostUpdate,
                (physics_callbacks, sync_collider)
                    .chain()
                    .after(PhysicsSystems::Last),
            )
            .add_systems(
                PostUpdate,
                (flush_events, camera_follow)
                    .chain()
                    .in_set(MovementEvents)
                    .before(TransformSystems::Propagate),
            );
    }
}

/// TimeManager "Maximum Allowed Timestep" = 1/3 s (Bevy's default is 0.25 s).
fn set_max_timestep(mut time: ResMut<Time<Virtual>>) {
    time.set_max_delta(std::time::Duration::from_secs_f64(1.0 / 3.0));
}

// ---------------------------------------------------------------------------
// Settings (PlayerSave defaults + PlayerInput statics)
// ---------------------------------------------------------------------------

/// Player settings, with the defaults from the game's `PlayerSave` constructor.
#[derive(Resource, Clone, Debug)]
pub struct FpsSettings {
    pub forward: KeyCode,
    pub backward: KeyCode,
    pub left: KeyCode,
    pub right: KeyCode,
    pub jump: KeyCode,
    /// Default is C (KeyCode 99), not Ctrl.
    pub crouch: KeyCode,
    /// LeftShift (KeyCode 304).
    pub sprint: KeyCode,
    /// true: hold to crouch. false: crouch key toggles.
    pub hold_crouch: bool,
    pub invert_x: bool,
    pub invert_y: bool,
    /// `PlayerInput.sensitivity` static, 50.
    pub sensitivity: f32,
    /// Settings multiplier, 1.
    pub sens_multiplier: f32,
    /// Settings FOV (vertical), 85. The Main Camera prefab says 80; settings override it.
    pub fov: f32,
    /// Main Camera near clip plane.
    pub near_clip: f32,
    /// `CurrentSettings.cameraShake`: off skips every camera shake.
    pub camera_shake: bool,
    /// Full Crab Game key/mouse bindings (synced from `GameSettings`).
    pub keys: crate::settings::KeyBindings,
    /// True while a pause/settings/map overlay is open (blocks cursor lock, look, and movement).
    pub ui_open: bool,
    /// Off in online games, where flying through walls would be cheating.
    pub allow_noclip: bool,
    /// While `ui_open` is true the original no longer reads the keys, but the player goes on
    /// as they were pressed last (`PlayerInput.Update` `0x105EF50`, `FixedUpdate`
    /// `0x105E080`). Off outside of online games, where the player stops.
    pub keep_moving: bool,
}

impl Default for FpsSettings {
    fn default() -> Self {
        Self {
            forward: KeyCode::KeyW,
            backward: KeyCode::KeyS,
            left: KeyCode::KeyA,
            right: KeyCode::KeyD,
            jump: KeyCode::Space,
            crouch: KeyCode::KeyC,
            sprint: KeyCode::ShiftLeft,
            hold_crouch: true,
            invert_x: false,
            invert_y: false,
            sensitivity: 50.0,
            sens_multiplier: 1.0,
            fov: 85.0,
            near_clip: 0.18,
            camera_shake: true,
            keys: crate::settings::KeyBindings::default(),
            ui_open: false,
            allow_noclip: true,
            keep_moving: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Tuning: the raw field values from PlayerMovement's constructor and prefab
// ---------------------------------------------------------------------------

/// Raw values exactly as the game stores them. Forces that `Awake` rescales by
/// `mass / 1.5` are kept unscaled here and scaled the same way at runtime.
#[derive(Component, Clone, Debug)]
pub struct FpsTuning {
    /// Rigidbody mass (player prefab).
    pub mass: f32,
    /// `moveSpeed` (3200), scaled by mass / 1.5 in Awake -> 128000 N.
    pub move_speed: f32,
    pub max_speed_walk: f32,
    pub max_speed_sprint: f32,
    /// maxSpeed multiplier while crouched (not sliding).
    pub crouch_speed_factor: f32,
    /// `extraGravity`: 50 on the player prefab (the constructor's 5 is overridden),
    /// scaled by mass / 1.5 -> 2000 N, so 33.3 m/s^2 on top of gravity while airborne.
    pub extra_gravity: f32,
    /// `jumpForce` (10), scaled by mass / 1.5 -> 400.
    pub jump_force: f32,
    /// `slideForce` (200), scaled by mass / 1.5 -> 8000 N.
    pub slide_force: f32,
    /// Extra slide force per m/s of fall speed above 10 (not scaled).
    pub slide_fall_boost: f32,
    /// Constant downward force while sliding on the ground (not scaled).
    pub slide_down_force: f32,
    pub counter_movement: f32,
    pub slide_counter_movement: f32,
    pub threshold: f32,
    /// `airDamp`.
    pub air_damp: f32,
    /// Static: below this speed a slide ends, above it crouching starts one.
    pub slide_speed_threshold: f32,
    pub max_ground_angle: f32,
    pub slide_slope_angle: f32,
    /// Fixed ticks of grace before grounded / steep flags clear.
    pub grace_ticks: u32,
    pub jump_cooldown_ticks: u32,
    /// `Invoke(ResetJump, 0.25)`.
    pub jump_reset_secs: f32,
    pub crouch_cooldown: f32,
    pub slide_cooldown: f32,
    /// Static: crouched y scale = 0.55 * standing y scale.
    pub crouch_scale: f32,
    /// Body moves down by this on crouch, up on stand.
    pub crouch_drop: f32,
    /// `f2b8` / `f2bc` (12 / 85): crouched or sliding landings on slopes between
    /// these angles deal no fall damage (`obf_82cdb`).
    pub no_damage_slope_min: f32,
    pub no_damage_slope_max: f32,
    /// After landing, flat-ground slides give no push for this long.
    pub landing_slide_block_secs: f32,
    /// Ice: moveSpeed factors (mode 1, mode 2).
    pub mode1_factor: f32,
    pub mode2_factor: f32,
    /// Ladder climb speed (`f240`) and leave delay (`f248`).
    pub ladder_speed: f32,
    pub ladder_leave_delay: f32,
    /// Underwater swim force (not mass scaled) and Rigidbody drag.
    pub underwater_force: f32,
    pub underwater_drag: f32,
    pub speed_mult_recovery: f32,
    /// Footstep rate (`stepRate`).
    pub step_rate: f32,
    /// Player transform scale.
    pub player_scale: Vec3,
    /// Child transforms (Unity local space, before scale).
    pub head_local: Vec3,
    pub feet_local_y: f32,
    /// Extra SphereCollider on the player (local radius / centre y).
    pub foot_sphere_radius: f32,
    pub foot_sphere_y: f32,
}

impl Default for FpsTuning {
    fn default() -> Self {
        Self {
            mass: 60.0,
            move_speed: 3200.0,
            max_speed_walk: 6.5,
            max_speed_sprint: 13.0,
            crouch_speed_factor: 0.5,
            extra_gravity: 50.0,
            jump_force: 10.0,
            slide_force: 200.0,
            slide_fall_boost: 3000.0,
            slide_down_force: 60.0,
            counter_movement: 0.16,
            slide_counter_movement: 0.12,
            threshold: 0.01,
            air_damp: 0.01,
            slide_speed_threshold: 10.0,
            max_ground_angle: 45.0,
            slide_slope_angle: 30.0,
            grace_ticks: 5,
            jump_cooldown_ticks: 10,
            jump_reset_secs: 0.25,
            crouch_cooldown: 0.5,
            slide_cooldown: 0.5,
            crouch_scale: 0.55,
            crouch_drop: 0.65,
            no_damage_slope_min: 12.0,
            no_damage_slope_max: 85.0,
            landing_slide_block_secs: 0.3,
            mode1_factor: 0.25,
            mode2_factor: 0.5,
            ladder_speed: 10.0,
            ladder_leave_delay: 0.1,
            underwater_force: 50.0,
            underwater_drag: 1.0,
            speed_mult_recovery: 1.0,
            step_rate: 1.4,
            player_scale: Vec3::new(1.2, 1.9, 1.2),
            head_local: Vec3::new(0.0, 0.911, 0.112),
            feet_local_y: -0.992,
            foot_sphere_radius: 0.295_100_33,
            foot_sphere_y: -0.706_237_2,
        }
    }
}

impl FpsTuning {
    fn scaled(&self, v: f32) -> f32 {
        v / 1.5 * self.mass
    }
    /// Player scale for a stance (crouching and sliding use the crouch scale).
    pub fn scale(&self, stance: Stance) -> Vec3 {
        match stance {
            Stance::Standing => self.player_scale,
            _ => Vec3::new(
                self.player_scale.x,
                self.player_scale.y * self.crouch_scale,
                self.player_scale.z,
            ),
        }
    }
    /// Standing height (MeshCollider bounds size y) = `playerHeight`.
    pub fn player_height(&self) -> f32 {
        2.0 * self.player_scale.y
    }
    /// Collider bounds size x (used by the stand-up check).
    fn bounds_width(&self) -> f32 {
        self.player_scale.x
    }
    /// `halfWidth` = mesh extents x * scale x.
    fn half_width(&self) -> f32 {
        0.5 * self.player_scale.x
    }
    /// The player's colliders at a stance: the convex hull of Unity's capsule mesh
    /// scaled by the transform, plus the foot SphereCollider (Unity scales a
    /// sphere by the largest axis).
    pub fn collider(&self, stance: Stance) -> Collider {
        let s = self.scale(stance);
        let pts: Vec<Vec3> = UNITY_CAPSULE_VERTS
            .iter()
            .map(|v| Vec3::new(v[0] * s.x, v[1] * s.y, -v[2] * s.z))
            .collect();
        let hull = Collider::convex_hull(&pts).expect("capsule hull");
        let r = self.foot_sphere_radius * s.max_element();
        Collider::compound(vec![
            (Vec3::ZERO, Quat::IDENTITY, hull),
            (
                Vec3::new(0.0, self.foot_sphere_y * s.y, 0.0),
                Quat::IDENTITY,
                Collider::sphere(r),
            ),
        ])
    }
    /// Feet child position relative to the body centre.
    pub fn feet_offset(&self, stance: Stance) -> Vec3 {
        Vec3::Y * self.feet_local_y * self.scale(stance).y
    }
    /// Head child position relative to the body centre (mirrored to Bevy).
    /// The head is a child of the unrotated Player, so this offset does not turn
    /// with the view.
    pub fn head_offset(&self, stance: Stance) -> Vec3 {
        let s = self.scale(stance);
        Vec3::new(
            self.head_local.x * s.x,
            self.head_local.y * s.y,
            -self.head_local.z * s.z,
        )
    }
}

// ---------------------------------------------------------------------------
// World markers
// ---------------------------------------------------------------------------

/// Ground tags that change movement on landing ("Ice" / "IceButNotThatIcy").
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// mode 1: moveSpeed x0.25, counter-movement x0.5.
    Ice,
    /// mode 2: moveSpeed x0.5, counter-movement x0.75.
    IceButNotThatIcy,
}

/// A water trigger volume (add with a `Sensor` collider).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Water;

/// Another player's body (the game's "Player" layer). It counts as ground for
/// the ground checks and collision callbacks, but not for the ladder's ground
/// sphere (`whatIsGroundOnly`), and landing on one never skips fall damage.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PlayerLayer;

/// A ladder trigger volume (add with a `Sensor` collider). The entity's
/// forward (-Z) must point away from the wall, towards the climber. The game
/// compares the feet height with the ladder's origin: below it you always climb,
/// above it you only keep climbing while moving vertically. The ladders of the
/// maps have their origin where Unity's object has it, mostly 3 m above the lower
/// end; without such an object, the middle of the volume will do.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Ladder;

// ---------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct MovementEvents;

/// A footstep (game spawns `footstepFx` at the feet).
#[derive(Message, Clone, Copy, Debug)]
pub struct Footstep {
    pub entity: Entity,
    pub position: Vec3,
}

/// Landing on walkable ground (`OnCollisionEnter`).
#[derive(Message, Clone, Copy, Debug)]
pub struct Landed {
    pub entity: Entity,
    /// Vertical speed just before landing (negative when falling).
    pub fall_speed: f32,
    /// Fall damage the game would deal: (|v| - 30)^1.3 when |v| > 30 and not on steep ground.
    pub damage: Option<i32>,
}

/// A jump went through (game spawns `playerJumpSmokeFx` at the player).
#[derive(Message, Clone, Copy, Debug)]
pub struct Jumped {
    pub entity: Entity,
}

/// A slide started (game plays `slideStartSfx` and starts the `slideSfx` loop).
#[derive(Message, Clone, Copy, Debug)]
pub struct SlideStarted {
    pub entity: Entity,
}

#[derive(Clone, Copy, Debug)]
struct ShakeRequest {
    preset: ShakePreset,
    strength_scale: f32,
    /// Whether the setting "Camera Shake" can switch it off.
    is_optional: bool,
}

#[derive(Clone, Copy, Debug)]
enum ControllerEvent {
    Jumped,
    SlideStarted,
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stance {
    #[default]
    Standing,
    Crouching,
    Sliding,
}

/// What `PlayerInput` hands to `PlayerMovement.SetInput` each frame.
#[derive(Component, Default, Debug)]
pub struct FpsInput {
    /// x: strafe (-1 left .. 1 right), y: forward (-1 back .. 1 forward).
    pub axis: Vec2,
    /// True only on the frame the jump key went down (GetKeyDown).
    pub jumping: bool,
    pub crouching: bool,
    pub sprinting: bool,
    /// Input frozen (game menus / spectating): movement sees no input.
    pub frozen: bool,
}

/// Look angles in degrees (`PlayerInput.cameraRot`).
#[derive(Component, Default, Debug)]
pub struct FpsLook {
    pub yaw: f32,
    pub pitch: f32,
}

/// Pending `Invoke` calls: the game times at which each one is due. Unity keeps
/// every pending call, so each slot is a list.
#[derive(Default, Debug, Clone)]
struct Invokes {
    reset_jump: Vec<f64>,
    crouch_ready: Vec<f64>,
    slide_ready: Vec<f64>,
    clear_landed: Vec<f64>,
    clear_pushed: Vec<f64>,
    leave_ladder: Vec<f64>,
}

/// `Invoke(name, secs)`: due at the current time (`Time.time`, which is the
/// fixed time inside FixedUpdate and collision callbacks) plus the delay.
fn invoke(slot: &mut Vec<f64>, now: f64, secs: f32) {
    slot.push(now + secs as f64);
}
/// `CancelInvoke(name)` then `Invoke(name, secs)`.
fn reinvoke(slot: &mut Vec<f64>, now: f64, secs: f32) {
    slot.clear();
    slot.push(now + secs as f64);
}

#[derive(Component, Debug)]
pub struct FpsController {
    pub grounded: bool,
    /// Last walkable contact, for selecting footstep sounds.
    pub ground_entity: Option<Entity>,
    grounded_init: bool,
    grounded_ticks: u32,
    pub on_steep: bool,
    steep_init: bool,
    steep_ticks: u32,
    pub on_slope: bool,
    /// Last ground / steep contact normal (`normalVector`).
    pub normal: Vec3,
    pub stance: Stance,
    pub ready_to_jump: bool,
    jump_ticks: u32,
    crouch_ready: bool,
    slide_ready: bool,
    /// `b1cd`: just landed (blocks the flat-ground slide push for 0.3 s).
    landed_recently: bool,
    /// `b268`: pushed recently (0.5 s).
    pushed: bool,
    /// Surface mode from the last landing (0 normal, 1 ice, 2 light ice).
    pub mode: u8,
    pub underwater: bool,
    pub on_ladder: bool,
    ladder_flag: bool,
    ladder_normal: Vec3,
    ladder_right: Vec3,
    ladder_y: f32,
    /// Rigidbody.useGravity.
    pub use_gravity: bool,
    /// Rigidbody.drag.
    pub drag: f32,
    pub speed_mult: f32,
    pub max_speed: f32,
    /// Current moveSpeed (N) after surface mode and speedMult.
    pub move_speed: f32,
    counter_movement: f32,
    idle_x: u32,
    idle_y: u32,
    pub mag: Vec2,
    /// Vertical speed, sampled every frame in Update (`lastVelY`).
    pub last_vel_y: f32,
    step_accum: f32,
    /// Slide loop volume the game would play (0 .. 0.35).
    pub slide_volume: f32,
    /// `dead`: skips Update and the movement tick after the look-relative speed.
    pub dead: bool,
    /// Map-inspection noclip mode (`N` key): disables physics collisions/gravity and flies freely.
    pub noclip: bool,
    /// Base fly speed in m/s while noclip is active (scroll wheel adjusts `4..=160`).
    pub noclip_speed: f32,
    /// Forces added with `AddForce` this tick (N). Like PhysX, they only reach
    /// the velocity when the physics step runs; `rb.velocity` reads do not see them.
    force: Vec3,
    /// Impulses added with `AddForce(.., ForceMode.Impulse)` (N s), same timing.
    impulse: Vec3,
    /// Pending `transform.position` change from crouching / standing this tick.
    height_shift: f32,
    /// `Time.time` as the game would read it in the running callback.
    now: f64,
    /// Messages for audio / particle hooks, sent after the tick.
    events: Vec<ControllerEvent>,
    collider_dirty: bool,
    /// Colliders touched after the last step (for OnCollisionEnter).
    touching: EntityHashSet,
    /// BobOnce request for the camera.
    bob_request: Option<Vec3>,
    /// Camera shakes to start.
    shake_requests: Vec<ShakeRequest>,
    invokes: Invokes,
}

impl Default for FpsController {
    fn default() -> Self {
        Self {
            grounded: false,
            ground_entity: None,
            grounded_init: false,
            grounded_ticks: 0,
            on_steep: false,
            steep_init: false,
            steep_ticks: 0,
            on_slope: false,
            normal: Vec3::ZERO,
            stance: Stance::Standing,
            ready_to_jump: true,
            jump_ticks: 10,
            crouch_ready: true,
            slide_ready: true,
            landed_recently: false,
            pushed: false,
            mode: 0,
            underwater: false,
            on_ladder: false,
            ladder_flag: false,
            ladder_normal: Vec3::ZERO,
            ladder_right: Vec3::X,
            ladder_y: 0.0,
            use_gravity: true,
            drag: 0.0,
            speed_mult: 1.0,
            max_speed: 6.5,
            move_speed: 0.0,
            counter_movement: 0.16,
            idle_x: 0,
            idle_y: 0,
            mag: Vec2::ZERO,
            last_vel_y: 0.0,
            step_accum: 0.0,
            slide_volume: 0.0,
            dead: false,
            noclip: false,
            noclip_speed: 22.0,
            force: Vec3::ZERO,
            impulse: Vec3::ZERO,
            height_shift: 0.0,
            now: 0.0,
            events: Vec::new(),
            collider_dirty: false,
            touching: EntityHashSet::default(),
            bob_request: None,
            shake_requests: Vec::new(),
            invokes: Invokes::default(),
        }
    }
}

/// The camera that follows the player's head (game class `obf_9e349`).
#[derive(Component, Debug)]
pub struct FpsCamera {
    pub player: Entity,
    pub bob_pos: Vec3,
    pub bob_vel: Vec3,
    /// `bobSpring` and `bobScale`.
    pub bob_spring: f32,
    pub bob_scale: f32,
    /// Slide roll in degrees (lerps to 4 while sliding).
    pub tilt: f32,
    /// Turn of the `Recoil` child of the camera, which the shots of an online game kick.
    pub recoil: Quat,
    /// MilkShake shaker on the `Shake` child of that one.
    pub shaker: Shaker,
    /// Where the camera is instead of the player's head: while dead, while watching others
    /// and in the introduction of a map.
    pub placed: Option<Transform>,
}

impl FpsCamera {
    pub fn new(player: Entity) -> Self {
        Self {
            player,
            placed: None,
            bob_pos: Vec3::ZERO,
            bob_vel: Vec3::ZERO,
            bob_spring: 15.0,
            bob_scale: 1.0,
            tilt: 0.0,
            recoil: Quat::IDENTITY,
            shaker: Shaker::default(),
        }
    }
    /// The player's eyes: the camera without its shakes, from which punches are aimed.
    pub fn eyes(
        &self,
        body: &Transform,
        look: &FpsLook,
        c: &FpsController,
        t: &FpsTuning,
    ) -> Transform {
        // Head + offset + desyncOffset + vaultOffset + bob (offsets are 0 here).
        let head = body.translation + t.head_offset(c.stance) + self.bob_pos;
        // Unity Euler(x, y, z) applies z, then x, then y.
        Transform::from_translation(head).with_rotation(Quat::from_euler(
            EulerRot::YXZ,
            look.yaw.to_radians(),
            look.pitch.clamp(-90.0, 90.0).to_radians(),
            self.tilt.to_radians(),
        ))
    }
    /// `BobOnce`: kick the camera spring.
    pub fn bob_once(&mut self, v: Vec3) {
        self.bob_vel = (v * 0.15).clamp(Vec3::splat(-3.0), Vec3::splat(3.0)) * self.bob_scale;
    }
}

impl FpsController {
    /// The state of a body that has just appeared.
    pub fn new(tuning: &FpsTuning) -> Self {
        Self {
            max_speed: tuning.max_speed_walk,
            counter_movement: tuning.counter_movement,
            move_speed: tuning.scaled(tuning.move_speed),
            ..default()
        }
    }
}

/// Unity's layers "Player", "GroundOnly", "Item" and "Object": some bodies of an online game
/// only collide with the map, so players have a layer of their own. Everything else has Avian's
/// first one. Of the objects only the crab and the remains of dead players are here, the others
/// are parts of the map.
pub const MAP_BIT: u32 = 1;
const PLAYER_BIT: u32 = 1 << 1;
const GROUND_ONLY_BIT: u32 = 1 << 2;
const ITEM_BIT: u32 = 1 << 3;
const OBJECT_BIT: u32 = 1 << 4;
pub const PLAYERS: CollisionLayers = CollisionLayers::from_bits(PLAYER_BIT, u32::MAX);
pub const GROUND_ONLY: CollisionLayers = CollisionLayers::from_bits(GROUND_ONLY_BIT, MAP_BIT);
pub const ITEMS: CollisionLayers =
    CollisionLayers::from_bits(ITEM_BIT, MAP_BIT | ITEM_BIT | OBJECT_BIT);
pub const OBJECTS: CollisionLayers =
    CollisionLayers::from_bits(OBJECT_BIT, WHAT_IS_GROUND.0 | ITEM_BIT);
/// What carries players and stops bullets (`whatIsGround`).
pub const WHAT_IS_GROUND: LayerMask = LayerMask(MAP_BIT | PLAYER_BIT | OBJECT_BIT);

/// Everything needed for a controllable player body.
pub fn player_bundle(tuning: FpsTuning, position: Vec3) -> impl Bundle {
    let controller = FpsController::new(&tuning);
    (
        Name::new("Player"),
        Transform::from_translation(position),
        (
            RigidBody::Dynamic,
            tuning.collider(Stance::Standing),
            Mass(tuning.mass),
            NoAutoMass,
            LockedAxes::ROTATION_LOCKED,
        ),
        // "NoFriction" physics material (friction 0, combine Minimum). It is also
        // the project's default material, so the whole world is frictionless.
        (
            Friction::ZERO.with_combine_rule(CoefficientCombine::Min),
            Restitution::ZERO.with_combine_rule(CoefficientCombine::Min),
            // Rigidbody: interpolate, continuous speculative, sleepThreshold 0.
            SpeculativeCcd::default(),
            ActiveCollisionHooks::MODIFY_CONTACTS,
            PLAYERS,
            TransformInterpolation,
            SleepingDisabled,
            // Gravity is integrated by `integrate_forces`, the way PhysX does it
            // (all of it before the solver), so Avian's own gravity is off.
            GravityScale(0.0),
        ),
        controller,
        FpsInput::default(),
        FpsLook::default(),
        tuning,
    )
}

// ---------------------------------------------------------------------------
// World trimesh welding & floor-seam ghost-collision elimination
// ---------------------------------------------------------------------------

/// Welds coincident vertices (0.1 mm tolerance), removes degenerate triangles,
/// and builds a triangle-mesh collider with `TrimeshFlags::FIX_INTERNAL_EDGES`
/// so sliding across flat/coplanar floor triangle edges never triggers ghost
/// upward bumps. Falls back cleanly for non-manifold map meshes.
pub fn build_solid_trimesh(vertices: Vec<Vec3>, indices: Vec<[u32; 3]>) -> Option<Collider> {
    if vertices.is_empty() || indices.is_empty() {
        return None;
    }
    const WELD_SCALE: f32 = 10_000.0; // 0.1 mm grid
    let mut welded_verts: Vec<Vec3> = Vec::with_capacity(vertices.len());
    let mut remap: Vec<u32> = Vec::with_capacity(vertices.len());
    let mut lookup: HashMap<(i64, i64, i64), u32> = HashMap::with_capacity(vertices.len());
    for v in &vertices {
        let key = (
            (v.x * WELD_SCALE).round() as i64,
            (v.y * WELD_SCALE).round() as i64,
            (v.z * WELD_SCALE).round() as i64,
        );
        let idx = *lookup.entry(key).or_insert_with(|| {
            let next = welded_verts.len() as u32;
            welded_verts.push(*v);
            next
        });
        remap.push(idx);
    }

    let mut clean_tris: Vec<[u32; 3]> = Vec::with_capacity(indices.len());
    for [a, b, c] in indices {
        let (Some(&ia), Some(&ib), Some(&ic)) = (
            remap.get(a as usize),
            remap.get(b as usize),
            remap.get(c as usize),
        ) else {
            continue;
        };
        if ia == ib || ib == ic || ic == ia {
            continue;
        }
        let va = welded_verts[ia as usize];
        let vb = welded_verts[ib as usize];
        let vc = welded_verts[ic as usize];
        if (vb - va).cross(vc - va).length_squared() < 1e-10 {
            continue;
        }
        clean_tris.push([ia, ib, ic]);
    }
    if clean_tris.is_empty() {
        return None;
    }

    let preferred = TrimeshFlags::FIX_INTERNAL_EDGES
        | TrimeshFlags::DELETE_BAD_TOPOLOGY_TRIANGLES
        | TrimeshFlags::DELETE_DEGENERATE_TRIANGLES
        | TrimeshFlags::DELETE_DUPLICATE_TRIANGLES;
    if let Ok(col) =
        Collider::try_trimesh_with_config(welded_verts.clone(), clean_tris.clone(), preferred)
    {
        return Some(col);
    }
    let fallback = TrimeshFlags::MERGE_DUPLICATE_VERTICES
        | TrimeshFlags::DELETE_DEGENERATE_TRIANGLES
        | TrimeshFlags::DELETE_DUPLICATE_TRIANGLES;
    Collider::try_trimesh_with_config(welded_verts.clone(), clean_tris.clone(), fallback)
        .or_else(|_| Collider::try_trimesh(welded_verts, clean_tris))
        .ok()
}

/// Avian `PhysicsPlugins` configured with [`FloorSeamHooks`] so flush seams
/// between adjacent floor boxes/meshes never kick the player upward like
/// invisible rocks.
pub fn physics_plugins() -> impl PluginGroup {
    PhysicsPlugins::default().with_collision_hooks::<FloorSeamHooks>()
}

/// Narrow-phase contact hook that eliminates ghost upward edge normals when the
/// player slides across flush seams between adjacent static floor colliders
/// (e.g., tiled `BoxCollider` floors or box-to-trimesh junctions), while leaving
/// real slopes, curbs, stairs, and walls completely untouched.
#[derive(SystemParam)]
pub struct FloorSeamHooks<'w, 's> {
    players: Query<
        'w,
        's,
        (
            Read<Position>,
            Read<LinearVelocity>,
            Read<FpsController>,
            Read<FpsTuning>,
        ),
    >,
    statics: Query<
        'w,
        's,
        (Read<Collider>, Read<Position>, Read<Rotation>),
        (With<RigidBody>, Without<Sensor>, Without<FpsController>),
    >,
}

impl CollisionHooks for FloorSeamHooks<'_, '_> {
    fn modify_contacts(&self, contacts: &mut ContactPair, _commands: &mut Commands) -> bool {
        let (player_data, other_entity, flip) = if let Ok(p) = self.players.get(contacts.collider1)
        {
            (p, contacts.collider2, -1.0_f32)
        } else if let Ok(p) = self.players.get(contacts.collider2) {
            (p, contacts.collider1, 1.0_f32)
        } else {
            return true;
        };

        let (player_pos, player_vel, ctrl, tuning) = player_data;
        if ctrl.noclip || (!ctrl.grounded && player_vel.0.y.abs() > 2.5) {
            return true;
        }
        let Ok((other_col, other_pos, other_rot)) = self.statics.get(other_entity) else {
            return true;
        };

        let s = tuning.scale(ctrl.stance);
        let foot_bottom_y = player_pos.0.y + tuning.foot_sphere_y * s.y
            - tuning.foot_sphere_radius * s.max_element();
        let vel_xz = Vec2::new(player_vel.0.x, player_vel.0.z);
        if vel_xz.length_squared() < 0.04 {
            return true;
        }

        for manifold in &mut contacts.manifolds {
            let outward = manifold.normal * flip;
            // Already flat floor or downward ceiling normal — nothing to fix.
            if outward.y >= 0.999_999 || outward.y < -0.1 {
                continue;
            }
            let horiz = Vec2::new(outward.x, outward.z);
            let hlen = horiz.length();
            if hlen < 1e-4 {
                continue;
            }
            // Only inspect edge normals opposing horizontal movement.
            if horiz.dot(vel_xz) >= 0.0 {
                continue;
            }
            // Use the lowest contact point on this manifold; project midpoint onto the static surface.
            let Some(pt) = manifold.points.iter().min_by(|a, b| {
                a.point
                    .y
                    .partial_cmp(&b.point.y)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }) else {
                continue;
            };
            let on_static = pt.point + outward * (0.5 * pt.penetration);
            if on_static.y > foot_bottom_y + 0.10 {
                continue;
            }
            // Probe straight down 2.5 cm inside the static collider past the seam edge.
            let inward_xz = -(horiz / hlen) * 0.025;
            let probe_origin = Vec3::new(
                on_static.x + inward_xz.x,
                foot_bottom_y + 0.18,
                on_static.z + inward_xz.y,
            );
            let Some((toi, face_normal)) = other_col.cast_ray(
                other_pos.0,
                *other_rot,
                probe_origin,
                Vec3::NEG_Y,
                0.26,
                true,
            ) else {
                continue;
            };
            // If toi <= 0.005, probe started inside a real wall/tall obstacle — keep untouched!
            if toi <= 0.005 {
                continue;
            }
            let hit_y = probe_origin.y - toi;
            // Must be a flush top surface (within 2.5 cm of foot bottom) and genuinely flatter
            // and walkable than the tilted seam edge normal (real ramps match their own face_normal).
            // Use 1e-6 tolerance because cos(theta) is quadratic near 0 deg (1.8 deg is 0.9995).
            if (hit_y - foot_bottom_y).abs() <= 0.025
                && face_normal.y > 0.707
                && face_normal.y > outward.y + 1e-6
            {
                let new_outward = face_normal.normalize_or(Vec3::Y);
                manifold.normal = new_outward * flip;
                let new_normal_speed = player_vel.0.dot(new_outward);
                for p in &mut manifold.points {
                    // Preserve real vertical separation so a speculative edge contact
                    // never injects a bogus upward push once rotated to the flat top normal.
                    let vert_pen = hit_y - foot_bottom_y;
                    p.penetration = p.penetration.min(vert_pen);
                    p.base_penetration = p.penetration;
                    p.normal_speed = new_normal_speed;
                    p.warm_start_normal_impulse = 0.0;
                }
            }
        }
        true
    }
}

// ---------------------------------------------------------------------------
// Small Unity helpers
// ---------------------------------------------------------------------------

/// `Vector3.Angle`: 0 when either vector is (near) zero.
fn angle(a: Vec3, b: Vec3) -> f32 {
    let d = (a.length_squared() * b.length_squared()).sqrt();
    if d < 1e-15 {
        return 0.0;
    }
    (a.dot(b) / d).clamp(-1.0, 1.0).acos().to_degrees()
}

/// `Rigidbody.AddForce(force)` (ForceMode.Force): queued until the physics step.
fn add_force(c: &mut FpsController, force: Vec3) {
    c.force += force;
}
/// `Rigidbody.AddForce(impulse, ForceMode.Impulse)`: queued until the physics step.
fn add_impulse(c: &mut FpsController, impulse: Vec3) {
    c.impulse += impulse;
}

fn lerp_clamped(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn xz(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Yaw-only basis of the `Orientation` transform.
fn orientation(yaw_deg: f32) -> (Vec3, Vec3) {
    let q = Quat::from_rotation_y(yaw_deg.to_radians());
    (q * Vec3::NEG_Z, q * Vec3::X)
}

/// `FindVelRelativeToLook`: (magX, magY) = velocity along (right, forward).
fn vel_relative_to_look(vel: Vec3, yaw_deg: f32) -> Vec2 {
    let (forward, right) = orientation(yaw_deg);
    let h = xz(vel);
    Vec2::new(h.dot(right), h.dot(forward))
}

// ---------------------------------------------------------------------------
// Frame systems
// ---------------------------------------------------------------------------

pub(crate) fn grab_cursor(
    mut cursor: Single<&mut CursorOptions>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<FpsSettings>,
    players: Query<(), With<FpsController>>,
) {
    if players.is_empty() {
        return;
    }
    if settings.ui_open {
        cursor.visible = true;
        cursor.grab_mode = CursorGrabMode::None;
        return;
    }
    if mouse.just_pressed(MouseButton::Left) {
        cursor.visible = false;
        cursor.grab_mode = CursorGrabMode::Locked;
    }
    if keys.just_pressed(KeyCode::Escape) {
        cursor.visible = true;
        cursor.grab_mode = CursorGrabMode::None;
    }
}

/// `PlayerInput.Update` + `PlayerMovement.SetInput`.
fn player_input(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    settings: Res<FpsSettings>,
    mut players: Query<(
        &mut FpsInput,
        &mut LinearVelocity,
        &mut FpsController,
        &FpsTuning,
    )>,
) {
    let empty_mouse = ButtonInput::<MouseButton>::default();
    let mouse = mouse.as_deref().unwrap_or(&empty_mouse);
    for (mut input, mut vel, mut c, t) in &mut players {
        c.now = time.elapsed_secs_f64();
        if settings.ui_open && settings.keep_moving && !input.frozen {
            input.jumping = false;
            continue;
        }
        if input.frozen || settings.ui_open || c.noclip {
            // Frozen: x, y, jumping, crouching and sprinting are all zeroed
            // (this also drops a crouch toggle) and SetInput gets the zeros.
            input.axis = Vec2::ZERO;
            input.jumping = false;
            input.crouching = false;
            input.sprinting = false;
            continue;
        }
        let mut axis = Vec2::ZERO;
        // Forward wins over backward (`if forward y += 1 else if backward y -= 1`);
        // left and right cancel out.
        if settings.keys.forward.pressed(&keys, mouse) {
            axis.y += 1.0;
        } else if settings.keys.backward.pressed(&keys, mouse) {
            axis.y -= 1.0;
        }
        if settings.keys.left.pressed(&keys, mouse) {
            axis.x -= 1.0;
        }
        if settings.keys.right.pressed(&keys, mouse) {
            axis.x += 1.0;
        }
        input.axis = axis;
        input.jumping = settings.keys.jump.just_pressed(&keys, mouse);
        if settings.hold_crouch {
            input.crouching = settings.keys.crouch.pressed(&keys, mouse);
        } else if settings.keys.crouch.just_pressed(&keys, mouse) {
            input.crouching = !input.crouching;
        }
        input.sprinting = settings.keys.sprint.pressed(&keys, mouse);
        // GetKeyDown(jump) calls Jump() directly, then SetInput calls it again
        // when jumping is set; the second call is a no-op once it succeeds.
        if input.jumping {
            jump(&mut vel.0, &mut c, t);
            jump(&mut vel.0, &mut c, t);
        }
    }
}

/// `PlayerInput.Look`: GetAxis * sensitivity * 0.02 * multiplier.
/// Unity's "Mouse X/Y" axes are raw mouse counts * 0.1.
fn mouse_look(
    motion: Res<AccumulatedMouseMotion>,
    settings: Res<FpsSettings>,
    cursor: Single<&CursorOptions>,
    mut players: Query<&mut FpsLook>,
) {
    if cursor.grab_mode == CursorGrabMode::None || settings.ui_open {
        return;
    }
    let scale = settings.sensitivity * 0.02 * settings.sens_multiplier;
    // Bevy's delta.y grows downwards, Unity's "Mouse Y" grows upwards.
    let mut mx = motion.delta.x * 0.1 * scale;
    let mut my = -motion.delta.y * 0.1 * scale;
    if settings.invert_x {
        mx = -mx;
    }
    if settings.invert_y {
        my = -my;
    }
    for mut look in &mut players {
        look.yaw -= mx;
        look.pitch = (look.pitch + my).clamp(-90.0, 90.0);
    }
}

/// Quick noclip mode (`N` key) for inspecting ported maps freely.
fn noclip_update(
    mut commands: Commands,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut wheel: Option<MessageReader<bevy::input::mouse::MouseWheel>>,
    settings: Res<FpsSettings>,
    mut players: Query<(
        Entity,
        &mut Position,
        &mut Transform,
        &mut LinearVelocity,
        &FpsLook,
        &mut FpsController,
    )>,
) {
    let empty_mouse = ButtonInput::<MouseButton>::default();
    let mouse = mouse.as_deref().unwrap_or(&empty_mouse);
    let scroll_y: f32 = wheel
        .as_mut()
        .map(|r| r.read().map(|e| e.y).sum())
        .unwrap_or(0.0);
    let dt = time.delta_secs();
    for (entity, mut pos, mut tf, mut vel, look, mut c) in &mut players {
        let toggled =
            settings.allow_noclip && !settings.ui_open && keys.just_pressed(KeyCode::KeyN);
        if toggled || (c.noclip && !settings.allow_noclip) {
            c.noclip = !c.noclip;
            vel.0 = Vec3::ZERO;
            c.force = Vec3::ZERO;
            c.impulse = Vec3::ZERO;
            c.slide_volume = 0.0;
            c.grounded = false;
            c.on_ladder = false;
            c.underwater = false;
            if c.noclip {
                commands.entity(entity).insert(Sensor);
            } else {
                commands.entity(entity).remove::<Sensor>();
            }
        }
        if !c.noclip {
            continue;
        }
        vel.0 = Vec3::ZERO;
        if settings.ui_open {
            continue;
        }
        if scroll_y != 0.0 {
            c.noclip_speed = (c.noclip_speed * (1.0 + scroll_y * 0.15)).clamp(4.0, 180.0);
        }
        let rot = Quat::from_euler(
            EulerRot::YXZ,
            look.yaw.to_radians(),
            look.pitch.to_radians(),
            0.0,
        );
        let forward = rot * Vec3::NEG_Z;
        let right = rot * Vec3::X;
        let mut dir = Vec3::ZERO;
        if settings.keys.forward.pressed(&keys, mouse) {
            dir += forward;
        }
        if settings.keys.backward.pressed(&keys, mouse) {
            dir -= forward;
        }
        if settings.keys.right.pressed(&keys, mouse) {
            dir += right;
        }
        if settings.keys.left.pressed(&keys, mouse) {
            dir -= right;
        }
        if settings.keys.jump.pressed(&keys, mouse) {
            dir += Vec3::Y;
        }
        if settings.keys.crouch.pressed(&keys, mouse) || keys.pressed(KeyCode::ControlLeft) {
            dir -= Vec3::Y;
        }
        if dir.length_squared() > 0.0 {
            let mult = if settings.keys.sprint.pressed(&keys, mouse) {
                3.0
            } else {
                1.0
            };
            pos.0 += dir.normalize() * c.noclip_speed * mult * dt;
            tf.translation = pos.0;
        }
    }
}

/// `PlayerMovement.Update`: footsteps, slide audio, speedMult recovery, lastVelY.
fn movement_update(
    time: Res<Time>,
    mut steps: MessageWriter<Footstep>,
    mut players: Query<(
        Entity,
        &Position,
        &LinearVelocity,
        &mut FpsController,
        &FpsTuning,
    )>,
) {
    let dt = time.delta_secs();
    for (entity, pos, vel, mut c, t) in &mut players {
        if c.dead || c.noclip {
            continue;
        }
        if c.grounded && c.stance == Stance::Standing {
            let speed = vel.length().min(20.0);
            c.step_accum += dt * speed * 50.0;
            if c.step_accum > 300.0 / t.step_rate {
                steps.write(Footstep {
                    entity,
                    position: pos.0 + t.feet_offset(c.stance),
                });
                c.step_accum = 0.0;
            }
        }
        if c.stance == Stance::Sliding {
            c.slide_volume = lerp_clamped(c.slide_volume, 0.35, dt * 12.0);
        } else if c.slide_volume > 0.01 {
            c.slide_volume = lerp_clamped(c.slide_volume, 0.0, dt * 12.0);
            if c.slide_volume <= 0.01 {
                c.slide_volume = 0.0;
            }
        }
        if c.speed_mult < 1.0 {
            c.speed_mult += dt * t.speed_mult_recovery;
        }
        c.last_vel_y = vel.y;
    }
}

/// Runs every `Invoke` that is due, once per frame after `Update`, like Unity.
fn tick_invokes(time: Res<Time>, mut players: Query<&mut FpsController>) {
    let now = time.elapsed_secs_f64();
    for mut c in &mut players {
        let fire = |slot: &mut Vec<f64>| -> bool {
            let before = slot.len();
            slot.retain(|due| *due > now);
            slot.len() != before
        };
        let mut inv = std::mem::take(&mut c.invokes);
        if fire(&mut inv.reset_jump) {
            c.ready_to_jump = true;
        }
        if fire(&mut inv.crouch_ready) {
            c.crouch_ready = true;
        }
        if fire(&mut inv.slide_ready) {
            c.slide_ready = true;
        }
        if fire(&mut inv.clear_landed) {
            c.landed_recently = false;
        }
        if fire(&mut inv.clear_pushed) {
            c.pushed = false;
        }
        if fire(&mut inv.leave_ladder) {
            c.on_ladder = false;
            c.ladder_flag = false;
        }
        c.invokes = inv;
    }
}

/// Swaps the collider after a stance change (the game changes the transform scale).
fn sync_collider(
    mut commands: Commands,
    mut players: Query<(Entity, &mut FpsController, &FpsTuning)>,
) {
    for (entity, mut c, t) in &mut players {
        if c.collider_dirty {
            c.collider_dirty = false;
            commands.entity(entity).insert(t.collider(c.stance));
        }
    }
}

/// What PhysX does with the body at the start of its step, in its order: queued
/// impulses and forces, gravity (if `useGravity`), then linear damping
/// `v *= 1 - drag * dt`. Avian then only solves contacts and moves the body.
fn integrate_forces(
    gravity: Res<Gravity>,
    mut players: Query<(&mut LinearVelocity, &mut FpsController, &FpsTuning)>,
) {
    for (mut vel, mut c, t) in &mut players {
        if c.noclip {
            c.impulse = Vec3::ZERO;
            c.force = Vec3::ZERO;
            vel.0 = Vec3::ZERO;
            continue;
        }
        let mut v = vel.0;
        v += std::mem::take(&mut c.impulse) / t.mass;
        v += std::mem::take(&mut c.force) / t.mass * DT;
        if c.use_gravity {
            v += gravity.0 * DT;
        }
        v *= (1.0 - c.drag * DT).max(0.0);
        vel.0 = v;
    }
}

/// The crouch / stand `transform.position` change (the tick already used the
/// moved position for its own checks).
fn apply_height_shift(mut players: Query<(&mut Position, &mut FpsController)>) {
    for (mut pos, mut c) in &mut players {
        if c.height_shift != 0.0 {
            pos.0.y += c.height_shift;
            c.height_shift = 0.0;
        }
    }
}

/// Sends the audio / particle hook messages queued during the frame.
fn flush_events(
    mut jumped: MessageWriter<Jumped>,
    mut slid: MessageWriter<SlideStarted>,
    mut players: Query<(Entity, &mut FpsController)>,
) {
    for (entity, mut c) in &mut players {
        for e in c.events.drain(..) {
            match e {
                ControllerEvent::Jumped => {
                    jumped.write(Jumped { entity });
                }
                ControllerEvent::SlideStarted => {
                    slid.write(SlideStarted { entity });
                }
            }
        }
    }
}

/// Camera `LateUpdate` (mode 0, `obf_c9510`).
fn camera_follow(
    time: Res<Time>,
    settings: Res<FpsSettings>,
    mut players: Query<(&Transform, &FpsLook, &mut FpsController, &FpsTuning), Without<FpsCamera>>,
    mut cameras: Query<(&mut Transform, &mut FpsCamera)>,
) {
    let dt = time.delta_secs();
    for (mut cam_tf, mut cam) in &mut cameras {
        let Ok((body, look, mut c, t)) = players.get_mut(cam.player) else {
            continue;
        };
        if let Some(v) = c.bob_request.take() {
            cam.bob_once(v);
        }
        for request in c.shake_requests.drain(..) {
            if settings.camera_shake || !request.is_optional {
                cam.shaker.shake(request.preset).strength_scale *= request.strength_scale;
            }
        }
        // Shaker.Update (Camera -> Recoil -> Shake -> Main Camera).
        let (shake_pos, shake_rot) = cam.shaker.update_bevy(dt);
        // Bob spring (obf_e47ae).
        let k = (dt * cam.bob_spring * 0.5).clamp(0.0, 1.0);
        cam.bob_vel = cam.bob_vel.lerp(Vec3::ZERO, k);
        let k = (dt * cam.bob_spring).clamp(0.0, 1.0);
        cam.bob_pos = cam.bob_pos.lerp(cam.bob_vel, k);
        // Slide roll.
        let target = if c.stance == Stance::Sliding {
            4.0
        } else {
            0.0
        };
        cam.tilt = lerp_clamped(cam.tilt, target, dt * 8.0);
        let steady = cam.placed.unwrap_or_else(|| cam.eyes(body, look, &c, t));
        let turn = steady.rotation * cam.recoil;
        cam_tf.translation = steady.translation + turn * shake_pos;
        cam_tf.rotation = turn * shake_rot;
    }
}

// ---------------------------------------------------------------------------
// Fixed tick: PlayerInput.FixedUpdate -> PlayerMovement.Movement
// ---------------------------------------------------------------------------

struct Ctx<'a, 'w, 's> {
    spatial: &'a SpatialQuery<'w, 's>,
    entity: Entity,
    pos: Vec3,
    t: &'a FpsTuning,
    /// `whatIsGround` (layers Ground, Object, Player): everything except the
    /// player itself and trigger volumes that sit on other layers.
    is_ground: &'a dyn Fn(Entity) -> bool,
    /// `whatIsGroundOnly` (layers Ground, Object): the above without other players.
    is_ground_only: &'a dyn Fn(Entity) -> bool,
}

impl Ctx<'_, '_, '_> {
    fn filter(&self) -> SpatialQueryFilter {
        SpatialQueryFilter::from_excluded_entities([self.entity]).with_mask(WHAT_IS_GROUND)
    }
    /// `obf_5fbdc`: `Physics.Raycast` 1 m down from the Feet child, `whatIsGround`.
    fn ground_ray(&self, stance: Stance) -> bool {
        let feet = self.pos + self.t.feet_offset(stance);
        // A PhysX ray does not hit a collider it starts inside.
        let inside = self.spatial.point_intersections(feet, &self.filter());
        self.spatial
            .cast_ray_predicate(feet, Dir3::NEG_Y, 1.0, true, &self.filter(), &|e| {
                (self.is_ground)(e) && !inside.contains(&e)
            })
            .is_some()
    }
    /// `obf_15ded`: `Physics.SphereCast` (radius halfWidth) down from the centre,
    /// distance playerHeight / 2 + halfWidth, `whatIsGroundOnly`. SphereCast
    /// skips colliders the sphere already overlaps.
    fn ground_sphere(&self) -> bool {
        let r = self.t.half_width();
        let dist = self.t.player_height() * 0.5 + r;
        self.spatial
            .cast_shape_predicate(
                &Collider::sphere(r),
                self.pos,
                Quat::IDENTITY,
                Dir3::NEG_Y,
                &ShapeCastConfig {
                    ignore_origin_penetration: true,
                    ..ShapeCastConfig::from_max_distance(dist)
                },
                &self.filter(),
                self.is_ground_only,
            )
            .is_some()
    }
    /// `obf_9a589`: `Physics.SphereCastAll` up from feet + up * width / 3.1, radius
    /// width / 3, distance playerHeight, `whatIsGround`. Any hit that is not the
    /// player itself (tag "Local") or tagged "Water" blocks standing up.
    /// SphereCastAll also returns colliders the sphere starts inside.
    fn can_stand(&self, stance: Stance) -> bool {
        let w = self.t.bounds_width();
        let origin = self.pos + self.t.feet_offset(stance) + Vec3::Y * (w / 3.1);
        let hits = self.spatial.shape_hits(
            &Collider::sphere(w / 3.0),
            origin,
            Quat::IDENTITY,
            Dir3::Y,
            64,
            &ShapeCastConfig {
                ignore_origin_penetration: false,
                ..ShapeCastConfig::from_max_distance(self.t.player_height())
            },
            &self.filter(),
        );
        hits.iter().all(|h| !(self.is_ground)(h.entity))
    }
}

/// `PlayerMovement.Jump`.
fn jump(vel: &mut Vec3, c: &mut FpsController, t: &FpsTuning) {
    if (!c.grounded || c.on_steep) && !c.on_ladder {
        return;
    }
    if !c.ready_to_jump || c.underwater {
        return;
    }
    c.use_gravity = true;
    c.ready_to_jump = false;
    reinvoke(&mut c.invokes.reset_jump, c.now, t.jump_reset_secs);
    c.jump_ticks = 0;
    let jf = t.scaled(t.jump_force);
    if !c.on_ladder {
        add_impulse(c, Vec3::Y * jf * 1.5);
        add_impulse(c, c.normal * jf * 0.5);
    } else {
        add_impulse(c, c.ladder_normal * jf * 2.0);
        c.on_ladder = false;
    }
    // `if (vel.y < 0.5) vel.y = 0; else if (vel.y > 0) vel.y = 0;` In this build
    // both branches write 0 (the second one does not halve the speed).
    if vel.y < 0.5 || vel.y > 0.0 {
        vel.y = 0.0;
    }
    c.events.push(ControllerEvent::Jumped);
}

/// `StartCrouch`. The transform scale and position change at once, so the
/// rest of the tick sees the lowered body.
fn start_crouch(vel: Vec3, pos: &mut Vec3, c: &mut FpsController, forward: Vec3, t: &FpsTuning) {
    if c.stance != Stance::Standing || !c.crouch_ready {
        return;
    }
    c.stance = Stance::Crouching;
    c.crouch_ready = false;
    invoke(&mut c.invokes.crouch_ready, c.now, t.crouch_cooldown);
    c.collider_dirty = true;
    pos.y -= t.crouch_drop;
    if vel.length() <= t.slide_speed_threshold && angle(Vec3::Y, c.normal) <= t.slide_slope_angle {
        return;
    }
    if !c.grounded && !c.on_steep {
        return;
    }
    start_slide(vel, c, forward, t);
}

/// Standing back up (the tail of `obf_1de4d`, same as `StopCrouch`).
fn stop_crouch(pos: &mut Vec3, c: &mut FpsController, t: &FpsTuning) {
    if c.stance == Stance::Sliding {
        reinvoke(&mut c.invokes.slide_ready, c.now, t.slide_cooldown);
    }
    c.stance = Stance::Standing;
    c.collider_dirty = true;
    pos.y += t.crouch_drop;
}

/// `StartSlide` (`obf_fc33d`).
fn start_slide(vel: Vec3, c: &mut FpsController, forward: Vec3, t: &FpsTuning) {
    if !c.slide_ready {
        return;
    }
    let mut boost =
        ((c.last_vel_y.abs() - 10.0).clamp(0.0, 2_147_483_648.0) * t.slide_fall_boost).abs();
    if vel.y > 0.0 {
        boost *= 0.5;
    }
    let ground_angle = angle(Vec3::Y, c.normal);
    if !c.landed_recently || ground_angle.abs() >= 2.0 {
        add_force(c, forward * (t.scaled(t.slide_force) + boost));
    }
    c.stance = Stance::Sliding;
    c.slide_ready = false;
    c.events.push(ControllerEvent::SlideStarted);
}

#[allow(clippy::type_complexity)]
fn movement_tick(
    time: Res<Time>,
    spatial: SpatialQuery,
    zones: Query<(), Or<(With<Water>, With<Ladder>)>>,
    other_players: Query<(), With<PlayerLayer>>,
    mut players: Query<(
        Entity,
        &Position,
        &mut LinearVelocity,
        &mut FpsController,
        &FpsInput,
        &FpsLook,
        &FpsTuning,
    )>,
) {
    let is_ground = |e: Entity| !zones.contains(e);
    let is_ground_only = |e: Entity| !zones.contains(e) && !other_players.contains(e);
    for (entity, position, mut lin, mut c, input, look, t) in &mut players {
        if c.noclip {
            lin.0 = Vec3::ZERO;
            continue;
        }
        let mut ctx = Ctx {
            spatial: &spatial,
            entity,
            pos: position.0,
            t,
            is_ground: &is_ground,
            is_ground_only: &is_ground_only,
        };
        let vel = &mut lin.0;
        let c = &mut *c;
        c.now = time.elapsed_secs_f64();
        // PlayerInput.FixedUpdate: frozen input reaches SetInput as zeros.
        let (mut x, mut y) = (input.axis.x, input.axis.y);
        let (mut crouching, mut sprinting, mut jumping) =
            (input.crouching, input.sprinting, input.jumping);
        if input.frozen {
            (x, y) = (0.0, 0.0);
            (crouching, sprinting, jumping) = (false, false, false);
        }
        let (forward, right) = orientation(look.yaw);

        // moveSpeed for the surface mode, times speedMult.
        let base_speed = t.scaled(t.move_speed);
        let mode_speed = match c.mode {
            1 => base_speed * t.mode1_factor,
            2 => base_speed * t.mode2_factor,
            _ => base_speed,
        };
        c.move_speed = c.speed_mult * mode_speed;
        let move_speed = c.move_speed;

        // Grounded / steep grace counters.
        if !c.grounded_init {
            c.grounded_init = true;
        } else {
            c.grounded_ticks += 1;
            if c.grounded_ticks > t.grace_ticks {
                c.grounded = false;
            }
        }
        if !c.steep_init {
            c.steep_init = true;
            c.steep_ticks = 1;
        } else {
            c.steep_ticks += 1;
            if c.steep_ticks > t.grace_ticks {
                c.on_steep = false;
            }
        }

        let mag = vel_relative_to_look(*vel, look.yaw);
        c.mag = mag;

        if c.dead {
            continue;
        }

        // Crouch input and top speed (obf_1de4d).
        if crouching {
            if c.stance == Stance::Standing {
                start_crouch(*vel, &mut ctx.pos, c, forward, t);
            }
        } else if c.stance != Stance::Standing && ctx.can_stand(c.stance) {
            stop_crouch(&mut ctx.pos, c, t);
        }
        // The body itself is moved right after this system (`apply_height_shift`).
        c.height_shift += ctx.pos.y - position.0.y;
        c.max_speed = if sprinting {
            t.max_speed_sprint
        } else {
            t.max_speed_walk
        };
        if c.stance == Stance::Crouching {
            c.max_speed *= t.crouch_speed_factor;
        }

        // Underwater: drag on, swim along the camera, nothing else.
        if c.underwater {
            if c.drag <= 0.0 {
                c.drag = t.underwater_drag;
            }
            let cam_forward = Quat::from_euler(
                EulerRot::YXZ,
                look.yaw.to_radians(),
                look.pitch.to_radians(),
                0.0,
            ) * Vec3::NEG_Z;
            add_force(c, cam_forward * y * t.underwater_force);
            add_force(c, right * x * t.underwater_force);
            continue;
        }
        if c.drag > 0.0 {
            c.drag = 0.0;
        }

        // Ladders.
        if c.on_ladder || c.ladder_flag {
            if !c.on_ladder {
                c.on_ladder = true;
            }
            let feet_y = ctx.pos.y + t.feet_offset(c.stance).y;
            if !ctx.ground_sphere() || feet_y <= c.ladder_y || vel.y.abs() >= 0.1 {
                ladder_move(vel, c, x, y, forward, right, t);
                c.ladder_flag = false;
                continue;
            }
            c.ladder_flag = true;
        }

        // Extra gravity in the air.
        if !c.grounded {
            add_force(c, Vec3::NEG_Y * t.scaled(t.extra_gravity));
        }

        counter_movement(
            &ctx, vel, c, x, y, mag, forward, right, jumping, move_speed, t,
        );

        // Too slow to keep sliding (or crouch-walking): become crouched.
        if c.stance != Stance::Standing && vel.length() < t.slide_speed_threshold {
            if c.stance == Stance::Sliding {
                reinvoke(&mut c.invokes.slide_ready, c.now, t.slide_cooldown);
            }
            c.stance = Stance::Crouching;
        }

        stick_to_slope(&ctx, vel, c, x, y, mag, crouching, jumping, t);

        if c.ready_to_jump && jumping && c.grounded {
            jump(vel, c, t);
        }

        if c.stance == Stance::Sliding && c.grounded && c.ready_to_jump {
            add_force(c, Vec3::NEG_Y * t.slide_down_force);
        }

        // Drop input that would push past top speed.
        let max = c.max_speed;
        let (mut cx, mut cy) = (x, y);
        if (cx > 0.0 && mag.x > max) || (cx < 0.0 && mag.x < -max) {
            cx = 0.0;
        }
        if (cy > 0.0 && mag.y > max) || (cy < 0.0 && mag.y < -max) {
            cy = 0.0;
        }

        // Control multipliers.
        let opposing_y = (mag.y < -t.threshold && y > 0.0) || (mag.y > t.threshold && y < 0.0);
        let (mult_f, mult_r) = if !c.grounded {
            let f = if opposing_y {
                (mag.y * 0.025).abs().max(0.5)
            } else {
                0.2
            };
            (f, 0.2)
        } else if c.stance == Stance::Sliding {
            (if opposing_y { 0.25 } else { 0.0 }, 0.15)
        } else {
            (1.0, 1.0)
        };

        add_force(c, forward * cy * move_speed * 0.02 * mult_f);
        add_force(c, right * cx * move_speed * 0.02 * mult_r);

        // In the air, strafing bleeds forward speed and forward input bleeds sideways speed.
        if !c.grounded {
            if cx != 0.0 {
                add_force(c, -forward * mag.y * move_speed * 0.02 * t.air_damp);
            }
            if cy != 0.0 {
                add_force(c, -right * mag.x * move_speed * 0.02 * t.air_damp);
            }
        }

        // Tick-based jump cooldown (beats the 0.25 s invoke).
        if !c.ready_to_jump {
            c.jump_ticks += 1;
            if c.jump_ticks >= t.jump_cooldown_ticks {
                c.ready_to_jump = true;
                c.invokes.reset_jump.clear();
            }
        }
    }
}

/// `obf_5b380`: climb. Input is turned 90 degrees about the ladder's right axis,
/// so pushing into the ladder goes up.
fn ladder_move(
    vel: &mut Vec3,
    c: &mut FpsController,
    x: f32,
    y: f32,
    forward: Vec3,
    right: Vec3,
    t: &FpsTuning,
) {
    let wish = right * x + forward * y;
    // Unity AngleAxis(90, right) mirrored into right-handed space is -90 degrees.
    let climb = Quat::from_axis_angle(c.ladder_right, -PI / 2.0) * wish;
    let crouch = if c.stance != Stance::Standing {
        0.5
    } else {
        1.0
    };
    *vel = climb * t.ladder_speed * crouch;
    if c.grounded && angle(wish, c.ladder_normal) < 50.0 {
        c.on_ladder = false;
    }
}

/// `obf_4d7e5`: stop-dead, overspeed bleed and counter-movement.
#[allow(clippy::too_many_arguments)]
fn counter_movement(
    ctx: &Ctx,
    vel: &mut Vec3,
    c: &mut FpsController,
    x: f32,
    y: f32,
    mag: Vec2,
    forward: Vec3,
    right: Vec3,
    jumping: bool,
    move_speed: f32,
    t: &FpsTuning,
) {
    let mass = t.mass;
    let no_x = x.abs() < 0.05;
    let no_y = y.abs() < 0.05;

    if no_x
        && no_y
        && vel.length() < 1.0
        && c.grounded
        && !jumping
        && !c.pushed
        && c.jump_ticks > 2
        && ctx.ground_ray(c.stance)
    {
        // Velocity zero, then obf_fd3ef(true): velocity zero again and
        // useGravity off (the slope check later in the tick turns it back on
        // when not on a slope). Forces queued earlier this tick still apply.
        *vel = Vec3::ZERO;
        c.grounded_ticks = 0;
        c.use_gravity = false;
        return;
    }

    c.counter_movement *= c.speed_mult;
    if !(c.grounded && c.ready_to_jump) {
        return;
    }
    c.counter_movement = match c.mode {
        1 => t.counter_movement * 0.5,
        2 => t.counter_movement * 0.75,
        _ => t.counter_movement,
    };
    let cm = c.counter_movement;

    if c.stance == Stance::Sliding {
        add_force(
            c,
            -vel.normalize_or_zero() * (move_speed * 0.02) * t.slide_counter_movement,
        );
        return;
    }

    let horizontal = xz(*vel).length();
    if horizontal > c.max_speed {
        let factor = if c.speed_mult < 1.0 || horizontal >= 20.0 {
            0.01
        } else {
            0.1
        };
        let f = ((horizontal - c.max_speed) / DT * mass).clamp(0.0, move_speed * factor);
        add_force(c, -xz(vel.normalize_or_zero()) * f);
    }

    let thr = t.threshold;
    if mag.x.abs() > thr && no_x && c.idle_x > 1 {
        add_force(c, right * move_speed * 0.02 * -mag.x * cm);
    }
    if mag.y.abs() > thr && no_y && c.idle_y > 1 {
        add_force(c, forward * move_speed * 0.02 * -mag.y * cm);
    }
    if (mag.x < -thr && x > 0.0) || (mag.x > thr && x < 0.0) {
        add_force(c, right * move_speed * 0.02 * -mag.x * cm * 2.0);
    }
    if (mag.y < -thr && y > 0.0) || (mag.y > thr && y < 0.0) {
        add_force(c, forward * move_speed * 0.02 * -mag.y * cm * 2.0);
    }
    c.idle_x = if no_x { c.idle_x + 1 } else { 0 };
    c.idle_y = if no_y { c.idle_y + 1 } else { 0 };
}

/// `obf_a6a40`: gravity off and drift killed while idle on a slope.
#[allow(clippy::too_many_arguments)]
fn stick_to_slope(
    ctx: &Ctx,
    vel: &mut Vec3,
    c: &mut FpsController,
    x: f32,
    y: f32,
    mag: Vec2,
    crouching: bool,
    jumping: bool,
    t: &FpsTuning,
) {
    if c.grounded
        && c.on_slope
        && !c.on_steep
        && !crouching
        && !jumping
        && c.jump_ticks >= t.jump_cooldown_ticks
        && x.abs() < 0.05
        && y.abs() < 0.05
        && !c.pushed
        && ctx.ground_ray(c.stance)
    {
        c.use_gravity = false;
        if vel.y > 0.0 {
            vel.y = 0.0;
        } else if mag.length() < 1.0 {
            *vel = Vec3::ZERO;
        }
        return;
    }
    c.use_gravity = true;
}

// ---------------------------------------------------------------------------
// After the physics step: triggers (water, ladders) and collisions
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn physics_callbacks(
    time: Res<Time>,
    spatial: SpatialQuery,
    collisions: Collisions,
    water: Query<(), With<Water>>,
    ladders: Query<&GlobalTransform, With<Ladder>>,
    surfaces: Query<&Surface>,
    sensors: Query<(), With<Sensor>>,
    other_players: Query<(), With<PlayerLayer>>,
    mut landed: MessageWriter<Landed>,
    mut players: Query<(
        Entity,
        &Position,
        &Collider,
        &LinearVelocity,
        &mut FpsController,
        &FpsInput,
        &FpsLook,
        &FpsTuning,
    )>,
) {
    for (entity, pos, collider, lin, mut c, input, look, t) in &mut players {
        let vel = lin.0;
        let c = &mut *c;
        c.now = time.elapsed_secs_f64();
        let (forward, right) = orientation(look.yaw);
        // The movement fields SetInput last wrote.
        let (x, y) = if input.frozen {
            (0.0, 0.0)
        } else {
            (input.axis.x, input.axis.y)
        };
        let crouching = input.crouching && !input.frozen;

        // --- Triggers --------------------------------------------------------
        let overlaps = spatial.shape_intersections(
            collider,
            pos.0,
            Quat::IDENTITY,
            &SpatialQueryFilter::from_excluded_entities([entity]),
        );
        // Water: OnTriggerEnter sets isUnderwater, OnTriggerExit clears it.
        c.underwater = overlaps.iter().any(|e| water.contains(*e));
        // Ladder: OnTriggerStay -> RefreshLadder every step.
        for e in &overlaps {
            if let Ok(ladder) = ladders.get(*e) {
                refresh_ladder(c, pos.0, ladder, x, y, forward, right, t);
            }
        }

        // --- Collisions --------------------------------------------------------
        // Both callbacks only look at objects on the whatIsGround layers.
        let mut now_touching = EntityHashSet::default();
        for pair in collisions.collisions_with(entity) {
            if !pair.is_touching() || pair.manifolds.is_empty() {
                continue;
            }
            let other = if pair.collider1 == entity {
                pair.collider2
            } else {
                pair.collider1
            };
            if sensors.contains(other) {
                continue;
            }
            now_touching.insert(other);
            // Manifold normals point from collider1 to collider2; flip so they
            // point out of the other surface, towards the player.
            let flip = if pair.collider1 == entity { -1.0 } else { 1.0 };

            if !c.touching.contains(&other) {
                // OnCollisionEnter (uses the first contact only).
                let n = pair.manifolds[0].normal * flip;
                let slope = angle(Vec3::Y, n);
                if slope < t.max_ground_angle {
                    if !c.grounded {
                        c.landed_recently = true;
                        invoke(
                            &mut c.invokes.clear_landed,
                            c.now,
                            t.landing_slide_block_secs,
                        );
                    }
                    c.mode = match surfaces.get(other) {
                        Ok(Surface::Ice) => 1,
                        Ok(Surface::IceButNotThatIcy) => 2,
                        Err(_) => 0,
                    };
                    let mut damage = None;
                    if c.last_vel_y < -12.0 {
                        c.bob_request = Some(Vec3::new(0.0, c.last_vel_y, 0.0));
                        let fall = c.last_vel_y.abs();
                        // obf_82cdb: no damage when crouched/sliding onto a
                        // 12-85 degree slope that is not another player.
                        let exempt = !other_players.contains(other)
                            && c.stance != Stance::Standing
                            && slope > t.no_damage_slope_min
                            && slope < t.no_damage_slope_max;
                        if fall > 30.0 && !exempt && !c.on_steep {
                            damage = Some((fall - 30.0).powf(1.3) as i32).filter(|d| *d > 1);
                        }
                    }
                    landed.write(Landed {
                        entity,
                        fall_speed: c.last_vel_y,
                        damage,
                    });
                    c.last_vel_y = 0.0;
                }
                // Unity sends Enter, not Stay, on the first step of a contact.
                continue;
            }

            // OnCollisionStay: every contact point.
            for manifold in &pair.manifolds {
                let mut n = manifold.normal * flip;
                n.y = n.y.abs();
                let a = angle(Vec3::Y, n);
                for point in &manifold.points {
                    if a < t.max_ground_angle {
                        if point.point.y <= pos.y {
                            c.on_slope = a > 1.0;
                            c.normal = n;
                            c.grounded = true;
                            c.ground_entity = Some(other);
                            c.grounded_init = false;
                            c.grounded_ticks = 0;
                            if crouching
                                && Vec2::new(vel.x, vel.z).length() > t.slide_speed_threshold
                                && c.stance != Stance::Sliding
                            {
                                start_slide(vel, c, forward, t);
                            }
                        }
                    } else if a < 89.0 && a > t.max_ground_angle {
                        if crouching && c.last_vel_y.abs() > 4.0 && c.stance != Stance::Sliding {
                            start_slide(vel, c, forward, t);
                        }
                        c.normal = n;
                        c.on_steep = true;
                        c.steep_init = false;
                        c.steep_ticks = 0;
                    }
                }
            }
        }
        c.touching = now_touching;
    }
}

/// `RefreshLadder`.
#[allow(clippy::too_many_arguments)]
fn refresh_ladder(
    c: &mut FpsController,
    pos: Vec3,
    ladder: &GlobalTransform,
    x: f32,
    y: f32,
    forward: Vec3,
    right: Vec3,
    t: &FpsTuning,
) {
    c.on_ladder = true;
    c.ladder_normal = ladder.forward().into();
    c.ladder_right = ladder.right().into();
    c.ladder_y = ladder.translation().y;
    let wish = right * x + forward * y;
    let feet_y = pos.y + t.feet_offset(c.stance).y;
    if feet_y < c.ladder_y && c.grounded && angle(wish, c.ladder_normal) < 50.0 {
        c.on_ladder = false;
        c.ladder_flag = false;
        return;
    }
    if c.jump_ticks > 1 {
        reinvoke(&mut c.invokes.leave_ladder, c.now, t.ladder_leave_delay);
        return;
    }
    c.on_ladder = false;
    c.ladder_flag = false;
}

// ---------------------------------------------------------------------------
// Public API: game hazards
// ---------------------------------------------------------------------------

/// `PushPlayer`: adds velocity, turns gravity on, zeroes speedMult (it recovers
/// at +1 per second) and blocks stop-dead / slope sticking for 0.5 s.
pub fn push_player(vel: &mut LinearVelocity, c: &mut FpsController, push: Vec3) {
    vel.0 += push;
    c.pushed = true;
    c.use_gravity = true;
    invoke(&mut c.invokes.clear_pushed, c.now, 0.5);
    c.speed_mult = 0.0;
    push_shake(c);
}

/// `obf_11107.PushShake`: the "Push" preset at full strength.
pub fn push_shake(c: &mut FpsController) {
    shake_camera(c, ShakePreset::PUSH);
}

/// `obf_11107.DamageShake(d)`: the "Damage" preset, strength scale clamp(2d, 0.2, 1).
pub fn damage_shake(c: &mut FpsController, d: f32) {
    c.shake_requests.push(ShakeRequest {
        preset: ShakePreset::DAMAGE,
        strength_scale: (d + d).clamp(0.2, 1.0),
        is_optional: true,
    });
}

/// `obf_11107.GunShake(s)`: the "GunShake" preset scaled by s.
pub fn gun_shake(c: &mut FpsController, s: f32) {
    c.shake_requests.push(ShakeRequest {
        preset: ShakePreset::GUN,
        strength_scale: s,
        is_optional: true,
    });
}

/// `obf_11107.ShakeWithPreset`: any preset at full strength.
pub fn shake_camera(c: &mut FpsController, preset: ShakePreset) {
    c.shake_requests.push(ShakeRequest {
        preset,
        strength_scale: 1.0,
        is_optional: true,
    });
}

/// `ShakeWithPresetAndRatio` `0x11EB390`, as everything uses it that shakes the ground: full
/// strength up to half of `reach`, weaker behind that. It is the only one that does not ask for
/// the setting "Camera Shake".
pub fn shake_from_afar(c: &mut FpsController, preset: ShakePreset, distance: f32, reach: f32) {
    let ratio = 1.0 - distance / reach;
    if ratio > 0.0 {
        c.shake_requests.push(ShakeRequest {
            preset,
            strength_scale: (ratio + ratio).clamp(0.2, 1.0),
            is_optional: false,
        });
    }
}

/// `BouncePlayer`: replaces the velocity and turns gravity on.
pub fn bounce_player(vel: &mut LinearVelocity, c: &mut FpsController, bounce: Vec3) {
    vel.0 = bounce;
    c.use_gravity = true;
    push_shake(c);
}

/// `ResetState`: out of the water, velocity zero.
pub fn reset_player(vel: &mut LinearVelocity, c: &mut FpsController) {
    c.underwater = false;
    vel.0 = Vec3::ZERO;
}
