//! What the rules of an online game know about the map that is in the world.

use super::level::{Bounce, Fence, OfStatue, PartKind, Parts};
use super::modes::platforms;
use super::others::OtherPlayer;
use crate::controller::{FpsController, Ladder, MAP_BIT, PlayerLayer, WHAT_IS_GROUND, Water};
use crate::net::convert::vector;
use crate::net::host::{MapObject, SpawnArea, World};
use crate::net::packet::PlayerId;
use avian3d::collision::collider::contact_query::intersection_test;
use avian3d::prelude::*;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use fastrand::Rng;
use serde::Deserialize;
use std::sync::LazyLock;

/// A player's body (`net::movement`): a cylinder around the position that is sent.
pub const BODY_RADIUS: f32 = 0.6;
pub const BODY_HALF_HEIGHT: f32 = 1.9;
/// `SpawnZoneManager.FindGroundedSpawnPosition` `0x170B100`.
const TRIES: usize = 100;
pub(super) const LONGEST_FALL: f32 = 9999.0;
/// `RedLightStatue.CanSeePlayer` casts a ball of this radius from the statue's head.
const STATUE_SIGHT: f32 = 0.05;

/// The `network` section of a map's `scene.json`, in Bevy's axes.
#[derive(Resource, Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MapFacts {
    pub spawn_zones: Vec<SpawnZone>,
    /// Where the teams of Dodgeball appear.
    pub sides: Vec<SpawnZone>,
    /// Players below this height die.
    pub kill_height: Option<f32>,
    pub objects: Vec<Thing>,
    /// Places that do something when a player is there.
    pub zones: Vec<Zone>,
    /// Colours of the four teams of Tile Drive.
    pub team_colors: Vec<[f32; 3]>,
    /// Boulders of the Race start here.
    pub boulders: Vec<Vec3>,
    /// The head of the statue in Red Light Green Light.
    pub statue: Option<Vec3>,
    /// The boss of Crab Fight.
    pub crab: Option<CrabFacts>,
    /// The cameras of all players shake all the time, because the map is on a train.
    pub shakes: bool,
    /// Particles rise here as long as this player holds the hill.
    pub score_sparks: Option<Vec3>,
    /// Shows the map before a round begins.
    pub overview: Option<Overview>,
    /// Clocks and score boards in the world.
    pub signs: Vec<Sign>,
}

/// The crab before the round.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CrabFacts {
    pub position: Vec3,
    pub rotation: Quat,
    /// The middle of the shock waves that it makes.
    pub ring: Vec3,
    /// Those that somebody can run into.
    pub bones: Vec<CrabBone>,
}

/// A box that moves with a bone of the crab. The place of the bone is relative to the crab,
/// that of the box to the bone.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CrabBone {
    pub name: String,
    pub position: Vec3,
    pub rotation: Quat,
    pub middle: Vec3,
    pub size: Vec3,
    pub bounce: Option<Bounce>,
}

impl CrabFacts {
    pub fn place(&self) -> Transform {
        Transform::from_translation(self.position).with_rotation(self.rotation)
    }
}

impl CrabBone {
    /// Where it is as long as nothing moves it.
    pub fn resting(&self) -> Transform {
        Transform::from_translation(self.position).with_rotation(self.rotation)
    }
}

/// A level rectangle from which the search for the ground looks down.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct SpawnZone {
    pub center: Vec3,
    /// Whole width along x and z.
    pub size: Vec2,
}

