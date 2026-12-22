//! A map as `importers/import_map.py` writes it: read, prepared and put into the world.
//!
//! Preparing a map takes up to a few seconds and needs nothing of the world. Online play does
//! it in another thread while the loading screen shows.

use super::{
    import::{ensure_map_imported, maps_dir},
    paint::{Look, Paint, Textures, build_mesh, parse, read_vectors},
};
use bevy::{asset::RenderAssetUsages, ecs::system::SystemParam, prelude::*};
use fps_controller::{
    online::{
        level::{BuiltLevel, Level, OfMap, PartKind, Parts, Piece},
        map::MapFacts,
        modes::{blocks::Slab, stage::StageOpen, tiles::Tile},
        things::{Target, Usable},
    },
    settings::{GameSettings, NoDynamicShadow},
};
use serde::Deserialize;
use std::{collections::HashMap, fs, io, path::Path};

#[derive(Deserialize)]
struct BatchData {
    #[serde(flatten)]
    paint: Paint,
    count: usize,
    #[serde(default)]
    part: Option<usize>,
    /// Texture widths and heights per second.
    #[serde(default)]
    scroll: Option<Vec2>,
    /// Gets an outline when a player can use it.
    #[serde(default)]
    usable: bool,
}

#[derive(Deserialize)]
struct LightData {
    #[serde(rename = "type")]
    kind: u32,
    pos: Vec3,
    dir: Vec3,
    color: [f32; 3],
    intensity: f32,
    range: f32,
    shadows: bool,
    /// Its shadows only show the way of the slab in Death From Above.
    below_slab: bool,
}

/// What a wall of light looks like while the stage is open.
#[derive(Deserialize)]
struct PartData {
    #[serde(default)]
    open: Option<Paint>,
}

#[derive(Deserialize)]
struct SceneData {
    id: u32,
    name: String,
    category: String,
    spawn: Vec3,
    ambient: [f32; 3],
    sky: [f32; 3],
    lights: Vec<LightData>,
    batches: Vec<BatchData>,
    #[serde(default)]
    parts: Vec<PartData>,
}

struct Batch {
    mesh: Mesh,
    look: Look,
    part: Option<usize>,
    scroll: Option<Vec2>,
    usable: bool,
}

/// A map that only has to be put into the world.
pub struct LoadedMap {
    pub id: u32,
    pub name: String,
    pub category: String,
    pub spawn: Vec3,
    pub sky: Color,
    ambient: Color,
    lights: Vec<LightData>,
    textures: Vec<Image>,
    batches: Vec<Batch>,
    /// The other look of a part.
    open_looks: Vec<(usize, Look)>,
    level: BuiltLevel,
}

/// One mesh of a part.
struct PartMesh {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
    usable: bool,
}

/// What every copy of a part looks like.
#[derive(Resource, Default)]
struct PartLooks {
    meshes: Vec<Vec<PartMesh>>,
    /// Another material for parts that change it.
    open: HashMap<usize, Handle<StandardMaterial>>,
}

/// A texture that runs over its surface.
#[derive(Component)]
struct Scroll(Vec2);

/// One half of a sun whose shadows come and go. Unity can make a shadow lighter, Bevy cannot,
/// so one light casts it and gets brighter while another one without shadows gets darker.
#[derive(Component)]
struct FadingSun {
    illuminance: f32,
    casts: bool,
}

#[derive(SystemParam)]
pub struct MapAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    images: ResMut<'w, Assets<Image>>,
}

/// Reads a map, and imports it before if that has not happened yet. `report` gets the share
/// that is done.
pub fn load(id: u32, report: impl Fn(f32)) -> io::Result<LoadedMap> {
    let folder = ensure_map_imported(id)?;
    let text = fs::read_to_string(folder.join("scene.json"))?;
    let scene: SceneData = parse(&text)?;
    let level: Level = parse(&text)?;
    let corners = read_corners(&folder)?;
    let vertices: Vec<[f32; 8]> = read_vectors(&folder.join("vertices.bin"))?;

    let mut textures = Textures::new(maps_dir().join("textures"));
    let mut batches = Vec::new();
    let mut rest = &vertices[..];
    for data in scene.batches {
        let Some((mine, others)) = rest.split_at_checked(data.count) else {
            return Err(io::Error::other(format!("level{id} has too few vertices")));
        };
        rest = others;
        report(1.0 - rest.len() as f32 / vertices.len() as f32);
        if mine.is_empty() {
            continue;
        }
        let look = Look::new(&data.paint, &mut textures);
        let corners = (0..u32::try_from(mine.len()).unwrap_or(0)).collect();
        let mut mesh = build_mesh(mine, corners, look.has_normal_map());
        if data.usable {
            // The outline is made out of it.
            mesh.asset_usage = RenderAssetUsages::default();
        }
        batches.push(Batch {
            mesh,
            look,
            part: data.part,
            scroll: data.scroll,
            usable: data.usable,
        });
    }
    let open_looks = scene.parts.iter().enumerate();
    let open_looks = open_looks
        .filter_map(|(part, data)| Some((part, data.open.as_ref()?)))
        .map(|(part, paint)| (part, Look::new(paint, &mut textures)))
        .collect();
    let srgb = |[red, green, blue]: [f32; 3]| Color::srgb(red, green, blue);
    Ok(LoadedMap {
        id: scene.id,
        name: scene.name,
        category: scene.category,
        spawn: scene.spawn,
        sky: srgb(scene.sky),
        ambient: srgb(scene.ambient),
        lights: scene.lights,
        textures: textures.images,
        batches,
        open_looks,
        level: level.build(&corners),
    })
}

