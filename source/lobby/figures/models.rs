//! The figures, items and effects of the original as `importers/import_models.py` writes them.
//! A thread reads them when online play begins.

use super::{
    human::{Avatar, Pose},
    moves::Motion,
};
use crate::{
    effect::particles::{
        Stage,
        data::{Effect, EffectData, Tables, slice},
        square,
    },
    light::LitMaterial,
    map::{
        import::{has_format, python},
        paint::{Coat, Look, Paint, Paints, Surface, Textures, build_mesh, read_vectors},
    },
};
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    ecs::system::SystemParam,
    mesh::{
        VertexAttributeValues,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
};
use fps_controller::net::{convert::rotation, tables::ModeKind};
use serde::Deserialize;
use std::{
    array,
    collections::HashMap,
    fs, io, mem,
    ops::Range,
    path::PathBuf,
    thread::{self, JoinHandle},
};

/// `FORMAT` in the importer.
const FORMAT: u32 = 11;

/// One material of a mesh: the first of its vertices and corners in the files, and how many
/// there are.
#[derive(Deserialize)]
struct PartData {
    vertices: [usize; 2],
    corners: [usize; 2],
    material: usize,
    /// See [`Part::is_tinted`].
    #[serde(default)]
    is_tinted: bool,
}

#[derive(Deserialize)]
struct NodeData {
    name: String,
    parent: Option<usize>,
    position: Vec3,
    rotation: Quat,
    scale: Vec3,
}

#[derive(Deserialize)]
struct SkinData {
    name: String,
    joints: Vec<usize>,
    poses: Vec<Mat4>,
    parts: Vec<PartData>,
}

#[derive(Deserialize)]
struct ThingData {
    node: usize,
    parts: Vec<PartData>,
}

#[derive(Deserialize)]
struct HumanClipData {
    seconds: f32,
    loops: bool,
    frames: usize,
    first: usize,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum TrackKind {
    Move,
    Turn,
    Stretch,
}

#[derive(Deserialize)]
struct TrackData {
    node: usize,
    kind: TrackKind,
    first: usize,
}

#[derive(Deserialize)]
struct NodeClipData {
    name: String,
    seconds: f32,
    loops: bool,
    frames: usize,
    tracks: Vec<TrackData>,
}

#[derive(Deserialize)]
struct FigureData {
    nodes: Vec<NodeData>,
    skins: Vec<SkinData>,
    things: Vec<ThingData>,
    avatar: Option<Avatar>,
    human_clips: Vec<HumanClipData>,
    node_clips: Vec<NodeClipData>,
}

#[derive(Deserialize)]
struct FiguresData {
    player: FigureData,
    crab: FigureData,
}

#[derive(Deserialize)]
struct ItemData {
    parts: Vec<PartData>,
    offset: Vec3,
    others_offset: Vec3,
    /// Unity's angles in degrees.
    angles: Vec3,
    right_grip: Option<Vec3>,
    left_grip: Option<Vec3>,
    tip: Option<Vec3>,
}

/// Where something is worn (`CosmeticItem.Type`).
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Hair,
    Hat,
    Face,
    Shoes,
    Top,
    Backpack,
}

impl Place {
    pub const COUNT: usize = Self::Backpack as usize + 1;
}

/// Something to wear. Only a hat has no joints.
#[derive(Deserialize)]
struct GarmentData {
    kind: Place,
    middle: Vec3,
    #[serde(default)]
    joints: Vec<usize>,
    #[serde(default)]
    poses: Vec<Mat4>,
    parts: Vec<PartData>,
    branded: Vec<PartData>,
    #[serde(default)]
    hat_place: Vec3,
    #[serde(default)]
    sinks: f32,
    #[serde(default)]
    stays: bool,
    #[serde(default)]
    height: f32,
}

/// A crate or rags.
#[derive(Deserialize)]
struct StockData {
    middle: Vec3,
    parts: Vec<PartData>,
}

/// The numbers of two materials for every team: sweater and trousers.
type TeamClothes = Vec<[usize; 2]>;

/// The numbers of the materials that players wear at times.
#[derive(Deserialize)]
struct Clothes {
    tile_drive: TeamClothes,
    dodgeball: TeamClothes,
    fallen_shirt: usize,
}

/// What flies, lies or grows in the world. A mark is one metre wide, and a ring has the size
/// 1; the rules of Crab Fight say how large they are.
#[derive(Deserialize)]
pub struct Things<T> {
    pub snowball: T,
    pub fire_ball: T,
    pub mark: T,
    pub ring: T,
}

/// The names of all effects.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Fx {
    Snowball,
    SnowballBurst,
    Muzzle,
    Bullet,
    PaintBullet,
    PlayerHit,
    MeleeHit,
    BulletHit,
    Fuse,
    Tag,
    PlayerExplosion,
    GlassBreaks,
    IceBreaks,
    RockBreaks,
    SandPlatformCracks,
    SandPlatformBreaks,
    RockPlatformCracks,
    RockPlatformBreaks,
    IcePlatformCracks,
    IcePlatformBreaks,
    BlockLands,
    SlabLands,
    WaterSplash,
    LavaSplash,
    KingZone,
    CrabLands,
    SpikesStart,
    Spikes,
    FireBall,
    BallBursts,
    Ring,
    Snow,
    Money,
}

