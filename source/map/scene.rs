//! A map as `importers/import_map.py` writes it: read, prepared and put into the world.
//!
//! Preparing a map takes up to a few seconds and needs nothing of the world. Online play does
//! it in another thread while the loading screen shows.

use super::import::{ensure_map_imported, maps_dir};
use bevy::{
    asset::RenderAssetUsages,
    ecs::system::SystemParam,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
    render::render_resource::{Extent3d, Face, TextureDimension, TextureFormat},
};
use fps_controller::{
    online::{
        level::{BuiltLevel, Level, OfMap, Parts, Piece},
        map::MapFacts,
        modes::{stage::StageOpen, tiles::Tile},
    },
    settings::NoDynamicShadow,
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{collections::HashMap, fs, io, path::Path};

/// Colour and texture of one batch of triangles.
#[derive(Deserialize, Clone)]
struct Paint {
    color: [f32; 4],
    glow: [f32; 3],
    gloss: f32,
    metallic: f32,
    alpha_mode: String,
    texture: Option<(String, u32, u32)>,
    normal: Option<(String, u32, u32)>,
}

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

/// A material whose textures are still numbers.
struct Look {
    material: StandardMaterial,
    texture: Option<usize>,
    normal: Option<usize>,
}

struct Batch {
    mesh: Mesh,
    look: Look,
    part: Option<usize>,
    scroll: Option<Vec2>,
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

/// The mesh of a part and its material.
type PartMesh = (Handle<Mesh>, Handle<StandardMaterial>);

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

#[derive(SystemParam)]
pub struct MapAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    images: ResMut<'w, Assets<Image>>,
}

/// Reads the textures of a map. Several maps share the files.
#[derive(Default)]
struct Textures {
    images: Vec<Image>,
    known: HashMap<(String, bool), Option<usize>>,
}

impl Textures {
    fn read(&mut self, root: &Path, of: &(String, u32, u32), is_color: bool) -> Option<usize> {
        let (name, width, height) = of;
        let images = &mut self.images;
        let entry = self.known.entry((name.clone(), is_color));
        *entry.or_insert_with(|| {
            let pixels = fs::read(root.join(format!("{name}.rgba"))).ok()?;
            let size = Extent3d {
                width: *width,
                height: *height,
                depth_or_array_layers: 1,
            };
            if pixels.len() != 4 * (*width as usize) * (*height as usize) {
                return None;
            }
            let format = if is_color {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            };
            let usage = RenderAssetUsages::RENDER_WORLD;
            let mut image = Image::new(size, TextureDimension::D2, pixels, format, usage);
            image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                address_mode_u: ImageAddressMode::Repeat,
                address_mode_v: ImageAddressMode::Repeat,
                ..ImageSamplerDescriptor::linear()
            });
            images.push(image);
            Some(images.len() - 1)
        })
    }
}

impl Look {
    fn new(paint: &Paint, textures: &mut Textures, root: &Path) -> Self {
        let [red, green, blue, alpha] = paint.color;
        let [glow_red, glow_green, glow_blue] = paint.glow;
        let alpha_mode = match paint.alpha_mode.as_str() {
            "blend" => AlphaMode::Blend,
            "mask" => AlphaMode::Mask(0.5),
            _ => AlphaMode::Opaque,
        };
        let is_opaque = alpha_mode == AlphaMode::Opaque;
        let mut read = |of: &Option<_>, is_color| {
            let of = of.as_ref()?;
            textures.read(root, of, is_color)
        };
        Self {
            texture: read(&paint.texture, true),
            normal: read(&paint.normal, false),
            material: StandardMaterial {
                base_color: Color::srgba(red, green, blue, alpha),
                flip_normal_map_y: true,
                perceptual_roughness: (1.0 - paint.gloss).clamp(0.12, 1.0),
                metallic: paint.metallic.clamp(0.0, 1.0),
                emissive: LinearRgba::new(glow_red, glow_green, glow_blue, 1.0),
                alpha_mode,
                double_sided: !is_opaque,
                cull_mode: is_opaque.then_some(Face::Back),
                ..default()
            },
        }
    }

    fn add(
        self,
        images: &[Handle<Image>],
        materials: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        let image = |texture: Option<usize>| texture.map(|texture| images[texture].clone());
        materials.add(StandardMaterial {
            base_color_texture: image(self.texture),
            normal_map_texture: image(self.normal),
            ..self.material
        })
    }
}

