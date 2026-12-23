//! The bodies of a map: solid ground, and parts that move, break or belong to one mode. The
//! importer (`importers/import_map.py`) has written them into `scene.json` and
//! `colliders.bin`; whoever draws the map hangs its meshes on every new [`Piece`].

use super::Online;
use super::doors::{DOORS, Door};
use super::map::{LONGEST_FALL, MapFacts};
use crate::controller::{Ladder, Surface, Water, build_solid_trimesh};
use crate::net::tables::{ModeKind, net_mode};
use avian3d::prelude::*;
use bevy::prelude::*;
use serde::Deserialize;
use std::f32::consts::FRAC_PI_2;

/// What `scene.json` says about the bodies of a map.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Level {
    colliders: Vec<ShapeData>,
    parts: Vec<Part>,
    network: MapFacts,
}

/// A group of objects that moves, breaks or appears as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Part {
    /// Its place at the start.
    pub position: Vec3,
    pub rotation: Quat,
    #[serde(flatten)]
    pub kind: PartKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PartKind {
    /// `MovingObject`: there and back.
    Slide {
        offset: Vec3,
        speed: f32,
        phase: f32,
    },
    /// `RotationObject`. The axis keeps Unity's directions.
    Turn {
        axis: Vec3,
        speed: f32,
        phase: f32,
    },
    /// `RisingLava` of the Race.
    RisingLava {
        height: f32,
        seconds: f32,
    },
    /// `MoveLava` of Lanky Lava: seconds down, up and in between.
    PulsingLava {
        height: f32,
        low: f32,
        high: f32,
        #[serde(rename = "move")]
        moving: f32,
    },
    /// A stepping stone. It has no object number if nobody can break it.
    Pane {
        id: Option<i32>,
        index: Option<i32>,
    },
    /// The visible half of a tile of Tile Drive.
    Tile {
        index: i32,
        inward: Vec3,
    },
    StageButton {
        index: i32,
    },
    /// A snow pile or the ready button, with the number that all computers know.
    Object {
        id: i32,
    },
    /// A wall of light, red while the stage is closed.
    ForceField,
    /// The body that keeps everybody off the stage.
    Stage,
    /// The platform of The Floor Is Lava that every map has.
    StartPlatform,
    /// A platform that is built later; the first ring is this far from the middle.
    Platform {
        distance: f32,
    },
    /// Only there in one mode.
    OnlyIn {
        mode: i32,
    },
    /// There in all modes but one.
    NotIn {
        mode: i32,
    },
    /// `RedLightStatue`.
    Statue,
    /// `BlockDropBlock`.
    FallingBlock,
    /// One cell of the slab of Death From Above.
    Slab,
    /// `BoulderController`: rolls down the Race.
    Boulder,
    /// Hangs on a `HingeJoint` and lets everybody through.
    Door(Door),
}

impl PartKind {
    /// Parts that are built during a round, as often as the mode needs them.
    fn is_built_later(self) -> bool {
        matches!(
            self,
            Self::Platform { .. } | Self::FallingBlock | Self::Slab | Self::Boulder
        )
    }

    /// Whether its body changes its place.
    fn moves(self) -> bool {
        !matches!(self, Self::Pane { .. } | Self::Stage) && !self.is_for_modes()
    }

    /// Whether the mode decides if it is there.
    fn is_for_modes(self) -> bool {
        matches!(self, Self::OnlyIn { .. } | Self::NotIn { .. })
    }
}

impl Part {
    pub fn pose(&self) -> Transform {
        Transform::from_translation(self.position).with_rotation(self.rotation)
    }
}

/// `BouncePlayer`: throws back whoever touches it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Bounce {
    /// Seconds until it can throw again.
    pub rest: f32,
    /// Speed in the direction that `middle` and `direction` describe.
    pub push: f32,
    /// Speed upwards.
    pub lift: f32,
    pub damage: i32,
    /// For triggers.
    pub direction: Vec3,
    /// Away from this place, relative to the part.
    pub middle: Option<Vec3>,
    /// The fall of the player ends before.
    pub stops_fall: bool,
}

/// `ScrollingGroundCollider`: the ground below the train kills.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Deadly;

/// The fence in the middle of the Dodgeball maps: only players run against it.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Fence;

/// The number of the material that whoever hits this breaks pieces out of.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct MadeOf(pub usize);