#[derive(Deserialize)]
struct PieceData {
    parts: Vec<PartData>,
    place: Vec3,
    turn: Quat,
    middle: Vec3,
    size: Vec3,
}

/// The numbers of the materials for the marks of weapons on walls.
#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Decals {
    pub bullet: usize,
    pub paint: usize,
    pub cut: usize,
}

#[derive(Deserialize)]
struct Contents {
    figures: FiguresData,
    wardrobe: HashMap<i32, GarmentData>,
    stock: HashMap<i32, StockData>,
    showroom: Vec<PartData>,
    clothes: Clothes,
    items: Vec<ItemData>,
    things: Things<Vec<PartData>>,
    effects: HashMap<Fx, EffectData>,
    pieces: Vec<PieceData>,
    decals: Decals,
    swing: NodeClipData,
    materials: Vec<Paint>,
}

/// A mesh with one material.
pub struct Part {
    mesh: Handle<Mesh>,
    pub coat: Coat,
    /// This part takes the colour on that a player's own copy of the thing has.
    pub is_tinted: bool,
}

impl Part {
    pub fn put_on(&self, mesh: &mut EntityCommands) {
        self.coat.put_on(mesh);
    }
}

/// Where the parts of something are in the list of all parts.
pub type Parts = Range<usize>;

pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    /// How it stands without any motion.
    pub place: Transform,
}

/// A mesh that bends with the skeleton.
pub struct Skin {
    pub name: String,
    joints: Vec<usize>,
    /// Its place in [`Models::bind_poses`].
    poses: usize,
    pub parts: Parts,
}

/// Something stiff that hangs on a node.
pub struct Thing {
    pub node: usize,
    pub parts: Parts,
}

/// How a thing to wear hangs on a player.
pub enum Shape {
    /// It bends with the body.
    Soft(Skin),
    /// It hangs on the node of the hats.
    Stiff(Parts),
}

/// Something to wear (`CosmeticItem`).
pub struct Garment {
    pub place: Place,
    /// Of the box around its mesh.
    pub middle: Vec3,
    /// As it usually is, and with the logo of a brand.
    pub shapes: [Shape; 2],
    /// Hair moves a hat so far.
    pub hat_place: Vec3,
    /// How far a hat may sink into the hair.
    pub sinks: f32,
    /// This hat sits at the same place on all hair.
    pub stays: bool,
    /// How high a hat is.
    pub height: f32,
}

/// Something that players can own and only look at.
struct Stock {
    parts: Parts,
    middle: Vec3,
}

/// What a motion does with one node, frame by frame.
enum Track {
    Move(usize, Vec<Vec3>),
    Turn(usize, Vec<Quat>),
    Stretch(usize, Vec<Vec3>),
}

/// A motion that turns the nodes of a skeleton itself.
pub struct NodeMotion {
    pub seconds: f32,
    loops: bool,
    tracks: Vec<Track>,
}

/// A skeleton with everything that hangs on it, and its motions.
pub struct Figure {
    pub nodes: Vec<Node>,
    pub skins: Vec<Skin>,
    pub things: Vec<Thing>,
    pub avatar: Option<Avatar>,
    /// Motions of a human, in the order of `moves::Clip`.
    pub motions: Vec<Motion>,
    pub node_motions: HashMap<String, NodeMotion>,
}

/// An item and how it lies in the hands.
pub struct Item {
    pub parts: Parts,
    /// From the point that holds the items of this player, and that of other players.
    pub offset: Vec3,
    pub others_offset: Vec3,
    pub turn: Quat,
    /// Where the hands hold it.
    pub right_grip: Option<Vec3>,
    pub left_grip: Option<Vec3>,
    /// Where bullets leave it.
    pub tip: Option<Vec3>,
}

/// A body part of a player who has exploded.
pub struct Piece {
    pub parts: Parts,
    /// Seen from the middle of the player.
    pub place: Transform,
    /// The box that collides, seen from the piece.
    pub middle: Vec3,
    pub size: Vec3,
}

/// Everything that is ready to be shown.
pub struct Models {
    parts: Vec<Part>,
    surfaces: Vec<Surface>,
    wardrobe: HashMap<i32, Garment>,
    stock: HashMap<i32, Stock>,
    /// The room in which one thing is looked at.
    pub showroom: Parts,
    clothes: Clothes,
    bind_poses: Vec<Handle<SkinnedMeshInverseBindposes>>,
    /// Of joints that leave a mesh in the shape in which it was made.
    still: Handle<SkinnedMeshInverseBindposes>,
    pub player: Figure,
    pub crab: Figure,
    pub items: Vec<Item>,
    pub things: Things<Parts>,
    effects: HashMap<Fx, Effect>,
    pub pieces: Vec<Piece>,
    pub decals: Decals,
    /// A square of one metre for them.
    pub decal: Handle<Mesh>,
    /// How the item in the own hand moves during a swing.
    pub swing: NodeMotion,
}

/// A mesh with the number of its material.
struct RawPart {
    mesh: Mesh,
    material: usize,
    is_tinted: bool,
}