/// The ground of a map and what the rules know about it, without its looks.
pub fn load_ground(id: u32) -> io::Result<BuiltLevel> {
    let (level, corners) = read_level(id)?;
    Ok(level.build(&corners))
}

/// Only what the rules of an online game need to know about a map that is built elsewhere.
pub fn load_facts(id: u32) -> io::Result<BuiltLevel> {
    let (level, corners) = read_level(id)?;
    Ok(level.without_ground().build(&corners))
}

fn read_level(id: u32) -> io::Result<(Level, Vec<Vec3>)> {
    let folder = ensure_map_imported(id)?;
    let level = parse(&fs::read_to_string(folder.join("scene.json"))?)?;
    Ok((level, read_corners(&folder)?))
}

/// The corners of the triangles that players can stand on.
fn read_corners(folder: &Path) -> io::Result<Vec<Vec3>> {
    let corners = read_vectors(&folder.join("colliders.bin"))?;
    Ok(corners.into_iter().map(Vec3::from_array).collect())
}

impl LoadedMap {
    /// Puts everything into the world. It all has the marker [`OfMap`].
    pub fn spawn(self, commands: &mut Commands, assets: &mut MapAssets) {
        let images: Vec<Handle<Image>> = self
            .textures
            .into_iter()
            .map(|image| assets.images.add(image))
            .collect();
        let mut looks = PartLooks::default();
        for batch in self.batches {
            let mesh = assets.meshes.add(batch.mesh);
            let material = batch.look.add(&images, &mut assets.materials);
            if let Some(part) = batch.part {
                if looks.meshes.len() <= part {
                    looks.meshes.resize_with(part + 1, Vec::new);
                }
                looks.meshes[part].push(PartMesh {
                    mesh,
                    material,
                    usable: batch.usable,
                });
                continue;
            }
            let mut entity = commands.spawn((OfMap, Mesh3d(mesh), MeshMaterial3d(material)));
            if let Some(speed) = batch.scroll {
                entity.insert(Scroll(speed));
            }
        }
        for (part, look) in self.open_looks {
            let look = look.add(&images, &mut assets.materials);
            looks.open.insert(part, look);
        }
        commands.insert_resource(looks);
        commands.insert_resource(GlobalAmbientLight {
            color: self.ambient,
            brightness: 460.0,
            ..default()
        });
        spawn_lights(commands, &self.lights);
        self.level.spawn(commands);
    }
}