/// A trigger of the original.
#[derive(Debug, Clone, Deserialize)]
pub struct Zone {
    #[serde(flatten)]
    pub kind: ZoneKind,
    /// The part of the map that carries it. The shape is relative to this part.
    pub part: Option<usize>,
    pub shape: Volume,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ZoneKind {
    /// Goal, hill or finish line (`RedLightSafeZone`).
    Safe,
    /// A stepping stone (`GlassBreak`).
    Pane,
    /// `Tile` of Tile Drive. Its number is negative if the host has none for it.
    Tile { index: i32 },
    /// `BustlingButtonInteract`: the player has to look at it.
    StageButton { index: i32 },
    /// `StageForceField`: keeps everybody off the stage.
    Stage { push: Vec3 },
    /// `JumpPad`.
    JumpPad { push: f32 },
    /// `BouncePlayer` without a solid body.
    Bounce(Bounce),
    /// The surface of water or lava (`WaterSplash`).
    Splash { is_lava: bool },
}

/// An exact shape that players can reach into.
#[derive(Debug, Clone, Deserialize)]
#[serde(from = "VolumeData")]
pub struct Volume {
    collider: Collider,
    center: Vec3,
    rotation: Quat,
    /// No point of it is farther from the centre.
    reach: f32,
}

#[derive(Deserialize)]
#[serde(tag = "form", rename_all = "snake_case")]
enum VolumeData {
    Box {
        center: Vec3,
        rotation: Quat,
        size: Vec3,
    },
    Ball {
        center: Vec3,
        radius: f32,
    },
    Hull {
        points: Vec<Vec3>,
    },
}

impl From<VolumeData> for Volume {
    fn from(data: VolumeData) -> Self {
        match data {
            VolumeData::Box {
                center,
                rotation,
                size,
            } => Self::block(center, rotation.normalize(), size),
            VolumeData::Ball { center, radius } => Self::ball(center, radius),
            VolumeData::Hull { points } => Self::hull(&points),
        }
    }
}

/// Everybody's body for triggers.
static PLAYER: LazyLock<Collider> =
    LazyLock::new(|| Collider::cylinder(BODY_RADIUS, BODY_HALF_HEIGHT * 2.0));

impl Volume {
    pub fn block(center: Vec3, rotation: Quat, size: Vec3) -> Self {
        Self {
            collider: Collider::cuboid(size.x, size.y, size.z),
            center,
            rotation,
            reach: size.length() * 0.5,
        }
    }

    pub(super) fn ball(center: Vec3, radius: f32) -> Self {
        Self {
            collider: Collider::sphere(radius),
            center,
            rotation: Quat::IDENTITY,
            reach: radius,
        }
    }

    /// The convex shape around these points.
    fn hull(points: &[Vec3]) -> Self {
        let (min, max) = points
            .iter()
            .fold((Vec3::MAX, Vec3::MIN), |(min, max), &point| {
                (min.min(point), max.max(point))
            });
        let center = (min + max) * 0.5;
        let around: Vec<Vec3> = points.iter().map(|&point| point - center).collect();
        let size = max - min;
        match Collider::convex_hull(&around) {
            Some(collider) => Self {
                collider,
                center,
                rotation: Quat::IDENTITY,
                reach: size.length() * 0.5,
            },
            None => Self::block(center, Quat::IDENTITY, size),
        }
    }

    /// Whether a player at this place reaches into it. `carrier` is the pose of the part
    /// that it belongs to.
    pub fn touches_player(&self, carrier: &Transform, player: Vec3) -> bool {
        let center = carrier.transform_point(self.center);
        let farthest = self.reach + BODY_HALF_HEIGHT + BODY_RADIUS;
        if center.distance_squared(player) > farthest * farthest {
            return false;
        }
        let rotation = carrier.rotation * self.rotation;
        intersection_test(
            &self.collider,
            center,
            rotation,
            &PLAYER,
            player,
            Quat::IDENTITY,
        )
        .unwrap_or(false)
    }

    /// Whether a ball meets it on its way.
    pub(super) fn meets_ball(&self, carrier: &Transform, path: Path) -> bool {
        let center = carrier.transform_point(self.center);
        let to_center = center - path.from;
        let way = path.direction * to_center.dot(*path.direction).clamp(0.0, path.length);
        if to_center.distance(way) > self.reach + path.thickness {
            return false;
        }
        let end = path.direction * path.length;
        let around = Collider::capsule_endpoints(path.thickness, Vec3::ZERO, end);
        intersection_test(
            &self.collider,
            center,
            carrier.rotation * self.rotation,
            &around,
            path.from,
            Quat::IDENTITY,
        )
        .unwrap_or(false)
    }

    /// A body of this shape.
    pub fn solid(&self) -> Collider {
        Collider::compound(vec![(self.center, self.rotation, self.collider.clone())])
    }

    pub fn middle(&self, carrier: &Transform) -> Vec3 {
        carrier.transform_point(self.center)
    }

