//! The item in this player's own hand: how it hangs in front of the view, sways with every
//! movement, jumps back with a shot and flies around with a swing (`Gun.Update` `0x1146ED0`,
//! `ItemAnimations.PlayMeleeAnimation` `0x17B5270`).

use super::{
    Backstage, ItemModel,
    models::{Item, Joint, Models, NodeMotion, Workshop},
};
use crate::{effect::particles::Show, lobby::is_online};
use avian3d::prelude::LinearVelocity;
use bevy::{
    asset::embedded_asset,
    camera::visibility::NoFrustumCulling,
    ecs::system::SystemParam,
    input::mouse::AccumulatedMouseMotion,
    light::NotShadowCaster,
    mesh::MeshVertexBufferLayoutRef,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
    },
    shader::{ShaderDefVal, ShaderRef},
};
use fps_controller::{
    controller::{FpsCamera, FpsController, FpsLook, MovementEvents, Stance},
    net::{
        convert::{rotation, vector},
        hands::Grip,
        items::{PISTOL, REVOLVER, Slot, item},
    },
    online::{
        Online,
        combat::{CombatCue, Muzzle},
        view::View,
    },
};

/// "WeaponPos" below the camera and "WeaponOffset" below that, in Unity's axes like everything
/// that moves them.
const REST: Vec3 = Vec3::new(0.79, -0.79, 1.52);
const OFFSET: Vec3 = Vec3::new(-0.45, 0.25, -0.54);
/// A new item comes up from here.
const LOWERED: Vec3 = Vec3::NEG_Y;
/// `Gun.SpeedBob` `0x11441F0`: metres from side to side, metres per second there, and the
/// slowest walk that shakes the item.
const BOB: Vec3 = Vec3::new(0.12, 0.08, 0.1);
const BOB_SPEED: f32 = 0.45;
const BOB_FROM: f32 = 4.0;
/// `0x1146AD0`: metres that the item stays behind for every metre per second, and the most.
const LAG: f32 = 0.01;
const LONGEST_LAG: f32 = 0.6;
/// `gunDrag` times `currentGunDragMultiplier`: metres for every unit of the mouse axes, which
/// are a tenth of the counts.
const DRAG: f32 = 0.2 * 0.6 * 0.1;
/// `Gun.Rotation` `0x1145520`: degrees that a metre of this turns the item.
const DRAG_TURN: Vec3 = Vec3::new(80.0, -40.0, 0.03 * 50.0);
/// How fast everything follows its goal.
const DRAG_RATE: f32 = 10.0;
const PLACE_RATE: f32 = 15.0;
const TURN_RATE: f32 = 20.0;
/// Seconds in which a kick is over.
const KICK_SECONDS: f32 = 0.05;
const KICK_TURN_SECONDS: f32 = 0.07;
/// `Gun.ShootGun` `0x11408E0`: metres back and degrees up for a kick of 1.
const KICK_BACK: f32 = 0.5;
const KICK_UP: f32 = 20.0;
/// What the items' own camera sees: half of its angle, as in `hand.wesl`.
const HALF_ANGLE: f32 = 30.0;
/// Where a bomb burns (its object "Fire").
pub const WICK: Vec3 = Vec3::new(0.0, 0.598, 0.0);
/// The animator "LocalCamera" leaves the swing after this share of it, and takes so many
/// seconds to rest.
const SWING_SHARE: f32 = 0.75;
const SWING_REST: f32 = 0.25;

/// Draws something as the second camera of the original does, which only sees items: always
/// from the same angle, and in front of all walls.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
struct InHand {}