fn spawn_lights(commands: &mut Commands, lights: &[LightData]) {
    for light in lights {
        let [red, green, blue] = light.color;
        let color = Color::srgb(red, green, blue);
        let mut entity = commands.spawn(OfMap);
        match light.kind {
            1 => {
                let direction = light.dir.normalize_or(Vec3::new(-0.3, -0.8, -0.5));
                let place =
                    Transform::from_translation(-direction * 40.0).looking_at(Vec3::ZERO, Vec3::Y);
                let illuminance = (light.intensity * 4500.0).clamp(1500.0, 9000.0);
                let sun = DirectionalLight {
                    color,
                    illuminance,
                    shadow_maps_enabled: light.shadows,
                    ..default()
                };
                entity.insert((sun, place));
                if light.below_slab {
                    let half = |casts| FadingSun { illuminance, casts };
                    entity.insert(half(false));
                    let dark = DirectionalLight {
                        illuminance: 0.0,
                        ..sun
                    };
                    commands.spawn((OfMap, dark, place, half(true)));
                    continue;
                }
            }
            2 => {
                entity.insert((
                    PointLight {
                        color,
                        intensity: (light.intensity * 180_000.0).clamp(20_000.0, 2_000_000.0),
                        range: light.range.max(10.0),
                        shadow_maps_enabled: light.shadows,
                        ..default()
                    },
                    Transform::from_translation(light.pos),
                ));
            }
            _ => {}
        }
        if !light.shadows {
            entity.insert(NoDynamicShadow);
        }
    }
    if !lights.iter().any(|light| light.kind == 1) {
        commands.spawn((
            OfMap,
            DirectionalLight {
                illuminance: 4500.0,
                shadow_maps_enabled: true,
                ..default()
            },
            Transform::from_xyz(30.0, 50.0, 30.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
    }
}

/// Takes a map out of the world again.
pub fn clear(commands: &mut Commands, entities: &Query<Entity, With<OfMap>>) {
    for entity in entities {
        commands.entity(entity).try_despawn();
    }
    commands.insert_resource(Parts::default());
    commands.insert_resource(MapFacts::default());
    commands.insert_resource(PartLooks::default());
}

/// Hangs the meshes on every new piece of the map.
fn dress_pieces(
    mut commands: Commands,
    looks: Res<PartLooks>,
    parts: Res<Parts>,
    pieces: Query<(Entity, &Piece), Added<Piece>>,
) {
    for (entity, piece) in &pieces {
        let Some(meshes) = looks.meshes.get(piece.0) else {
            continue;
        };
        let target = parts.kind(piece.0).and_then(target_of);
        commands.entity(entity).with_children(|children| {
            for part in meshes {
                let mut mesh = children.spawn((
                    Mesh3d(part.mesh.clone()),
                    MeshMaterial3d(part.material.clone()),
                ));
                if let Some(target) = target.filter(|_| part.usable) {
                    mesh.insert(Usable(target));
                }
            }
        });
    }
}

/// What a player uses with a part.
fn target_of(part: PartKind) -> Option<Target> {
    match part {
        PartKind::Object { id } => Some(Target::Object(id)),
        PartKind::StageButton { index } => Some(Target::StageButton(index)),
        _ => None,
    }
}

/// `MaterialOffset`: rails, ground and water that run along.
fn scroll_textures(
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    surfaces: Query<(&Scroll, &MeshMaterial3d<StandardMaterial>)>,
) {
    for (scroll, material) in &surfaces {
        if let Some(mut material) = materials.get_mut(&material.0) {
            let offset = scroll.0 * (time.elapsed_secs_f64() % 1000.0) as f32;
            material.uv_transform.translation = offset.fract();
        }
    }
}

type Painted = (With<Mesh3d>, With<MeshMaterial3d<StandardMaterial>>);

/// The tiles of Tile Drive show the colour of the team that has walked over them last.
fn paint_tiles(
    mut commands: Commands,
    facts: Res<MapFacts>,
    looks: Res<PartLooks>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut colors: Local<HashMap<usize, Handle<StandardMaterial>>>,
    tiles: Query<(&Tile, &Piece, &Children), Changed<Tile>>,
    meshes: Query<Entity, Painted>,
) {
    if facts.is_changed() {
        colors.clear();
    }
    for (tile, piece, children) in &tiles {
        let plain = looks.meshes.get(piece.0).and_then(|meshes| meshes.first());
        let color = tile
            .team
            .and_then(|team| facts.team_colors.get(team).map(|color| (team, color)));
        let material = match color {
            Some((team, &[red, green, blue])) => colors
                .entry(team)
                .or_insert_with(|| materials.add(Color::srgb(red, green, blue)))
                .clone(),
            None => match plain {
                Some(plain) => plain.material.clone(),
                None => continue,
            },
        };
        for child in children.iter().filter_map(|child| meshes.get(child).ok()) {
            commands
                .entity(child)
                .insert(MeshMaterial3d(material.clone()));
        }
    }
}

/// The walls of light around the stage are green for whoever may come in.
fn paint_force_fields(
    mut commands: Commands,
    open: Res<StageOpen>,
    looks: Res<PartLooks>,
    pieces: Query<(Ref<Piece>, &Children)>,
    meshes: Query<Entity, Painted>,
) {
    for (piece, children) in &pieces {
        let Some(green) = looks.open.get(&piece.0) else {
            continue;
        };
        if !open.is_changed() && !looks.is_changed() {
            continue;
        }
        let red = looks.meshes.get(piece.0).and_then(|meshes| meshes.first());
        let material = if open.0 {
            green
        } else if let Some(red) = red {
            &red.material
        } else {
            continue;
        };
        for child in children.iter().filter_map(|child| meshes.get(child).ok()) {
            commands
                .entity(child)
                .insert(MeshMaterial3d(material.clone()));
        }
    }
}

/// The slab of Death From Above has a shadow on its way down.
fn fade_shadows(
    slabs: Query<&Slab>,
    settings: Res<GameSettings>,
    mut suns: Query<(&FadingSun, &mut DirectionalLight)>,
) {
    let shadow = slabs.iter().map(Slab::shadow).fold(0.0, f32::max);
    for (sun, mut light) in &mut suns {
        let share = if sun.casts { shadow } else { 1.0 - shadow };
        light.illuminance = sun.illuminance * share;
        light.shadow_maps_enabled = sun.casts && shadow > 0.0 && settings.shadow_quality > 0;
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<PartLooks>().add_systems(
        Update,
        (
            dress_pieces,
            ApplyDeferred,
            (
                paint_tiles,
                paint_force_fields,
                scroll_textures,
                fade_shadows,
            ),
        )
            .chain(),
    );
}
