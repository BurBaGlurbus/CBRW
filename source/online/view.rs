//! Where the camera is in an online game (`MoveCamera`): in the player's head, above the map
//! before a round, looking back at the player's death, or with the others.

use super::Online;
use super::map::{MapFacts, MapWorld};
use super::others::OtherPlayer;
use crate::controller::{FpsCamera, FpsLook, FpsSettings};
use crate::net::packet::{ModeState, PlayerId};
use crate::net::round::Round;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions};

/// `MoveCamera.PlayerDied` `0x136C720`: seconds until the dead watch the others.
const DEATH_SECONDS: f32 = 4.0;
/// The camera flies this far up and back from where the player died.
const DEATH_RISE: f32 = 2.0;
const DEATH_RETREAT: f32 = 5.0;
/// `MoveCamera.SpectateCamera` `0x13724C0`.
const ORBIT_DISTANCE: f32 = 10.0;
const ORBIT_TURN_SPEED: f32 = 10.0;
const ORBIT_ZOOM_SPEED: f32 = 4.0;
/// A wall behind the watched player keeps this much from the camera.
const ORBIT_MARGIN: f32 = 0.8;
const ORBIT_THICKNESS: f32 = 0.1;
/// Degrees per mouse count: Unity's axes are a tenth of the counts, times 1.5.
const ORBIT_SENSITIVITY: f32 = 0.15;
/// `MoveCamera.FreeCam` `0x136FA40`: metres per second, sideways share and sprint factor.
const FLIGHT_SPEED: f32 = 15.0;
const FLIGHT_SIDE: f32 = 0.75;
const FLIGHT_SPRINT: f32 = 3.5;
/// `MapCamera.Update` `0x124F3F0`: the picture of the map ends this long before the round.
const OVERVIEW_END: f32 = 2.0;

#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub enum View {
    /// Out of the player's own head.
    #[default]
    Eyes,
    /// The whole map, while the round has not begun. `watch` is what comes next.
    Overview {
        watch: bool,
    },
    Dying(Death),
    Watching(Orbit),
    /// Flies through the map. The player's own look angles turn it.
    Flying {
        position: Vec3,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Death {
    body: Vec3,
    goal: Vec3,
    camera: Transform,
    left: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Orbit {
    /// Nobody yet, or the player has left.
    pub player: Option<PlayerId>,
    center: Vec3,
    /// Where the mouse has turned the camera, in degrees like [`FpsLook`].
    yaw: f32,
    pitch: f32,
    rotation: Quat,
    /// Metres behind the player.
    distance: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            player: None,
            center: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            rotation: Quat::IDENTITY,
            distance: ORBIT_DISTANCE,
        }
    }
}

impl View {
    pub(super) fn death(body: Vec3, camera: &Transform) -> Self {
        let back = -camera.forward().as_vec3();
        Self::Dying(Death {
            body,
            goal: camera.translation + Vec3::Y * DEATH_RISE + back * DEATH_RETREAT,
            camera: *camera,
            left: DEATH_SECONDS,
        })
    }

    /// This player has got a body. The picture of the map may still be on the screen.
    pub(super) fn spawned(&mut self) {
        if !matches!(self, Self::Overview { .. }) {
            *self = Self::Eyes;
        }
    }

    pub(super) fn start_watching(&mut self) {
        if let Self::Overview { watch } = self {
            *watch = true;
        } else {
            *self = Self::Watching(Orbit::default());
        }
    }

    /// The player has seen enough of the map.
    pub fn skip_overview(&mut self) {
        if let Self::Overview { watch } = *self {
            *self = Self::Eyes;
            if watch {
                self.start_watching();
            }
        }
    }

    /// The player whom the camera follows.
    pub fn watched(&self) -> Option<PlayerId> {
        match self {
            Self::Watching(orbit) => orbit.player,
            _ => None,
        }
    }
}

/// Whether the mouse belonged to the game when this frame began. The click that catches the
/// pointer is not an attack.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Pointer(pub bool);

pub(super) fn watch_pointer(
    cursors: Query<&CursorOptions>,
    settings: Res<FpsSettings>,
    mut pointer: ResMut<Pointer>,
) {
    let caught = cursors
        .iter()
        .all(|cursor| cursor.grab_mode != CursorGrabMode::None);
    pointer.0 = caught && !settings.ui_open;
}