impl MaterialExtension for InHand {
    fn vertex_shader() -> ShaderRef {
        "embedded://CBRW/lobby/figures/hand.wesl".into()
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    /// The passes before this one have not seen the item: their normals and corners belong
    /// to the wall behind it.
    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let foreign = ["LOAD_PREPASS_NORMALS", "SCREEN_SPACE_AMBIENT_OCCLUSION"];
        let foreign = foreign.map(ShaderDefVal::from);
        let of_vertices = &mut descriptor.vertex.shader_defs;
        of_vertices.retain(|part| !foreign.contains(part));
        if let Some(fragment) = &mut descriptor.fragment {
            fragment.shader_defs.retain(|part| !foreign.contains(part));
        }
        Ok(())
    }
}

type HandMaterial = ExtendedMaterial<StandardMaterial, InHand>;

/// `GunComponent.viewModelRecoil`: how far a shot throws the gun back and up.
fn kick(gun: i32) -> Vec2 {
    match gun {
        PISTOL => Vec2::new(1.0, 2.0),
        REVOLVER => Vec2::new(1.5, 3.0),
        _ => Vec2::ZERO,
    }
}

/// Something that has been thrown out of its rest and comes back (`Vector3.SmoothDamp`).
#[derive(Debug, Default)]
struct Kick {
    away: Vec3,
    speed: Vec3,
}

impl Kick {
    fn settle(&mut self, time: f32, seconds: f32) {
        let rate = 2.0 / time;
        let x = rate * seconds;
        let rest = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
        let step = (self.speed + rate * self.away) * seconds;
        let away = (self.away + step) * rest;
        *self = if self.away.dot(away) < 0.0 {
            Self::default()
        } else {
            Self {
                away,
                speed: (self.speed - rate * step) * rest,
            }
        };
    }
}

/// What the item feels in one frame.
#[derive(Debug, Clone, Copy, Default)]
struct Senses {
    /// Seconds since the start of the game, and since the last frame.
    now: f32,
    seconds: f32,
    /// Counts of the mouse to the right and upwards.
    mouse: Vec2,
    /// To the right, upwards and to where the player looks, in metres per second.
    velocity: Vec3,
    /// On the ground and not crouching.
    walks: bool,
}

/// "WeaponPos", in Unity's axes.
#[derive(Debug)]
struct Sway {
    place: Vec3,
    turn: Quat,
    drag: Vec2,
    lag: Vec3,
    kick: Kick,
    kick_turn: Kick,
}

impl Default for Sway {
    fn default() -> Self {
        Self {
            place: REST,
            turn: Quat::IDENTITY,
            drag: Vec2::ZERO,
            lag: Vec3::ZERO,
            kick: Kick::default(),
            kick_turn: Kick::default(),
        }
    }
}

/// `Mathf.PingPong` around zero.
fn bob(now: f32, size: f32) -> f32 {
    let along = (BOB_SPEED * now).rem_euclid(2.0 * size);
    size - (along - size).abs() - size / 2.0
}

impl Sway {
    fn shoot(&mut self, gun: i32) {
        let Vec2 { x: back, y: up } = kick(gun);
        self.kick.away.z -= KICK_BACK * back;
        self.kick_turn.away.x -= KICK_UP * up;
    }

    fn step(&mut self, senses: Senses) {
        let part = |rate: f32| (rate * senses.seconds).min(1.0);
        self.kick.settle(KICK_SECONDS, senses.seconds);
        self.kick_turn.settle(KICK_TURN_SECONDS, senses.seconds);
        let lag = (-LAG * senses.velocity).clamp_length_max(LONGEST_LAG);
        self.lag = self.lag.lerp(lag, part(DRAG_RATE));
        self.drag = self.drag.lerp(-DRAG * senses.mouse, part(DRAG_RATE));

        let tilt = self.drag.length().copysign(self.drag.x);
        let angles = DRAG_TURN * Vec3::new(self.drag.y, self.drag.x, tilt) + self.kick_turn.away;
        let [x, y, z] = angles.to_array().map(f32::to_radians);
        // Unity turns about z first, then about x, then about y.
        let turn = Quat::from_euler(EulerRot::YXZ, y, x, z);
        self.turn = self.turn.lerp(turn, part(TURN_RATE));

        let shakes = senses.walks && senses.velocity.length() >= BOB_FROM;
        let bob = if shakes {
            BOB.map(|size| bob(senses.now, size))
        } else {
            Vec3::ZERO
        };
        let goal = REST + self.drag.extend(0.0) + bob + self.kick.away + self.lag;
        self.place = self.place.lerp(goal, part(PLACE_RATE));
    }