/// What the thread has read.
struct Read {
    meshes: Vec<RawPart>,
    bind_poses: Vec<Vec<Mat4>>,
    looks: Vec<Look>,
    wardrobe: HashMap<i32, Garment>,
    stock: HashMap<i32, Stock>,
    showroom: Parts,
    clothes: Clothes,
    images: Vec<Image>,
    player: Figure,
    crab: Figure,
    items: Vec<Item>,
    things: Things<Parts>,
    effects: HashMap<Fx, Effect>,
    pieces: Vec<Piece>,
    decals: Decals,
    swing: NodeMotion,
}

#[derive(Default)]
enum State {
    #[default]
    NotAsked,
    Running(JoinHandle<io::Result<Read>>),
    Over(Option<Box<Models>>),
}

#[derive(Resource, Default)]
pub struct Workshop(State);

impl Workshop {
    /// Starts to read everything, unless that has happened before.
    pub fn ask(&mut self) {
        if matches!(self.0, State::NotAsked) {
            self.0 = State::Running(thread::spawn(read));
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.0, State::Running(_))
    }

    pub fn models(&self) -> Option<&Models> {
        match &self.0 {
            State::Over(models) => models.as_deref(),
            _ => None,
        }
    }
}

/// One vertex of a skin: position, normal and place in the texture as in other meshes, then
/// four joints and four weights.
type SkinVertex = [u8; 56];

/// The binary files of the importer, and what has been taken out of them.
struct Reader {
    vertices: Vec<[f32; 8]>,
    skinned: Vec<SkinVertex>,
    corners: Vec<u32>,
    clips: Vec<f32>,
    /// Which materials have a relief. Their meshes have to say which way the texture lies.
    reliefs: Vec<bool>,
    meshes: Vec<RawPart>,
    bind_poses: Vec<Vec<Mat4>>,
}

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/models")
}

fn list() -> PathBuf {
    folder().join("scene.json")
}

/// The importer has done its work, so that reading does not take long.
pub fn are_imported() -> bool {
    has_format(&list(), FORMAT)
}

/// Runs the importer if that has not happened yet, and reads its files.
fn read() -> io::Result<Read> {
    let folder = folder();
    if !are_imported() {
        let status = python("import_models.py")
            .arg(crate::effect::game_data())
            .arg(&folder)
            .status()?;
        if !status.success() {
            return Err(io::Error::other("import_models.py failed"));
        }
    }
    let contents: Contents = serde_json::from_slice(&fs::read(list())?)?;
    let words = |name: &str| -> io::Result<Vec<[u8; 4]>> {
        Ok(fs::read(folder.join(name))?.as_chunks().0.to_vec())
    };
    let mut textures = Textures::new(folder.join("textures"));
    let looks = contents.materials.iter();
    let looks: Vec<Look> = looks.map(|paint| Look::new(paint, &mut textures)).collect();
    let corners = words("corners.bin")?.into_iter();
    let clips = words("clips.bin")?.into_iter();
    let mut reader = Reader {
        vertices: read_vectors(&folder.join("vertices.bin"))?,
        skinned: fs::read(folder.join("skinned.bin"))?.as_chunks().0.to_vec(),
        corners: corners.map(u32::from_le_bytes).collect(),
        clips: clips.map(f32::from_le_bytes).collect(),
        reliefs: looks.iter().map(Look::needs_tangents).collect(),
        meshes: Vec::new(),
        bind_poses: Vec::new(),
    };
    let player = reader.figure(contents.figures.player)?;
    let crab = reader.figure(contents.figures.crab)?;
    let wardrobe = contents.wardrobe.into_iter();
    let wardrobe = wardrobe.map(|(item, garment)| Ok((item, reader.garment(item, garment)?)));
    let wardrobe = wardrobe.collect::<io::Result<_>>()?;
    let stock = contents.stock.into_iter();
    let stock = stock.map(|(item, data)| Ok((item, reader.stock(&data)?)));
    let stock = stock.collect::<io::Result<_>>()?;
    let showroom = reader.parts(&contents.showroom)?;
    let items = contents.items.iter().map(|item| reader.item(item));
    let items = items.collect::<io::Result<_>>()?;
    let things = Things {
        snowball: reader.parts(&contents.things.snowball)?,
        fire_ball: reader.parts(&contents.things.fire_ball)?,
        mark: reader.parts(&contents.things.mark)?,
        ring: reader.parts(&contents.things.ring)?,
    };
    let effects = contents.effects.into_iter();
    let effects = effects.map(|(fx, effect)| Ok((fx, effect.finish(&reader.tables())?)));
    let effects = effects.collect::<io::Result<_>>()?;
    let pieces = contents.pieces.iter().map(|piece| reader.piece(piece));
    let pieces = pieces.collect::<io::Result<_>>()?;
    let swing = reader.node_motion(&contents.swing)?;

    Ok(Read {
        looks,
        wardrobe,
        stock,
        showroom,
        clothes: contents.clothes,
        images: textures.images,
        meshes: reader.meshes,
        bind_poses: reader.bind_poses,
        player,
        crab,
        items,
        things,
        effects,
        pieces,
        decals: contents.decals,
        swing,
    })
}

