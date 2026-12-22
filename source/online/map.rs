//! What the rules of an online game know about the map that is in the world.

use crate::controller::{FpsController, Ladder, PlayerLayer, Water};
use crate::net::convert::vector;
use crate::net::host::{MapObject, SpawnArea, World};
use avian3d::prelude::*;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use fastrand::Rng;
use serde::Deserialize;

/// A player's body (`net::movement`): a cylinder around the position that is sent.
pub const BODY_RADIUS: f32 = 0.6;
pub const BODY_HALF_HEIGHT: f32 = 1.9;
/// `SpawnZoneManager.FindGroundedSpawnPosition` `0x170B100`.
const TRIES: usize = 100;
const LONGEST_FALL: f32 = 9999.0;
/// Turning tiles, walls and floors by the importer leaves tiny errors.
const TOUCH: f32 = 0.01;

/// The `network` section of a map's `scene.json`, in Bevy's axes.
#[derive(Resource, Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct MapFacts {
    pub spawn_zones: Vec<SpawnZone>,
    /// Where the teams of Dodgeball appear.
    pub sides: Vec<SpawnZone>,
    /// Goals, hills and finish lines.
    pub safe_zones: Vec<Region>,
    /// Players below this height die.
    pub kill_height: Option<f32>,
    pub objects: Vec<Thing>,
    /// Trigger boxes of the tiles of Tile Drive, in the order of their numbers.
    pub tiles: Vec<Region>,
    /// Shows the map before a round begins.
    pub overview: Option<Viewpoint>,
}

/// A level rectangle from which the search for the ground looks down.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct SpawnZone {
    pub center: Vec3,
    /// Whole width along x and z.
    pub size: Vec2,
}

/// A box along the axes of the world.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Region {
    pub min: Vec3,
    pub max: Vec3,
}

impl Region {
    /// Whether a player at this place reaches into the box.
    pub fn touches_player(&self, position: Vec3) -> bool {
        let half = Vec3::new(BODY_RADIUS, BODY_HALF_HEIGHT, BODY_RADIUS) + TOUCH;
        (position + half).cmpge(self.min).all() && (position - half).cmple(self.max).all()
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

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Viewpoint {
    pub position: Vec3,
    pub rotation: Quat,
}

impl Viewpoint {
    pub fn transform(&self) -> Transform {
        Transform::from_translation(self.position).with_rotation(self.rotation)
    }
}

/// The map as the host's rules see it. They count in the packets' axes.
#[derive(SystemParam)]
pub struct MapWorld<'w, 's> {
    pub facts: Res<'w, MapFacts>,
    spatial: SpatialQuery<'w, 's>,
    not_ground: Query<'w, 's, (), NotGround>,
}

/// The way of a bullet, or of a ball if it has a thickness.
#[derive(Debug, Clone, Copy)]
pub struct Path {
    pub from: Vec3,
    pub direction: Dir3,
    pub length: f32,
    /// Radius of the ball.
    pub thickness: f32,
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

/// Players, water and ladders do not carry anybody.
type NotGround = Or<(
    With<PlayerLayer>,
    With<FpsController>,
    With<Water>,
    With<Ladder>,
    With<Sensor>,
)>;

impl MapWorld<'_, '_> {
    /// The ground straight below, in Bevy's axes.
    pub fn ground_below(&self, from: Vec3) -> Option<Vec3> {
        let filter = SpatialQueryFilter::default();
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

    /// The first of the wanted bodies on the way. Like Unity's casts, a ball does not see
    /// what it already touches at the start.
    pub fn first(&self, path: Path, wanted: &dyn Fn(Entity) -> bool) -> Option<Contact> {
        let filter = SpatialQueryFilter::default();
        if path.thickness <= 0.0 {
            return self
                .spatial
                .cast_ray_predicate(
                    path.from,
                    path.direction,
                    path.length,
                    true,
                    &filter,
                    wanted,
                )
                .map(|hit| Contact {
                    entity: hit.entity,
                    distance: hit.distance,
                    normal: hit.normal,
                });
        }
        let config = ShapeCastConfig {
            ignore_origin_penetration: true,
            ..ShapeCastConfig::from_max_distance(path.length)
        };
        self.spatial
            .cast_shape_predicate(
                &Collider::sphere(path.thickness),
                path.from,
                Quat::IDENTITY,
                path.direction,
                &config,
                &filter,
                wanted,
            )
            .map(|hit| Contact {
                entity: hit.entity,
                distance: hit.distance,
                normal: hit.normal1,
            })
    }

    fn somewhere_in(&self, zone: &SpawnZone, random: &mut Rng) -> Option<Vec3> {
        let mut part = || random.f32() - 0.5;
        let offset = Vec3::new(part() * zone.size.x, 0.0, part() * zone.size.y);
        self.ground_below(zone.center + offset)
    }
}

impl World for MapWorld<'_, '_> {
    fn ground(&mut self, area: SpawnArea, random: &mut Rng) -> Option<Vec3> {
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
        let object = |thing: &Thing| match thing.kind {
            ThingKind::ReadyButton => MapObject::ReadyButton,
            ThingKind::SnowPile => MapObject::SnowPile(vector(thing.position)),
            ThingKind::Stone => MapObject::Stone,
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
        self.facts
            .safe_zones
            .iter()
            .any(|zone| zone.touches_player(at))
    }

    fn tile(&self, player: Vec3) -> Option<i32> {
        let at = vector(player);
        let place = self
            .facts
            .tiles
            .iter()
            .position(|tile| tile.touches_player(at))?;
        i32::try_from(place).ok()
    }

    fn below(&self, position: Vec3) -> Vec3 {
        self.ground_below(vector(position)).map_or(position, vector)
    }
}