    fn pose(&self) -> Transform {
        Transform::from_translation(vector(self.place)).with_rotation(rotation(self.turn))
    }
}

/// The motion "Melee0".
#[derive(Debug)]
struct Swing {
    /// Seconds of the motion that are over, and how many of them pass in a second.
    at: f32,
    speed: f32,
}

impl Swing {
    /// Where "WeaponParent" is, or nothing when it is over.
    fn pose(&self, motion: &NodeMotion) -> Option<Transform> {
        let left = self.at - SWING_SHARE * motion.seconds;
        let rest = (left / self.speed / SWING_REST).max(0.0);
        if rest >= 1.0 {
            return None;
        }
        let mut pose = [Transform::IDENTITY];
        motion.show(self.at, &mut pose);
        let [pose] = pose;
        let turn = pose.rotation.lerp(Quat::IDENTITY, rest);
        Some(Transform::from_translation(pose.translation * (1.0 - rest)).with_rotation(turn))
    }
}

#[derive(SystemParam)]
struct Shelf<'w, 's> {
    commands: Commands<'w, 's>,
    usual: Res<'w, Assets<StandardMaterial>>,
    own: ResMut<'w, Assets<HandMaterial>>,
}

impl Shelf<'_, '_> {
    /// Hangs an item on the camera. It is seen as soon as it has a place.
    fn take(&mut self, number: i32, models: &Models, camera: Entity) -> Option<Entity> {
        let item = models.items.get(usize::try_from(number).ok()?)?;
        let hung = (
            Joint,
            ItemModel(number),
            Visibility::Hidden,
            ChildOf(camera),
        );
        let shown = self.commands.spawn(hung).id();
        self.hang(item, models, shown);
        Some(shown)
    }

    fn hang(&mut self, item: &Item, models: &Models, on: Entity) {
        for (mesh, material) in models.looks(&item.parts) {
            let Some(base) = self.usual.get(material).cloned() else {
                continue;
            };
            let material = self.own.add(ExtendedMaterial {
                base,
                extension: InHand {},
            });
            self.commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material),
                NotShadowCaster,
                NoFrustumCulling,
                ChildOf(on),
            ));
        }
    }
}

/// All items get ready before the first one is taken.
fn rehearse(workshop: Res<Workshop>, stages: Query<Entity, Added<Backstage>>, mut shelf: Shelf) {
    let Some(models) = workshop.models() else {
        return;
    };
    for stage in &stages {
        for item in &models.items {
            shelf.hang(item, models, stage);
        }
    }
}

/// This player's hand, as long as there is the same camera.
#[derive(Debug, Default)]
struct Hand {
    camera: Option<Entity>,
    grip: Option<Grip>,
    shown: Option<Entity>,
    sway: Sway,
    swing: Option<Swing>,
}

type Body = (
    &'static FpsLook,
    &'static FpsController,
    &'static LinearVelocity,
);

fn feel(time: &Time, mouse: &AccumulatedMouseMotion, bodies: &Query<Body>) -> Senses {
    let still = Senses {
        now: time.elapsed_secs(),
        seconds: time.delta_secs(),
        mouse: Vec2::new(mouse.delta.x, -mouse.delta.y),
        ..default()
    };
    let Some((look, controller, velocity)) = bodies.iter().next() else {
        return still;
    };
    let ahead = Quat::from_rotation_y(-look.yaw.to_radians()) * velocity.0;
    Senses {
        velocity: vector(ahead),
        walks: controller.grounded && controller.stance == Stance::Standing,
        ..still
    }
}