impl Reader {
    fn tables(&self) -> Tables<'_> {
        Tables {
            vertices: &self.vertices,
            corners: &self.corners,
            numbers: &self.clips,
        }
    }

    fn piece(&mut self, piece: &PieceData) -> io::Result<Piece> {
        Ok(Piece {
            parts: self.parts(&piece.parts)?,
            place: Transform::from_translation(piece.place).with_rotation(piece.turn.normalize()),
            middle: piece.middle,
            size: piece.size,
        })
    }

    fn corners(&self, part: &PartData) -> io::Result<Vec<u32>> {
        let [first, count] = part.corners;
        Ok(slice(&self.corners, first, count)?.to_vec())
    }

    fn has_relief(&self, part: &PartData) -> bool {
        self.reliefs.get(part.material) == Some(&true)
    }

    fn parts(&mut self, parts: &[PartData]) -> io::Result<Parts> {
        let first = self.meshes.len();
        for part in parts {
            let vertices = slice(&self.vertices, part.vertices[0], part.vertices[1])?;
            let mesh = build_mesh(vertices, self.corners(part)?, self.has_relief(part));
            self.meshes.push(part.with(mesh));
        }
        Ok(first..self.meshes.len())
    }

    fn skinned_parts(&mut self, parts: &[PartData]) -> io::Result<Parts> {
        let first = self.meshes.len();
        for part in parts {
            let vertices = slice(&self.skinned, part.vertices[0], part.vertices[1])?;
            let mesh = build_skin(vertices, self.corners(part)?, self.has_relief(part));
            self.meshes.push(part.with(mesh));
        }
        Ok(first..self.meshes.len())
    }

    /// `parts` hang on the joints in the pose with the number `poses`.
    fn skin(
        &mut self,
        name: &str,
        joints: &[usize],
        poses: usize,
        parts: &[PartData],
    ) -> io::Result<Skin> {
        Ok(Skin {
            name: name.to_owned(),
            joints: joints.to_vec(),
            poses,
            parts: self.skinned_parts(parts)?,
        })
    }

    fn garment(&mut self, item: i32, data: GarmentData) -> io::Result<Garment> {
        let name = item.to_string();
        self.bind_poses.push(data.poses);
        let poses = self.bind_poses.len() - 1;
        let mut shape = |parts: &[PartData]| -> io::Result<Shape> {
            Ok(if data.kind == Place::Hat {
                Shape::Stiff(self.parts(parts)?)
            } else {
                Shape::Soft(self.skin(&name, &data.joints, poses, parts)?)
            })
        };
        Ok(Garment {
            place: data.kind,
            middle: data.middle,
            shapes: [shape(&data.parts)?, shape(&data.branded)?],
            hat_place: data.hat_place,
            sinks: data.sinks,
            stays: data.stays,
            height: data.height,
        })
    }

    fn stock(&mut self, data: &StockData) -> io::Result<Stock> {
        Ok(Stock {
            parts: self.parts(&data.parts)?,
            middle: data.middle,
        })
    }

    fn figure(&mut self, data: FigureData) -> io::Result<Figure> {
        let nodes = data.nodes.into_iter().map(|node| Node {
            name: node.name,
            parent: node.parent,
            place: Transform {
                translation: node.position,
                rotation: node.rotation.normalize(),
                scale: node.scale,
            },
        });
        let mut skins = Vec::new();
        for skin in data.skins {
            self.bind_poses.push(skin.poses);
            let poses = self.bind_poses.len() - 1;
            skins.push(self.skin(&skin.name, &skin.joints, poses, &skin.parts)?);
        }
        let mut things = Vec::new();
        for thing in data.things {
            things.push(Thing {
                node: thing.node,
                parts: self.parts(&thing.parts)?,
            });
        }
        let motions = data.human_clips.iter().map(|clip| self.motion(clip));
        let node_motions = data.node_clips.iter();
        let node_motions =
            node_motions.map(|clip| Ok((clip.name.clone(), self.node_motion(clip)?)));
        Ok(Figure {
            nodes: nodes.collect(),
            skins,
            things,
            avatar: data.avatar,
            motions: motions.collect::<io::Result<_>>()?,
            node_motions: node_motions.collect::<io::Result<_>>()?,
        })
    }

    fn motion(&self, clip: &HumanClipData) -> io::Result<Motion> {
        let numbers = slice(&self.clips, clip.first, clip.frames * Pose::LENGTH)?;
        let frames: &[[f32; Pose::LENGTH]] = numbers.as_chunks().0;
        Ok(Motion {
            seconds: clip.seconds,
            loops: clip.loops,
            poses: frames.iter().map(Pose::read).collect(),
        })
    }

    fn node_motion(&self, clip: &NodeClipData) -> io::Result<NodeMotion> {
        let mut tracks = Vec::new();
        for track in &clip.tracks {
            let vectors = || -> io::Result<Vec<Vec3>> {
                let numbers = slice(&self.clips, track.first, clip.frames * 3)?;
                let vectors: &[[f32; 3]] = numbers.as_chunks().0;
                Ok(vectors.iter().copied().map(Vec3::from_array).collect())
            };
            tracks.push(match track.kind {
                TrackKind::Move => Track::Move(track.node, vectors()?),
                TrackKind::Stretch => Track::Stretch(track.node, vectors()?),
                TrackKind::Turn => {
                    let numbers = slice(&self.clips, track.first, clip.frames * 4)?;
                    let turns: &[[f32; 4]] = numbers.as_chunks().0;
                    let turns = turns.iter().copied().map(Quat::from_array);
                    Track::Turn(track.node, turns.collect())
                }
            });
        }
        Ok(NodeMotion {
            seconds: clip.seconds,
            loops: clip.loops,
            tracks,
        })
    }

    fn item(&mut self, item: &ItemData) -> io::Result<Item> {
        let [x, y, z] = item.angles.to_array().map(f32::to_radians);
        let parts = self.parts(&item.parts)?;
        // The outline is made out of these.
        for part in &mut self.meshes[parts.clone()] {
            part.mesh.asset_usage = RenderAssetUsages::default();
        }
        Ok(Item {
            parts,
            offset: item.offset,
            others_offset: item.others_offset,
            // Unity turns about z first, then about x, then about y.
            turn: rotation(Quat::from_euler(EulerRot::YXZ, y, x, z)),
            right_grip: item.right_grip,
            left_grip: item.left_grip,
            tip: item.tip,
        })
    }
}