    /// How far a ray flies until it meets the shape.
    pub fn meets_ray(&self, carrier: &Transform, from: Vec3, to: Dir3, length: f32) -> Option<f32> {
        let center = carrier.transform_point(self.center);
        let rotation = carrier.rotation * self.rotation;
        self.collider
            .cast_ray(center, rotation, from, to.as_vec3(), length, true)
            .map(|(distance, _)| distance)
    }
}

/// An object with a number that every player's computer knows.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Thing {
    pub id: i32,
    pub kind: ThingKind,
    pub position: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThingKind {
    ReadyButton,
    SnowPile,
    Stone,
    /// Lies there but must not be used (the pizza of Slippery Slope).
    Other,
}

/// The camera that shows the map before a round (`MapCamera`).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Overview {
    pub position: Vec3,
    pub rotation: Quat,
    /// Degrees from the lower to the upper edge of the picture.
    pub field_of_view: f32,
    #[serde(default)]
    pub orbit: Option<OverviewOrbit>,
    #[serde(default)]
    pub approach: Option<OverviewApproach>,
}

/// `RotateAround`: the camera circles around a point and looks at it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct OverviewOrbit {
    pub center: Vec3,
    /// Degrees per second around the axis that points up.
    pub speed: f32,
}

/// `CameraMove`: the camera glides towards a point, slower and slower.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct OverviewApproach {
    pub target: Vec3,
    /// Share of the remaining way per second.
    pub speed: f32,
    /// It turns to the target.
    pub look: bool,
}

impl Overview {
    pub fn start(&self) -> Transform {
        Transform::from_translation(self.position).with_rotation(self.rotation)
    }

    /// Moves the camera on by one frame.
    pub fn advance(&self, camera: &mut Transform, seconds: f32) {
        if let Some(orbit) = self.orbit {
            let turn = Quat::from_rotation_y((orbit.speed * seconds).to_radians());
            camera.translation = orbit.center + turn * (camera.translation - orbit.center);
            camera.look_at(orbit.center, Vec3::Y);
        }
        if let Some(approach) = self.approach {
            let share = (seconds * approach.speed).clamp(0.0, 1.0);
            camera.translation = camera.translation.lerp(approach.target, share);
            if approach.look {
                camera.look_at(approach.target, Vec3::Y);
            }
        }
    }
}

/// A text in the world that the game writes anew all the time, or a coloured surface.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Sign {
    pub kind: SignKind,
    pub center: Vec3,
    /// Its x axis runs along the line, y points up and z towards the reader.
    pub rotation: Quat,
    pub size: Vec2,
    /// Height of a line in metres.
    pub font_size: f32,
    /// The edge of the rectangle that the text keeps to, in shares of its size and seen from
    /// the middle: (-0.5, 0.5) is the corner at the top left.
    pub anchor: Vec2,
    /// Additional room between letters and between lines, in font sizes.
    pub spacing: Vec2,
    pub color: [f32; 4],
    /// What it says in the file.
    pub text: String,
    /// It belongs to a part of the map that only some modes have.
    pub part: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignKind {
    /// `GameModeTimer`.
    RoundTime,
    FreezeTime,
    /// `HatScoreboard` and `KingScoreboard`.
    HatScores,
    KingScores,
    /// `ButtonTimer`. The colour is in front of the texts and says what the button did.
    TurnTime,
    TurnNow,
    TurnNext,
    TurnColor,
    /// `WaitingCountdown`.
    Countdown,
}

type AnyPlayer = Or<(With<PlayerLayer>, With<FpsController>)>;

/// The map as the host's rules see it. They count in the packets' axes.
#[derive(SystemParam)]
pub struct MapWorld<'w, 's> {
    pub facts: Res<'w, MapFacts>,
    parts: Res<'w, Parts>,
    spatial: SpatialQuery<'w, 's>,
    not_ground: Query<'w, 's, (), NotGround>,
    players: Query<'w, 's, Option<&'static OtherPlayer>, AnyPlayer>,
    statue: Query<'w, 's, (), With<OfStatue>>,
    layers: Query<'w, 's, &'static CollisionLayers>,
}

/// The way of a bullet, or of a ball if it has a thickness.
#[derive(Debug, Clone, Copy)]
pub struct Path {
    pub from: Vec3,
    pub direction: Dir3,
    pub length: f32,
    /// Radius of the ball.
    pub thickness: f32,
    /// Something that really flies there also meets what it touches at the start. Unity's
    /// casts overlook that.
    pub is_body: bool,
}