/// The devices as the spectator's camera reads them.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct Controls<'w> {
    keys: Res<'w, ButtonInput<KeyCode>>,
    mouse: Res<'w, ButtonInput<MouseButton>>,
    motion: Res<'w, AccumulatedMouseMotion>,
    settings: Res<'w, FpsSettings>,
    pointer: Res<'w, Pointer>,
}

impl Controls<'_> {
    /// `SpectateToggleFreeCam` `0x1370450`: any key that would move a player.
    fn wants_to_fly(&self) -> bool {
        let keys = &self.settings.keys;
        self.pointer.0
            && [
                keys.forward,
                keys.backward,
                keys.left,
                keys.right,
                keys.jump,
            ]
            .iter()
            .any(|key| key.pressed(&self.keys, &self.mouse))
    }

    /// Next (`true`) or last (`false`) player.
    fn wants_somebody_else(&self) -> Option<bool> {
        let keys = &self.settings.keys;
        if !self.pointer.0 {
            None
        } else if keys.right_click.just_pressed(&self.keys, &self.mouse) {
            Some(true)
        } else {
            keys.left_click
                .just_pressed(&self.keys, &self.mouse)
                .then_some(false)
        }
    }

    /// Metres per second.
    fn flight(&self, rotation: Quat) -> Vec3 {
        let keys = &self.settings.keys;
        let held = |key: crate::settings::InputBind| key.pressed(&self.keys, &self.mouse);
        if !self.pointer.0 {
            return Vec3::ZERO;
        }
        // The first key of a pair wins.
        let either = |positive, negative| match (held(positive), held(negative)) {
            (true, _) => 1.0,
            (false, true) => -1.0,
            (false, false) => 0.0,
        };
        let ahead = rotation * Vec3::NEG_Z * either(keys.forward, keys.backward);
        let aside = rotation * Vec3::X * either(keys.right, keys.left) * FLIGHT_SIDE;
        let sprint = if held(keys.sprint) {
            FLIGHT_SPRINT
        } else {
            1.0
        };
        let up = Vec3::Y * either(keys.jump, keys.crouch);
        ((ahead + aside) * sprint + up) * FLIGHT_SPEED
    }
}

fn look_rotation(yaw: f32, pitch: f32) -> Quat {
    Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0)
}

/// Moves the camera on by one frame.
pub(super) fn steer(
    time: Res<Time>,
    controls: Controls,
    world: MapWorld,
    mut online: ResMut<Online>,
    mut view: ResMut<View>,
    bodies: Query<(&OtherPlayer, &Transform)>,
    mut looks: Query<&mut FpsLook>,
) {
    let seconds = time.delta_secs();
    let next = match &mut *view {
        View::Eyes => None,
        View::Overview { .. } => {
            if online.round().is_none_or(overview_is_over) {
                view.skip_overview();
            }
            None
        }
        View::Dying(death) => {
            death.advance(seconds);
            (death.left <= 0.0).then(|| View::Watching(Orbit::default()))
        }
        View::Watching(_) if controls.wants_to_fly() => {
            let camera = view.camera(&world.facts).unwrap_or_default();
            let (yaw, pitch, _) = camera.rotation.to_euler(EulerRot::YXZ);
            for mut look in &mut looks {
                look.yaw = yaw.to_degrees();
                look.pitch = pitch.to_degrees();
            }
            Some(View::Flying {
                position: camera.translation,
            })
        }
        View::Watching(orbit) => {
            orbit.choose(&mut online, &controls);
            if let Some((_, body)) = bodies.iter().find(|(id, _)| Some(id.0) == orbit.player) {
                orbit.center = body.translation;
            }
            if controls.pointer.0 {
                orbit.yaw -= controls.motion.delta.x * ORBIT_SENSITIVITY;
                orbit.pitch -= controls.motion.delta.y * ORBIT_SENSITIVITY;
            }
            orbit.advance(seconds, &world);
            None
        }
        View::Flying { position } => {
            let look = looks.iter().next();
            let rotation = look.map_or(Quat::IDENTITY, |look| look_rotation(look.yaw, look.pitch));
            *position += controls.flight(rotation) * seconds;
            controls
                .wants_somebody_else()
                .map(|_| View::Watching(Orbit::default()))
        }
    };
    if let Some(next) = next {
        *view = next;
    }
}