impl PartData {
    fn with(&self, mesh: Mesh) -> RawPart {
        RawPart {
            mesh,
            material: self.material,
            is_tinted: self.is_tinted,
        }
    }
}

/// The only joint that moves a corner. The original runs with its quality level "Very Low", whose
/// `skinWeights` are 1, and all of its figures leave that to the level (`m_Quality` 0). Unity
/// then only looks at the largest weight. Its files name that one first.
fn strongest(joints: [u16; 4], weights: [f32; 4]) -> u16 {
    let joints = joints.into_iter().zip(weights);
    let (joint, _) = joints.fold((0, 0.0), |best, (joint, weight)| {
        if weight > best.1 {
            (joint, weight)
        } else {
            best
        }
    });
    joint
}

/// Bodies, clothes and crabs: everything that bends is made here.
fn build_skin(vertices: &[SkinVertex], corners: Vec<u32>, has_relief: bool) -> Mesh {
    let float = |vertex: &SkinVertex, at: usize| {
        f32::from_le_bytes([vertex[at], vertex[at + 1], vertex[at + 2], vertex[at + 3]])
    };
    let joint = |vertex: &SkinVertex, at: usize| u16::from_le_bytes([vertex[at], vertex[at + 1]]);
    let mut plain: Vec<[f32; 8]> = Vec::with_capacity(vertices.len());
    let mut joints: Vec<[u16; 4]> = Vec::with_capacity(vertices.len());
    for vertex in vertices {
        plain.push(array::from_fn(|number| float(vertex, 4 * number)));
        let named = array::from_fn(|number| joint(vertex, 32 + 2 * number));
        let weights = array::from_fn(|number| float(vertex, 40 + 4 * number));
        joints.push([strongest(named, weights), 0, 0, 0]);
    }
    let weights = vec![[1.0, 0.0, 0.0, 0.0]; vertices.len()];
    build_mesh(&plain, corners, has_relief)
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(joints),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights)
}

impl NodeMotion {
    /// Puts the nodes where the motion has them after so many seconds.
    pub fn show(&self, seconds: f32, nodes: &mut [Transform]) {
        let share = seconds / self.seconds.max(1e-3);
        let share = if self.loops {
            share.rem_euclid(1.0)
        } else {
            share.clamp(0.0, 1.0)
        };
        let between = |count: usize| {
            let at = share * count.saturating_sub(1) as f32;
            let before = (at as usize).min(count.saturating_sub(1));
            (before, (before + 1).min(count - 1), at - before as f32)
        };
        for track in &self.tracks {
            match track {
                Track::Move(node, places) => {
                    let (before, after, part) = between(places.len());
                    nodes[*node].translation = places[before].lerp(places[after], part);
                }
                Track::Stretch(node, scales) => {
                    let (before, after, part) = between(scales.len());
                    nodes[*node].scale = scales[before].lerp(scales[after], part);
                }
                Track::Turn(node, turns) => {
                    let (before, after, part) = between(turns.len());
                    nodes[*node].rotation = turns[before].lerp(turns[after], part);
                }
            }
        }
    }
}

impl Figure {
    /// The number of a node.
    pub fn node(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|node| node.name == name)
    }

    pub fn skin(&self, name: &str) -> Option<&Skin> {
        self.skins.iter().find(|skin| skin.name == name)
    }
}

/// A bone of a figure in the world, or something else that is put in its place every frame.
#[derive(Component)]
#[require(Transform, Visibility)]
pub struct Joint;

/// A figure in the world.
#[derive(Debug, Clone)]
pub struct Puppet {
    /// One entity for every node of the figure.
    pub nodes: Vec<Entity>,
}

impl Models {
    /// The meshes of something and their usual materials.
    pub fn looks(
        &self,
        parts: &Parts,
    ) -> impl Iterator<Item = (&Handle<Mesh>, &Handle<LitMaterial>)> {
        let parts = self.parts[parts.clone()].iter();
        parts.filter_map(|part| match &part.coat {
            Coat::Plain(material) => Some((&part.mesh, material)),
            _ => None,
        })
    }

    /// Hangs parts on an entity.
    pub fn hang(&self, parts: &Parts, commands: &mut Commands, parent: Entity) -> Vec<Entity> {
        self.hang_with(parts, commands, parent, Part::put_on)
    }