/// What a [`Path`] has met.
#[derive(Debug, Clone, Copy)]
pub struct Contact {
    pub entity: Entity,
    /// How far the middle of the ball came.
    pub distance: f32,
    /// Points out of what was hit.
    pub normal: Vec3,
}

/// Players, water, ladders and the fence of Dodgeball do not carry or stop anything.
type NotGround = Or<(
    With<PlayerLayer>,
    With<FpsController>,
    With<Water>,
    With<Ladder>,
    With<Fence>,
    With<Sensor>,
)>;

impl MapWorld<'_, '_> {
    /// The ground straight below, in Bevy's axes (`RaycastExtensions` `0xCC9EE0`).
    pub fn ground_below(&self, from: Vec3) -> Option<Vec3> {
        let filter = SpatialQueryFilter::from_mask(MAP_BIT);
        let hit = self.spatial.cast_ray_predicate(
            from,
            Dir3::NEG_Y,
            LONGEST_FALL,
            true,
            &filter,
            &|entity| !self.not_ground.contains(entity),
        )?;
        Some(from - Vec3::Y * hit.distance)
    }

    /// The first wall, floor or loose object that something of the path's thickness meets.
    pub fn obstacle(&self, path: Path) -> Option<Contact> {
        self.first(path, &|entity| !self.not_ground.contains(entity))
    }

    /// The first thing on the way that a loose object collides with: what [`Self::obstacle`]
    /// finds, or a player.
    pub fn stop(&self, path: Path) -> Option<Contact> {
        self.first(path, &|entity| self.is_solid(entity))
    }

    /// The first wall or floor on the way. The crab and what is left of dead players carry
    /// others, but they are not the map.
    pub fn ground(&self, path: Path) -> Option<Contact> {
        self.first(path, &|entity| self.is_ground(entity))
    }

    /// Whether this is what [`Self::ground`] looks for (Unity's layer "Ground").
    pub fn is_ground(&self, entity: Entity) -> bool {
        let layers = self.layers.get(entity);
        !self.not_ground.contains(entity)
            && layers.is_ok_and(|layers| layers.memberships.has_all(MAP_BIT))
    }

    fn is_solid(&self, entity: Entity) -> bool {
        !self.not_ground.contains(entity) || self.players.contains(entity)
    }

    /// The first of the wanted bodies on the way.
    pub fn first(&self, path: Path, wanted: &dyn Fn(Entity) -> bool) -> Option<Contact> {
        let filter = SpatialQueryFilter::from_mask(WHAT_IS_GROUND);
        let ball = (path.thickness > 0.0).then(|| Collider::sphere(path.thickness));
        // (Avian's `ignore_origin_penetration` still reports what the ball moves towards.)
        let touched = match &ball {
            _ if path.is_body => Vec::new(),
            Some(ball) => {
                self.spatial
                    .shape_intersections(ball, path.from, Quat::IDENTITY, &filter)
            }
            None => self.spatial.point_intersections(path.from, &filter),
        };
        let wanted = |entity| wanted(entity) && !touched.contains(&entity);
        let Some(ball) = ball else {
            let hit = self.spatial.cast_ray_predicate(
                path.from,
                path.direction,
                path.length,
                true,
                &filter,
                &wanted,
            )?;
            return Some(Contact {
                entity: hit.entity,
                distance: hit.distance,
                normal: hit.normal,
            });
        };
        let hit = self.spatial.cast_shape_predicate(
            &ball,
            path.from,
            Quat::IDENTITY,
            path.direction,
            &ShapeCastConfig::from_max_distance(path.length),
            &filter,
            &wanted,
        )?;
        Some(Contact {
            entity: hit.entity,
            distance: hit.distance,
            normal: hit.normal1,
        })
    }

    /// Whether a ball at the soles of a player touches the ground, a loose object or somebody
    /// else.
    pub fn carries(&self, player: Entity, soles: Vec3, radius: f32) -> bool {
        let mut is_carried = false;
        self.spatial.shape_intersections_callback(
            &Collider::sphere(radius),
            soles,
            Quat::IDENTITY,
            &SpatialQueryFilter::from_mask(WHAT_IS_GROUND),
            |entity| {
                is_carried = entity != player && self.is_solid(entity);
                !is_carried
            },
        );
        is_carried
    }