/// The floats of a file, in groups.
fn read_vectors<const N: usize>(file: &Path) -> io::Result<Vec<[f32; N]>> {
    let bytes = fs::read(file)?;
    let (words, _) = bytes.as_chunks();
    let floats: Vec<f32> = words.iter().map(|word| f32::from_le_bytes(*word)).collect();
    Ok(floats.as_chunks().0.to_vec())
}

/// Each vertex is a position, a normal and a place in the texture.
fn build_mesh(vertices: &[[f32; 8]], has_normal_map: bool) -> Mesh {
    let count = u32::try_from(vertices.len()).unwrap_or(0);
    let positions: Vec<_> = vertices.iter().map(|v| [v[0], v[1], v[2]]).collect();
    let normals: Vec<_> = vertices.iter().map(|v| [v[3], v[4], v[5]]).collect();
    let uvs: Vec<_> = vertices.iter().map(|v| [v[6], v[7]]).collect();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_indices(Indices::U32((0..count).collect()))
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    if has_normal_map {
        let _ = mesh.generate_tangents();
    }
    mesh
}

fn parse<T: DeserializeOwned>(text: &str) -> io::Result<T> {
    serde_json::from_str(text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// Reads a map, and imports it before if that has not happened yet.
pub fn load(id: u32) -> io::Result<LoadedMap> {
    let folder = ensure_map_imported(id)?;
    let text = fs::read_to_string(folder.join("scene.json"))?;
    let scene: SceneData = parse(&text)?;
    let level: Level = parse(&text)?;
    let corners: Vec<Vec3> = read_vectors(&folder.join("colliders.bin"))?
        .into_iter()
        .map(Vec3::from_array)
        .collect();
    let vertices: Vec<[f32; 8]> = read_vectors(&folder.join("vertices.bin"))?;

    let root = maps_dir().join("textures");
    let mut textures = Textures::default();
    let mut batches = Vec::new();
    let mut rest = &vertices[..];
    for data in scene.batches {
        let Some((mine, others)) = rest.split_at_checked(data.count) else {
            return Err(io::Error::other(format!("level{id} has too few vertices")));
        };
        rest = others;
        if mine.is_empty() {
            continue;
        }
        let look = Look::new(&data.paint, &mut textures, &root);
        batches.push(Batch {
            mesh: build_mesh(mine, look.normal.is_some()),
            look,
            part: data.part,
            scroll: data.scroll,
        });
    }
    let open_looks = scene.parts.iter().enumerate();
    let open_looks = open_looks
        .filter_map(|(part, data)| Some((part, data.open.as_ref()?)))
        .map(|(part, paint)| (part, Look::new(paint, &mut textures, &root)))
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

/// Only what the rules of an online game need to know about a map that is built elsewhere.
pub fn load_facts(id: u32) -> io::Result<BuiltLevel> {
    let folder = ensure_map_imported(id)?;
    let level: Level = parse(&fs::read_to_string(folder.join("scene.json"))?)?;
    let corners: Vec<Vec3> = read_vectors(&folder.join("colliders.bin"))?
        .into_iter()
        .map(Vec3::from_array)
        .collect();
    Ok(level.without_ground().build(&corners))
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
                    looks.meshes.resize(part + 1, Vec::new());
                }
                looks.meshes[part].push((mesh, material));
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
                entity.insert((
                    DirectionalLight {
                        color,
                        illuminance: (light.intensity * 4500.0).clamp(1500.0, 9000.0),
                        shadow_maps_enabled: light.shadows,
                        ..default()
                    },
                    Transform::from_translation(-direction * 40.0).looking_at(Vec3::ZERO, Vec3::Y),
                ));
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
    pieces: Query<(Entity, &Piece), Added<Piece>>,
) {
    for (entity, piece) in &pieces {
        let Some(meshes) = looks.meshes.get(piece.0) else {
            continue;
        };
        commands.entity(entity).with_children(|children| {
            for (mesh, material) in meshes {
                children.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(material.clone())));
            }
        });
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
                Some((_, material)) => material.clone(),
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
        } else if let Some((_, red)) = red {
            red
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

pub fn install(app: &mut App) {
    app.init_resource::<PartLooks>().add_systems(
        Update,
        (
            dress_pieces,
            ApplyDeferred,
            (paint_tiles, paint_force_fields, scroll_textures),
        )
            .chain(),
    );
}