fn carry(
    (time, mouse): (Res<Time>, Res<AccumulatedMouseMotion>),
    (online, view, workshop): (Res<Online>, Res<View>, Res<Workshop>),
    mut shelf: Shelf,
    (mut hand, mut muzzle): (Local<Hand>, ResMut<Muzzle>),
    mut cues: MessageReader<CombatCue>,
    (cameras, bodies): (Query<Entity, With<FpsCamera>>, Query<Body>),
    mut places: Query<(&mut Transform, &mut Visibility), With<Joint>>,
) {
    let camera = cameras.iter().next();
    if hand.camera != camera {
        *hand = Hand {
            camera,
            ..default()
        };
    }
    let (Some(camera), Some(models)) = (camera, workshop.models()) else {
        cues.clear();
        return;
    };
    let hand = &mut *hand;
    let grip = online.client().hands().grip();
    if grip != hand.grip {
        let thing = |grip: Option<Grip>| grip.map(|grip| (grip.item, grip.object));
        // The same item only comes up again.
        if thing(grip) != thing(hand.grip) {
            if let Some(shown) = hand.shown.take() {
                shelf.commands.entity(shown).try_despawn();
            }
            hand.shown = grip.and_then(|grip| shelf.take(grip.item, models, camera));
        }
        if grip.is_some() {
            hand.sway.kick.away += LOWERED;
        }
        (hand.grip, hand.swing) = (grip, None);
    }
    for cue in cues.read() {
        let number = match *cue {
            CombatCue::Used { player, item, .. } if player == online.me() => item,
            _ => continue,
        };
        match item(number) {
            Some(kind) if kind.slot == Slot::Melee => {
                let speed = kind.uses_per_minute / 60.0;
                hand.swing = Some(Swing { at: 0.0, speed });
            }
            _ => hand.sway.shoot(number),
        }
    }
    hand.sway.step(feel(&time, &mouse, &bodies));
    let swing = hand.swing.as_mut().and_then(|swing| {
        swing.at += swing.speed * time.delta_secs();
        swing.pose(&models.swing)
    });
    if swing.is_none() {
        hand.swing = None;
    }

    let (Some(shown), Some(grip)) = (hand.shown, hand.grip) else {
        return;
    };
    let Ok((mut place, mut visibility)) = places.get_mut(shown) else {
        return;
    };
    let item = &models.items[grip.item as usize];
    *place = hand.sway.pose()
        * Transform::from_translation(vector(OFFSET))
        * swing.unwrap_or_default()
        * Transform::from_translation(item.offset).with_rotation(item.turn);
    muzzle.0 = place.transform_point(item.tip.unwrap_or_default());
    visibility.set_if_neq(if *view == View::Eyes {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
}

type Fire = (With<Show>, Without<ItemModel>);

/// The camera of the items draws the fire of a bomb as well. Here the main camera draws all
/// particles, so the fire goes to where that sees it at the same place in the same size.
fn hold_fire(
    cameras: Query<&Projection, With<FpsCamera>>,
    items: Query<(&Transform, &ChildOf), With<ItemModel>>,
    mut fires: Query<(&mut Transform, &ChildOf), Fire>,
) {
    for (mut fire, item) in &mut fires {
        let Ok((item, camera)) = items.get(item.parent()) else {
            continue;
        };
        if let Ok(Projection::Perspective(eye)) = cameras.get(camera.parent()) {
            let zoom = (eye.fov / 2.0).tan() / HALF_ANGLE.to_radians().tan();
            *fire = seen_as_item(item, WICK, zoom);
        }
    }
}

/// How an effect hangs on an item so that a camera with a `zoom` times wider view shows its
/// point `middle` where the items' camera would.
fn seen_as_item(item: &Transform, middle: Vec3, zoom: f32) -> Transform {
    let seen = item.transform_point(middle) * Vec3::new(zoom, zoom, 1.0);
    let back = item.compute_affine().inverse();
    let place = back.transform_point3(seen) - middle * zoom;
    Transform::from_translation(place).with_scale(Vec3::splat(zoom))
}

/// When the item in the own hand has its place for a frame.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CarryItem;

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "hand.wesl");
    app.add_plugins(MaterialPlugin::<HandMaterial>::default())
        .add_systems(Update, rehearse.run_if(is_online))
        .add_systems(
            PostUpdate,
            (carry, hold_fire)
                .chain()
                .in_set(CarryItem)
                .run_if(is_online)
                .after(MovementEvents)
                .before(TransformSystems::Propagate),
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f32 = 0.01;

    fn after(sway: &mut Sway, seconds: f32, senses: Senses) -> Vec3 {
        let steps = (seconds / STEP) as usize;
        for step in 0..steps {
            sway.step(Senses {
                now: step as f32 * STEP,
                seconds: STEP,
                ..senses
            });
        }
        sway.place - REST
    }

    #[test]
    fn a_kick_is_over_after_a_moment() {
        let mut sway = Sway::default();
        sway.shoot(PISTOL);
        assert!(after(&mut sway, 0.05, Senses::default()).z < -0.05);
        assert!(sway.turn.x < -0.05, "the muzzle goes up: {:?}", sway.turn);
        assert!(after(&mut sway, 1.0, Senses::default()).length() < 1e-3);
        assert!(sway.turn.angle_between(Quat::IDENTITY) < 1e-2);
    }

    #[test]
    fn the_item_stays_behind_the_body_and_the_mouse() {
        let running = Senses {
            velocity: Vec3::Z * 13.0,
            ..default()
        };
        let away = after(&mut Sway::default(), 2.0, running);
        assert!(away.distance(Vec3::NEG_Z * 0.13) < 1e-3, "{away}");
        let turning = Senses {
            mouse: Vec2::X * 10.0,
            ..default()
        };
        let mut sway = Sway::default();
        let away = after(&mut sway, 2.0, turning);
        assert!(away.distance(Vec3::NEG_X * 0.12) < 1e-3, "{away}");
        assert!(sway.turn.y > 0.0, "{:?}", sway.turn);
    }

    #[test]
    fn a_fuse_burns_where_the_item_is_drawn() {
        let item = Transform::from_xyz(0.3, -0.4, -1.1).with_rotation(Quat::from_euler(
            EulerRot::YXZ,
            0.4,
            0.2,
            -0.3,
        ));
        let zoom = 1.6;
        let fire = seen_as_item(&item, WICK, zoom);
        // On a picture everything goes towards the middle with the distance.
        let on_picture = |point: Vec3| point.xy() / -point.z;
        for (above, least) in [(Vec3::ZERO, 1e-5), (Vec3::new(0.02, 0.05, 0.01), 0.02)] {
            let drawn = on_picture((item * fire).transform_point(WICK + above));
            let wanted = on_picture(item.transform_point(WICK + above)) * zoom;
            assert!(drawn.distance(wanted) < least, "{drawn} {wanted}");
        }
    }

    #[test]
    fn only_a_walk_shakes_the_item() {
        for size in BOB.to_array() {
            let places = (0..1000).map(|step| bob(step as f32 * STEP, size));
            let most = places.clone().fold(f32::MIN, f32::max);
            let least = places.fold(f32::MAX, f32::min);
            assert!((most - size / 2.0).abs() < 0.01 && (least + size / 2.0).abs() < 0.01);
        }
        let walking = Senses {
            velocity: Vec3::X * 6.0,
            walks: true,
            ..default()
        };
        let mut sway = Sway::default();
        let there = after(&mut sway, 1.0, walking);
        assert!((there.y).abs() > 1e-3 || (there.z).abs() > 1e-3, "{there}");
    }
}