#[derive(Debug, Clone, Deserialize)]
struct ShapeData {
    #[serde(flatten)]
    form: Form,
    kind: Matter,
    #[serde(default)]
    sensor: bool,
    #[serde(default)]
    part: Option<usize>,
    #[serde(default)]
    bounce: Option<Bounce>,
    #[serde(default)]
    deadly: bool,
    #[serde(default)]
    fence: bool,
    #[serde(default)]
    look: Option<MadeOf>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
enum Form {
    Box {
        pos: Vec3,
        rot: Quat,
        size: Vec3,
    },
    Sphere {
        pos: Vec3,
        radius: f32,
    },
    Capsule {
        pos: Vec3,
        rot: Quat,
        radius: f32,
        length: f32,
        /// Axis of the long side.
        dir: u32,
    },
    /// Corners of triangles in `colliders.bin`.
    Mesh {
        offset: usize,
        count: usize,
    },
    /// The convex shape around some points, which are relative to its place.
    Hull {
        pos: Vec3,
        rot: Quat,
        points: Vec<Vec3>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Matter {
    Solid,
    Ice,
    LightIce,
    Water,
    Ladder,
}

impl Form {
    fn build(self, points: &[Vec3]) -> Option<(Collider, Transform)> {
        const THINNEST: f32 = 0.01;
        let turned = |place, rotation: Quat| {
            Transform::from_translation(place).with_rotation(rotation.normalize())
        };
        Some(match self {
            Self::Box { pos, rot, size } => {
                let size = size.max(Vec3::splat(THINNEST));
                (Collider::cuboid(size.x, size.y, size.z), turned(pos, rot))
            }
            Self::Sphere { pos, radius } => (
                Collider::sphere(radius.max(THINNEST * 2.0)),
                Transform::from_translation(pos),
            ),
            Self::Capsule {
                pos,
                rot,
                radius,
                length,
                dir,
            } => {
                // Avian's capsules stand upright.
                let lie = match dir {
                    0 => Quat::from_rotation_z(FRAC_PI_2),
                    2 => Quat::from_rotation_x(FRAC_PI_2),
                    _ => Quat::IDENTITY,
                };
                let collider = Collider::capsule(radius.max(THINNEST * 5.0), length.max(THINNEST));
                (collider, turned(pos, rot.normalize() * lie))
            }
            Self::Mesh { offset, count } => {
                let corners = points.get(offset..offset + count)?.to_vec();
                let triangles = (0..count as u32 / 3)
                    .map(|triangle| [triangle * 3, triangle * 3 + 1, triangle * 3 + 2])
                    .collect();
                (
                    build_solid_trimesh(corners, triangles)?,
                    Transform::IDENTITY,
                )
            }
            Self::Hull { pos, rot, points } => (Collider::convex_hull(&points)?, turned(pos, rot)),
        })
    }
}

/// A collider with everything that somebody who touches it feels.
#[derive(Debug, Clone)]
pub struct Shape {
    collider: Collider,
    place: Transform,
    matter: Matter,
    is_sensor: bool,
    bounce: Option<Bounce>,
    is_deadly: bool,
    is_fence: bool,
    look: Option<MadeOf>,
}

impl Shape {
    /// The weight of one kilogram for each cubic metre, seen from the part.
    pub(super) fn mass_properties(&self) -> MassProperties3d {
        let place = Isometry3d::new(self.place.translation, self.place.rotation);
        self.collider.mass_properties(1.0).transformed_by(place)
    }

    /// Whether somebody can stand on it.
    fn is_ground(&self) -> bool {
        let is_solid = !matches!(self.matter, Matter::Water | Matter::Ladder);
        is_solid && !self.is_sensor && !self.is_fence
    }

    fn put_on(&self, entity: &mut EntityCommands) {
        entity.insert((self.collider.clone(), self.place, Friction::ZERO));
        if self.is_sensor {
            entity.insert(Sensor);
        }
        match self.matter {
            Matter::Solid => {}
            Matter::Ice => {
                entity.insert(Surface::Ice);
            }
            Matter::LightIce => {
                entity.insert(Surface::IceButNotThatIcy);
            }
            Matter::Water => {
                entity.insert(Water);
            }
            Matter::Ladder => {
                entity.insert(Ladder);
            }
        }
        if let Some(bounce) = self.bounce {
            entity.insert(bounce);
        }
        if self.is_deadly {
            entity.insert(Deadly);
        }
        if self.is_fence {
            entity.insert(Fence);
        }
        if let Some(look) = self.look {
            entity.insert(look);
        }
    }
}

/// Everything that belongs to the map in the world and goes away with it.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OfMap;

/// The part of the map that an entity shows. Copies of one part have the same number.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[require(OfMap, Transform, Visibility)]
pub struct Piece(pub usize);

/// The statue sees through itself.
#[derive(Component, Debug, Clone, Copy, Default)]
pub(super) struct OfStatue;

/// A piece that is not there at the moment: nobody can see, touch or feel it.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Away;

/// The parts of the map in the world.
#[derive(Resource, Debug, Default)]
pub struct Parts {
    parts: Vec<Part>,
    /// The colliders of every part.
    shapes: Vec<Vec<Shape>>,
    /// The entity of every part that the map has from the start.
    entities: Vec<Option<Entity>>,
    /// The mode that is played, once it is known.
    mode: Option<ModeKind>,
}

/// A map whose colliders are ready to be put into the world.
#[derive(Debug, Clone)]
pub struct BuiltLevel {
    parts: Vec<Part>,
    network: MapFacts,
    /// The colliders that stay where they are.
    ground: Vec<Shape>,
    of_parts: Vec<Vec<Shape>>,
}

impl Level {
    pub fn read(scene: &str) -> serde_json::Result<Self> {
        serde_json::from_str(scene)
    }

    /// For a map whose solid ground somebody else builds.
    pub fn without_ground(mut self) -> Self {
        self.colliders.retain(|collider| collider.part.is_some());
        self
    }

    /// Builds the colliders. That takes a while for large maps, but nothing of the world.
    pub fn build(self, points: &[Vec3]) -> BuiltLevel {
        let mut ground = Vec::new();
        let mut of_parts = vec![Vec::new(); self.parts.len()];
        for data in self.colliders {
            let Some((collider, place)) = data.form.build(points) else {
                continue;
            };
            let shape = Shape {
                collider,
                place,
                matter: data.kind,
                is_sensor: data.sensor,
                bounce: data.bounce,
                is_deadly: data.deadly,
                is_fence: data.fence,
                look: data.look,
            };
            match data.part {
                Some(part) => {
                    if let Some(shapes) = of_parts.get_mut(part) {
                        shapes.push(shape);
                    }
                }
                None => ground.push(shape),
            }
        }
        BuiltLevel {
            parts: self.parts,
            network: self.network,
            ground,
            of_parts,
        }
    }
}

impl BuiltLevel {
    /// The ground straight below, for somebody who has no world: that of the map and of the
    /// parts that every mode has, where they are at the start.
    pub fn ground_below(&self, from: Vec3) -> Option<Vec3> {
        let is_there = |kind: PartKind| {
            !kind.is_built_later() && !kind.is_for_modes() && !matches!(kind, PartKind::Pane { .. })
        };
        let parts = self.parts.iter().zip(&self.of_parts);
        let parts = parts.filter(|(part, _)| is_there(part.kind));
        let of_parts = parts.flat_map(|(part, shapes)| {
            let places = shapes.iter().map(|shape| part.pose() * shape.place);
            shapes.iter().zip(places)
        });
        let ground = self.ground.iter().map(|shape| (shape, shape.place));
        let shapes = ground
            .chain(of_parts)
            .filter(|(shape, _)| shape.is_ground());
        let distances = shapes.filter_map(|(shape, place)| {
            let (position, rotation) = (place.translation, place.rotation);
            let hit =
                shape
                    .collider
                    .cast_ray(position, rotation, from, Vec3::NEG_Y, LONGEST_FALL, true);
            hit.map(|(distance, _)| distance)
        });
        let distance = distances.min_by(f32::total_cmp)?;
        Some(from - Vec3::Y * distance)
    }

    /// Puts the map into the world, together with [`Parts`] and [`MapFacts`].
    pub fn spawn(self, commands: &mut Commands) {
        for shape in &self.ground {
            let mut entity = commands.spawn((OfMap, RigidBody::Static));
            shape.put_on(&mut entity);
        }
        let mut parts = Parts {
            parts: self.parts,
            shapes: self.of_parts,
            entities: Vec::new(),
            mode: None,
        };
        parts.entities = (0..parts.parts.len())
            .map(|index| {
                let part = parts.parts[index];
                (!part.kind.is_built_later()).then(|| parts.spawn(commands, index, part.pose()))
            })
            .collect();
        commands.insert_resource(parts);
        commands.insert_resource(self.network);
    }
}

impl Parts {
    pub fn kind(&self, part: usize) -> Option<PartKind> {
        self.parts.get(part).map(|part| part.kind)
    }

    /// Where a part was at the start.
    pub fn pose(&self, part: usize) -> Option<Transform> {
        self.parts.get(part).map(Part::pose)
    }

    pub fn entity(&self, part: usize) -> Option<Entity> {
        self.entities.get(part).copied().flatten()
    }

    pub fn iter(&self) -> impl Iterator<Item = (usize, &Part)> {
        self.parts.iter().enumerate()
    }

    /// The first part of a kind.
    pub fn find(&self, wanted: impl Fn(PartKind) -> bool) -> Option<usize> {
        self.parts.iter().position(|part| wanted(part.kind))
    }

    /// Whether the mode that is played has this part.
    pub fn in_mode(&self, part: usize) -> bool {
        let is_played =
            |mode| self.mode.is_some() && self.mode == net_mode(mode).map(|mode| mode.kind);
        match self.kind(part) {
            Some(PartKind::OnlyIn { mode }) => is_played(mode),
            Some(PartKind::NotIn { mode }) => !is_played(mode),
            kind => kind.is_some(),
        }
    }

    /// The highest point of a part's colliders above its position, in this direction.
    pub fn top(&self, part: usize, rotation: Quat) -> f32 {
        let shapes = self.shapes.get(part).into_iter().flatten();
        shapes
            .map(|shape| {
                let place = Transform::from_rotation(rotation) * shape.place;
                shape
                    .collider
                    .aabb(place.translation, place.rotation, 0.0)
                    .max
                    .y
            })
            .fold(0.0, f32::max)
    }

    /// Another copy of a part.
    pub fn spawn(&self, commands: &mut Commands, part: usize, pose: Transform) -> Entity {
        let mut entity = commands.spawn((Piece(part), pose));
        let Some(kind) = self.kind(part) else {
            return entity.id();
        };
        let shapes = &self.shapes[part];
        if shapes.is_empty() {
            return entity.id();
        }
        if let PartKind::Door(door) = kind {
            entity.insert(door.hang(pose.rotation, shapes));
        } else if kind.moves() {
            // It turns around its own origin, not around the middle of its colliders.
            entity.insert((
                RigidBody::Kinematic,
                CenterOfMass(Vec3::ZERO),
                NoAutoCenterOfMass,
                TransformInterpolation,
            ));
        } else {
            entity.insert(RigidBody::Static);
        }
        entity.with_children(|children| {
            for shape in shapes {
                let mut child = children.spawn_empty();
                shape.put_on(&mut child);
                // Players fall through the stones until the host has named the solid ones.
                if matches!(kind, PartKind::Pane { .. }) {
                    child.insert(ColliderDisabled);
                }
                if kind == PartKind::Statue {
                    child.insert(OfStatue);
                }
                if matches!(kind, PartKind::Door(_)) {
                    child.insert(DOORS);
                }
            }
        });
        entity.id()
    }
}

/// Switches the colliders of a piece on or off. A second `ColliderDisabled` in the place of the
/// first would switch one on again: Avian 0.8 takes that for the end of the first.
pub(super) fn set_solid(
    commands: &mut Commands,
    children: &Children,
    colliders: &Query<(), With<Collider>>,
    solid: bool,
) {
    for child in children.iter().filter(|&child| colliders.contains(child)) {
        let mut child = commands.entity(child);
        if solid {
            child.try_remove::<ColliderDisabled>();
        } else {
            child.try_insert_if_new(ColliderDisabled);
        }
    }
}

pub(super) fn hide_piece(
    added: On<Add<Away>>,
    mut commands: Commands,
    mut pieces: Query<(&mut Visibility, Option<&Children>)>,
    colliders: Query<(), With<Collider>>,
) {
    if let Ok((mut visibility, children)) = pieces.get_mut(added.entity) {
        *visibility = Visibility::Hidden;
        if let Some(children) = children {
            set_solid(&mut commands, children, &colliders, false);
        }
    }
}

pub(super) fn show_piece(
    removed: On<Remove<Away>>,
    mut commands: Commands,
    mut pieces: Query<(&mut Visibility, Option<&Children>)>,
    colliders: Query<(), With<Collider>>,
) {
    if let Ok((mut visibility, children)) = pieces.get_mut(removed.entity) {
        *visibility = Visibility::Inherited;
        if let Some(children) = children {
            set_solid(&mut commands, children, &colliders, true);
        }
    }
}

/// The mode that a map looks like while nobody plays there. Without this resource it is a waiting
/// room.
#[derive(Resource)]
pub struct ModeAlone(pub ModeKind);

/// Shows what belongs to the mode that is played (`OnlyShowForGamemode.Awake` `0x13A7A20`,
/// `Dorm.Start` `0x11BEED0`).
pub(super) fn show_mode_parts(
    mut commands: Commands,
    online: Option<Res<Online>>,
    alone: Option<Res<ModeAlone>>,
    mut parts: ResMut<Parts>,
) {
    let mode = match online.as_deref() {
        Some(online) => online.round().map(|round| round.mode.kind),
        None => Some(alone.map_or(ModeKind::Waiting, |mode| mode.0)),
    };
    if mode.is_none() || parts.mode == mode {
        return;
    }
    // The map itself is still the same.
    parts.bypass_change_detection().mode = mode;
    for (index, _) in parts.iter().filter(|(_, part)| part.kind.is_for_modes()) {
        let Some(entity) = parts.entity(index) else {
            continue;
        };
        if parts.in_mode(index) {
            commands.entity(entity).try_remove::<Away>();
        } else {
            commands.entity(entity).try_insert(Away);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_alone_looks_like_a_waiting_room_or_the_wanted_mode() {
        let scene = r#"{"colliders": [], "parts": [
            {"kind": "only_in", "mode": 2, "position": [0, 0, 0], "rotation": [0, 0, 0, 1]},
            {"kind": "not_in", "mode": 2, "position": [0, 0, 0], "rotation": [0, 0, 0, 1]}
        ]}"#;
        let level = Level::read(scene).expect("a readable map").build(&[]);
        let mut world = World::new();
        level.spawn(&mut world.commands());
        world.flush();
        let mut is_away = || {
            let _ = world.run_system_cached(show_mode_parts);
            let parts = world.resource::<Parts>();
            let pieces = [0, 1].map(|part| parts.entity(part).expect("a piece"));
            let away = pieces.map(|piece| world.entity(piece).contains::<Away>());
            world.insert_resource(ModeAlone(ModeKind::KingOfTheHill));
            away
        };
        assert_eq!(is_away(), [true, false]);
        assert_eq!(is_away(), [false, true]);
    }

    #[test]
    fn somebody_without_a_world_finds_the_ground() {
        let scene = r#"{
            "colliders": [
                {"shape": "box", "kind": "solid",
                 "pos": [0, -0.5, 0], "rot": [0, 0, 0, 1], "size": [20, 1, 20]},
                {"shape": "box", "kind": "water",
                 "pos": [0, 1, 0], "rot": [0, 0, 0, 1], "size": [20, 1, 20]},
                {"shape": "box", "kind": "solid", "fence": true,
                 "pos": [0, 2, 0], "rot": [0, 0, 0, 1], "size": [20, 1, 1]},
                {"shape": "box", "kind": "solid", "part": 0,
                 "pos": [0, 0, 0], "rot": [0, 0, 0, 1], "size": [2, 1, 2]},
                {"shape": "box", "kind": "solid", "part": 1,
                 "pos": [0, 0, 0], "rot": [0, 0, 0, 1], "size": [2, 1, 2]}
            ],
            "parts": [
                {"kind": "object", "id": 1, "position": [5, 0.5, 0], "rotation": [0, 0, 0, 1]},
                {"kind": "only_in", "mode": 2, "position": [-5, 0.5, 0], "rotation": [0, 0, 0, 1]}
            ]
        }"#;
        let level = Level::read(scene).expect("a readable map").build(&[]);
        let ground = |x| level.ground_below(Vec3::new(x, 5.0, 0.0));
        // Through the fence and the water.
        assert!(ground(0.0).is_some_and(|ground| ground.distance(Vec3::ZERO) < 1e-3));
        assert!(ground(5.0).is_some_and(|ground| (ground.y - 1.0).abs() < 1e-3));
        assert!(ground(-5.0).is_some_and(|ground| ground.y.abs() < 1e-3));
        assert_eq!(ground(30.0), None);
    }
}