    /// The same, but every part gets its material from `paint`.
    pub fn hang_with(
        &self,
        parts: &Parts,
        commands: &mut Commands,
        parent: Entity,
        mut paint: impl FnMut(&Part, &mut EntityCommands),
    ) -> Vec<Entity> {
        let parts = self.parts[parts.clone()].iter();
        let meshes = parts.map(|part| {
            let mut mesh = commands.spawn((Mesh3d(part.mesh.clone()), ChildOf(parent)));
            paint(part, &mut mesh);
            mesh.id()
        });
        meshes.collect()
    }

    /// Puts a skeleton below an entity, without skins.
    pub fn build(&self, figure: &Figure, commands: &mut Commands, parent: Entity) -> Puppet {
        let mut nodes: Vec<Entity> = Vec::with_capacity(figure.nodes.len());
        for node in &figure.nodes {
            let parent = node.parent.map_or(parent, |parent| nodes[parent]);
            nodes.push(commands.spawn((Joint, node.place, ChildOf(parent))).id());
        }
        Puppet { nodes }
    }

    /// Puts a skin on a skeleton. Every mesh of it becomes an entity that gets its material,
    /// the usual one or another, from `paint`.
    pub fn dress(
        &self,
        skin: &Skin,
        puppet: &Puppet,
        commands: &mut Commands,
        mut paint: impl FnMut(&Part, &mut EntityCommands),
    ) -> Vec<Entity> {
        let joints: Vec<Entity> = skin.joints.iter().map(|&node| puppet.nodes[node]).collect();
        let parts = self.parts[skin.parts.clone()].iter();
        let meshes = parts.map(|part| {
            let mut mesh = commands.spawn((
                Mesh3d(part.mesh.clone()),
                SkinnedMesh {
                    inverse_bindposes: self.bind_poses[skin.poses].clone(),
                    joints: joints.clone(),
                },
                // The bones carry it away from where it hangs.
                NoFrustumCulling,
                ChildOf(puppet.nodes[0]),
            ));
            paint(part, &mut mesh);
            mesh.id()
        });
        meshes.collect()
    }

    /// Shows something that players can own without anybody who wears it, by the number that
    /// Steam knows it by. Its middle is where `parent` is, and it has the shape in which it was
    /// made. The result are its meshes.
    pub fn exhibit(
        &self,
        item: i32,
        has_brand: bool,
        commands: &mut Commands,
        parent: Entity,
        mut paint: impl FnMut(&Part, &mut EntityCommands),
    ) -> Vec<Entity> {
        let garment = self.wardrobe.get(&item);
        let garment = garment.map(|garment| match &garment.shapes[usize::from(has_brand)] {
            Shape::Soft(skin) => (&skin.parts, skin.joints.len(), garment.middle),
            Shape::Stiff(parts) => (parts, 0, garment.middle),
        });
        let stock = self.stock.get(&item);
        let stock = stock.map(|stock| (&stock.parts, 0, stock.middle));
        let Some((parts, joints, middle)) = garment.or(stock) else {
            return Vec::new();
        };
        let place = (Joint, Transform::from_translation(-middle), ChildOf(parent));
        let place = commands.spawn(place).id();
        self.hang_with(parts, commands, place, |part, mesh| {
            if joints > 0 {
                let skin = SkinnedMesh {
                    inverse_bindposes: self.still.clone(),
                    joints: vec![place; joints],
                };
                mesh.insert((skin, NoFrustumCulling));
            }
            paint(part, mesh);
        })
    }

    /// Something to wear, by the number that Steam knows it by.
    pub fn garment(&self, item: i32) -> Option<&Garment> {
        self.wardrobe.get(&item)
    }

    /// Everything that can be worn.
    pub fn garments(&self) -> impl Iterator<Item = &Garment> {
        self.wardrobe.values()
    }

    /// The first material of a garment.
    pub fn first_coat(&self, garment: &Garment) -> Option<&Coat> {
        let [Shape::Soft(Skin { parts, .. }) | Shape::Stiff(parts), _] = &garment.shapes;
        self.parts[parts.clone()].first().map(|part| &part.coat)
    }

    /// Sweater and trousers of a team, if the mode has such.
    pub fn clothes(&self, mode: ModeKind, team: usize) -> Option<[&Coat; 2]> {
        let clothes = match mode {
            ModeKind::TileDrive => &self.clothes.tile_drive,
            ModeKind::DodgeBall => &self.clothes.dodgeball,
            _ => return None,
        };
        let numbers = clothes.get(team)?;
        Some(numbers.map(|number| &self.surfaces[number].coat))
    }

    /// The shirt of a body that falls over. A little of it shows at the throat.
    pub fn fallen_shirt(&self) -> &Coat {
        &self.surfaces[self.clothes.fallen_shirt].coat
    }

    /// All materials, in the order in which effects and decals number them.
    pub fn surfaces(&self) -> &[Surface] {
        &self.surfaces
    }

    pub fn effect(&self, fx: Fx) -> Option<&Effect> {
        self.effects.get(&fx)
    }

    pub fn stage<'a, 'w, 's>(
        &'a self,
        commands: &'a mut Commands<'w, 's>,
        meshes: &'a Assets<Mesh>,
    ) -> Stage<'a, 'w, 's> {
        Stage {
            commands,
            meshes,
            surfaces: &self.surfaces,
            coat: None,
        }
    }
}

#[derive(SystemParam)]
struct Stores<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    paints: Paints<'w>,
    images: ResMut<'w, Assets<Image>>,
    bind_poses: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
}