/// `IntroUI` and `MapCamera`: the picture ends shortly before the round, and there is none
/// where nobody waits for a round.
fn overview_is_over(round: &Round) -> bool {
    round.phase() != ModeState::Freeze
        || round
            .seconds_left()
            .is_none_or(|seconds| seconds <= OVERVIEW_END)
}

impl Death {
    /// `PlayerDeathCamera` `0x1372210`.
    fn advance(&mut self, seconds: f32) {
        let share = seconds.min(1.0);
        self.left -= seconds;
        self.camera.translation = self.camera.translation.lerp(self.goal, share);
        let towards = self.camera.looking_at(self.body, Vec3::Y).rotation;
        self.camera.rotation = self.camera.rotation.lerp(towards, share);
    }
}

impl Orbit {
    /// Follows the clicks, and finds somebody new when the watched player has left.
    fn choose(&mut self, online: &mut Online, controls: &Controls) {
        let Some(round) = online.round() else {
            return;
        };
        let present = self.player.filter(|&id| round.player(id).is_some());
        let (new, fresh) = match (present, controls.wants_somebody_else()) {
            (Some(current), Some(forward)) => (round.next_to_watch(Some(current), forward), false),
            (Some(current), None) => (Some(current), false),
            (None, _) => (round.next_to_watch(None, true), true),
        };
        if new == self.player {
            return;
        }
        if fresh {
            *self = Self {
                yaw: self.yaw,
                pitch: self.pitch,
                center: self.center,
                ..Self::default()
            };
        }
        self.player = new.or(self.player);
        if let Some(player) = new {
            online.act(|client, link| client.watch(link, player));
        }
    }

    fn advance(&mut self, seconds: f32, world: &MapWorld) {
        let share = (seconds * ORBIT_TURN_SPEED).min(1.0);
        let desired = look_rotation(self.yaw, self.pitch);
        self.rotation = self.rotation.lerp(desired, share);
        let back = self.rotation * Vec3::Z;
        let room = world
            .free_way(self.center, back, ORBIT_DISTANCE, ORBIT_THICKNESS)
            .map_or(ORBIT_DISTANCE, |way| {
                (way - ORBIT_MARGIN).clamp(0.0, ORBIT_DISTANCE)
            });
        let share = (seconds * ORBIT_ZOOM_SPEED).min(1.0);
        self.distance += (room - self.distance) * share;
    }

    fn camera(&self) -> Transform {
        let back = self.rotation * Vec3::Z * self.distance;
        Transform::from_translation(self.center + back).with_rotation(self.rotation)
    }
}

impl View {
    /// Where the camera is, unless the player sees with their own eyes.
    fn camera(&self, facts: &MapFacts) -> Option<Transform> {
        match self {
            Self::Eyes => None,
            Self::Overview { .. } => facts.overview.map(|overview| overview.transform()),
            Self::Dying(death) => Some(death.camera),
            // Until somebody can be watched, the camera stays where it is.
            Self::Watching(orbit) => orbit.player.map(|_| orbit.camera()),
            Self::Flying { position } => Some(Transform::from_translation(*position)),
        }
    }
}

pub(super) fn place_camera(
    view: Res<View>,
    facts: Res<MapFacts>,
    looks: Query<&FpsLook>,
    mut cameras: Query<&mut FpsCamera>,
) {
    let mut placed = view.camera(&facts);
    if let (View::Flying { .. }, Some(camera), Some(look)) =
        (&*view, &mut placed, looks.iter().next())
    {
        camera.rotation = look_rotation(look.yaw, look.pitch);
    }
    for mut camera in &mut cameras {
        camera.placed = placed;
    }
}

/// The lobby is over: the player's eyes are the camera again.
pub(super) fn release_camera(mut view: ResMut<View>, mut cameras: Query<&mut FpsCamera>) {
    *view = View::Eyes;
    for mut camera in &mut cameras {
        camera.placed = None;
    }
}