    fn somewhere_in(&self, zone: &SpawnZone, random: &mut Rng) -> Option<Vec3> {
        let mut part = || random.f32() - 0.5;
        let offset = Vec3::new(part() * zone.size.x, 0.0, part() * zone.size.y);
        self.ground_below(zone.center + offset)
    }

    /// The zones that count in this mode, with the pose of the part that carries them.
    /// (Zones on moving parts have rules of their own.)
    fn zones(&self) -> impl Iterator<Item = (&Zone, Transform)> {
        self.facts.zones.iter().filter_map(|zone| {
            let Some(part) = zone.part else {
                return Some((zone, Transform::IDENTITY));
            };
            let pose = self.parts.pose(part)?;
            self.parts.in_mode(part).then_some((zone, pose))
        })
    }

    /// The tiles of Tile Drive that a player here touches.
    pub fn tiles_at(&self, place: Vec3) -> impl Iterator<Item = i32> {
        self.zones()
            .filter_map(move |(zone, pose)| match zone.kind {
                ZoneKind::Tile { index } => {
                    zone.shape.touches_player(&pose, place).then_some(index)
                }
                _ => None,
            })
    }
}

impl World for MapWorld<'_, '_> {
    fn ground(&mut self, area: SpawnArea, random: &mut Rng) -> Option<Vec3> {
        if let SpawnArea::Platform(index) = area
            && let Some(top) = platforms::top(&self.parts, index)
        {
            return Some(vector(top));
        }
        let zones: &[SpawnZone] = &self.facts.spawn_zones;
        let zone = match area {
            SpawnArea::Side(side) => self.facts.sides.get(side),
            _ => None,
        };
        let zone = match zone {
            Some(zone) => zone,
            None => zones.get(random.usize(..zones.len().max(1)))?,
        };
        (0..TRIES)
            .find_map(|_| self.somewhere_in(zone, random))
            .map(vector)
    }

    fn objects(&self) -> Vec<(i32, MapObject)> {
        let stone = |thing: &Thing| {
            let mut parts = self.parts.iter();
            parts.find_map(|(_, part)| match part.kind {
                PartKind::Pane { id, index } if id == Some(thing.id) => index,
                _ => None,
            })
        };
        let object = |thing: &Thing| match thing.kind {
            ThingKind::ReadyButton => MapObject::ReadyButton,
            ThingKind::SnowPile => MapObject::SnowPile(vector(thing.position)),
            ThingKind::Stone => stone(thing).map_or(MapObject::Other, MapObject::Stone),
            ThingKind::Other => MapObject::Other,
        };
        self.facts
            .objects
            .iter()
            .map(|thing| (thing.id, object(thing)))
            .collect()
    }

    fn kill_height(&self) -> Option<f32> {
        self.facts.kill_height
    }

    fn is_safe(&self, player: Vec3) -> bool {
        let at = vector(player);
        self.zones()
            .any(|(zone, pose)| zone.kind == ZoneKind::Safe && zone.shape.touches_player(&pose, at))
    }

    fn statue_sees(&self, player: PlayerId, at: Vec3) -> bool {
        let Some(head) = self.facts.statue else {
            return true;
        };
        let way = vector(at) - head;
        let Ok((direction, length)) = Dir3::new_and_length(way) else {
            return true;
        };
        let sight = Path {
            from: head,
            direction,
            length: length - BODY_RADIUS,
            thickness: STATUE_SIGHT,
            is_body: false,
        };
        // The body that is no `OtherPlayer` is the one of this computer's own player.
        let is_own = !self.players.iter().flatten().any(|other| other.0 == player);
        let in_the_way = |entity| match self.players.get(entity) {
            Ok(Some(other)) => other.0 != player,
            Ok(None) => !is_own,
            Err(_) => !self.not_ground.contains(entity) && !self.statue.contains(entity),
        };
        self.first(sight, &in_the_way).is_none()
    }

    fn tiles(&self, player: Vec3) -> Vec<i32> {
        // The one without a number passes for the first (`ServerUpdateTile` `0x1364260`).
        let tiles = self.tiles_at(vector(player));
        tiles.map(|tile| tile.max(0)).collect()
    }

    fn below(&self, position: Vec3) -> Vec3 {
        self.ground_below(vector(position)).map_or(position, vector)
    }
}