impl Stores<'_> {
    fn take(&mut self, read: Read) -> Models {
        let images = read.images.into_iter();
        let images: Vec<_> = images.map(|image| self.images.add(image)).collect();
        let looks = read.looks.into_iter();
        let surfaces = looks.map(|look| Surface {
            cover: look.cover(),
            coat: look.add(&images, &mut self.paints),
        });
        let surfaces: Vec<_> = surfaces.collect();
        let meshes = read.meshes.into_iter().map(|part| Part {
            mesh: self.meshes.add(part.mesh),
            coat: surfaces[part.material].coat.clone(),
            is_tinted: part.is_tinted,
        });
        let parts = meshes.collect();
        let most_joints = read.bind_poses.iter().map(Vec::len).max();
        let still = vec![Mat4::IDENTITY; most_joints.unwrap_or_default()];
        let bind_poses = read.bind_poses.into_iter();
        Models {
            parts,
            surfaces,
            wardrobe: read.wardrobe,
            stock: read.stock,
            showroom: read.showroom,
            still: self
                .bind_poses
                .add(SkinnedMeshInverseBindposes::from(still)),
            clothes: read.clothes,
            bind_poses: bind_poses
                .map(|poses| {
                    self.bind_poses
                        .add(SkinnedMeshInverseBindposes::from(poses))
                })
                .collect(),
            player: read.player,
            crab: read.crab,
            items: read.items,
            things: read.things,
            effects: read.effects,
            pieces: read.pieces,
            decals: read.decals,
            decal: self.meshes.add(square()),
            swing: read.swing,
        }
    }
}

fn finish_reading(mut workshop: ResMut<Workshop>, mut stores: Stores) {
    if !matches!(&workshop.0, State::Running(thread) if thread.is_finished()) {
        return;
    }
    let State::Running(thread) = mem::replace(&mut workshop.0, State::Over(None)) else {
        return;
    };
    match thread.join() {
        Ok(Ok(read)) => workshop.0 = State::Over(Some(Box::new(stores.take(read)))),
        Ok(Err(error)) => error!("Other players and items cannot be drawn: {error}"),
        Err(_) => error!("Other players and items cannot be drawn"),
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<Workshop>()
        .add_systems(Update, finish_reading);
}

#[cfg(test)]
pub fn read_crab() -> Figure {
    read().unwrap().crab
}

#[cfg(test)]
pub fn read_player() -> Figure {
    read().unwrap().player
}

/// Where the corners of skins of the player are, if the skeleton stands as `pose` puts it: the
/// place of every node.
#[cfg(test)]
pub fn read_corners(skins: &[&str], pose: impl Fn(&Figure) -> Vec<Mat4>) -> Vec<Vec3> {
    let read = read().unwrap();
    let nodes = pose(&read.player);
    let mut corners = Vec::new();
    for skin in skins.iter().map(|name| read.player.skin(name).unwrap()) {
        let bones = skin.joints.iter().zip(&read.bind_poses[skin.poses]);
        let bones: Vec<Mat4> = bones.map(|(&node, pose)| nodes[node] * *pose).collect();
        for part in &read.meshes[skin.parts.clone()] {
            let places = tests::corners(&part.mesh).into_iter();
            let joints = tests::only_joints(&part.mesh).unwrap();
            let moved = places
                .zip(joints)
                .map(|(place, joint)| bones[usize::from(joint)].transform_point3(place));
            corners.extend(moved);
        }
    }
    corners
}

#[cfg(test)]
mod tests {
    use super::{
        super::{human::tests::check_stored_body, moves::Clip, skeleton::Skeleton},
        *,
    };
    use fps_controller::online::aim::HURT_BOXES;

    /// A corner of a skin that hangs on these joints.
    fn corner(joints: [u16; 4], weights: [f32; 4]) -> SkinVertex {
        let mut corner = [0; 56];
        for (number, (joint, weight)) in joints.into_iter().zip(weights).enumerate() {
            corner[32 + 2 * number..][..2].copy_from_slice(&joint.to_le_bytes());
            corner[40 + 4 * number..][..4].copy_from_slice(&weight.to_le_bytes());
        }
        corner
    }

    /// Where the corners of a mesh are.
    pub fn corners(mesh: &Mesh) -> Vec<Vec3> {
        let places = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        let places = places.as_float3().unwrap().iter();
        places.map(|&place| Vec3::from_array(place)).collect()
    }

    /// The joints of all corners, if each of them follows one alone.
    pub fn only_joints(mesh: &Mesh) -> Option<Vec<u16>> {
        let joints = mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)?;
        let VertexAttributeValues::Uint16x4(joints) = joints else {
            return None;
        };
        let weights = mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)?;
        let VertexAttributeValues::Float32x4(weights) = weights else {
            return None;
        };
        let alone = weights
            .iter()
            .all(|weights| *weights == [1.0, 0.0, 0.0, 0.0]);
        alone.then(|| joints.iter().map(|joints| joints[0]).collect())
    }

    #[test]
    fn each_corner_follows_its_strongest_joint() {
        let corners = [
            corner([5, 7, 9, 0], [0.3, 0.45, 0.25, 0.0]),
            corner([4, 2, 0, 0], [0.75, 0.25, 0.0, 0.0]),
            corner([3, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
            // Between equals the first one counts.
            corner([8, 6, 0, 0], [0.5, 0.5, 0.0, 0.0]),
        ];
        let mesh = build_skin(&corners, vec![0, 1, 2], false);
        assert_eq!(only_joints(&mesh), Some(vec![7, 4, 3, 8]));
    }

    /// Everything that bends, with the number of its joints.
    fn skins(read: &Read) -> Vec<&Skin> {
        let figures = [&read.player, &read.crab].into_iter();
        let garments = read.wardrobe.values().flat_map(|garment| &garment.shapes);
        let garments = garments.filter_map(|shape| match shape {
            Shape::Soft(skin) => Some(skin),
            Shape::Stiff(_) => None,
        });
        let skins = figures.flat_map(|figure| &figure.skins).chain(garments);
        skins.collect()
    }

    #[test]
    #[ignore = "reads the original's files"]
    fn everything_that_bends_follows_single_joints() {
        let read = read().unwrap();
        let skins = skins(&read);
        assert!(skins.len() > 100, "{}", skins.len());
        for skin in skins {
            for part in &read.meshes[skin.parts.clone()] {
                let joints = only_joints(&part.mesh);
                let joints = joints.unwrap_or_else(|| panic!("{} blends its joints", skin.name));
                let last = joints.into_iter().max().map(usize::from);
                assert!(last < Some(skin.joints.len()), "{}", skin.name);
            }
        }
    }

    /// Of the meshes in the files, which also have a few corners that no material shows.
    #[test]
    #[ignore = "reads the original's files"]
    fn everything_that_players_can_own_has_a_middle() {
        let read = read().unwrap();
        let garments = read.wardrobe.iter().flat_map(|(item, garment)| {
            garment.shapes.each_ref().map(|shape| match shape {
                Shape::Soft(skin) => (item, skin.parts.clone(), garment.middle),
                Shape::Stiff(parts) => (item, parts.clone(), garment.middle),
            })
        });
        let stock = read.stock.iter();
        let stock = stock.map(|(item, stock)| (item, stock.parts.clone(), stock.middle));
        for (item, parts, middle) in garments.chain(stock) {
            let corners = read.meshes[parts]
                .iter()
                .flat_map(|part| corners(&part.mesh));
            let (least, most) = corners.fold((Vec3::MAX, Vec3::MIN), |(least, most), corner| {
                (corner.min(least), corner.max(most))
            });
            let found = 0.5 * (least + most);
            assert!(found.distance(middle) < 0.01, "{item}: {found}, {middle}");
        }
    }

    /// Weapons hit a body that nobody draws where its figure would be if it stood still.
    #[test]
    #[ignore = "reads the original's files"]
    fn a_figure_is_hit_where_it_stands() {
        let player = read().unwrap().player;
        let mut skeleton = Skeleton::new(&player);
        let idle = player.motions[Clip::Idle as usize].at(0.0);
        skeleton.stand(player.avatar.as_ref().unwrap(), &idle);
        let places = HURT_BOXES.iter().map(|hurt_box| {
            let bone = player.node(hurt_box.bone).unwrap();
            let center = skeleton.whole(bone) * hurt_box.center;
            (hurt_box.bone, center, center.distance(hurt_box.standing))
        });
        let wrong: Vec<_> = places.filter(|(.., away)| *away > 0.01).collect();
        assert!(wrong.is_empty(), "{wrong:.3?}");
    }

    #[test]
    #[ignore = "reads the original's files"]
    fn the_figures_can_be_read() {
        let read = read().unwrap();
        assert_eq!(read.items.len(), 14);
        assert_eq!(read.effects.len(), Fx::Money as usize + 1);
        assert_eq!(read.pieces.len(), 10);
        assert_eq!(read.wardrobe.len(), 78);
        // Seven crates and the rags.
        assert_eq!(read.stock.len(), 8);
        assert_eq!(read.showroom.len(), 1);
        let parts = read.meshes.iter();
        assert!(parts.filter(|part| part.is_tinted).count() >= 78);
        // Bat, bomb, pipe, stick, ball of fire, crab, the buckles of the backpacks and three
        // hats, each hat also with the logo of a brand. Then three kinds of wood on each of six
        // crates, and two of the rags.
        let parts = read.meshes.iter();
        let in_relief = parts.filter(|part| read.looks[part.material].needs_tangents());
        assert_eq!(in_relief.clone().count(), 19 + 6 * 3 + 2);
        let mut meshes = in_relief.map(|part| &part.mesh);
        assert!(meshes.all(|mesh| mesh.contains_attribute(Mesh::ATTRIBUTE_TANGENT)));
        assert_eq!(read.player.motions.len(), Clip::Dance as usize + 1);
        assert_eq!(read.crab.node_motions.len(), 10);
        let mut swing = [Transform::IDENTITY];
        read.swing.show(20.0 / 60.0, &mut swing);
        let place = Vec3::new(-0.847, 0.0, -0.709);
        assert!(swing[0].translation.distance(place) < 1e-2, "{swing:?}");
        let avatar = read.player.avatar.as_ref().unwrap();
        check_stored_body(avatar);

        // Whoever stands still has the soles on the ground, 1.9 m below the middle that the
        // others send.
        let idle = &read.player.motions[0].poses[0];
        let stand = avatar.stand(idle);
        assert!((stand.hips.translation.y + 0.85).abs() < 0.15, "{stand:?}");
    }
}
