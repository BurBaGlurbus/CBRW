//! A map as `importers/import_map.py` writes it: read, prepared and put into the world.
//!
//! Preparing a map takes up to a few seconds and needs nothing of the world. Online play does
//! it in another thread while the loading screen shows.

use super::{
    air::{self, Air, AirData},
    canvas::CanvasData,
    grass::{self, Grass, GrassMaterial, Meadow},
    import::{ensure_map_imported, maps_dir},
    paint::{Coat, Look, Paint, Paints, Surface, Textures, build_mesh, parse, read_vectors},
    screen::{self, Screen, ScreenData},
    shield,
    sky::{self, Skies, Sky, SkyData},
    sounds, water,
};
use crate::{
    light::{self, Fog, Lamp, LitMaterial},
    shadow::{FarShadows, SharpShadow},
};
use bevy::{
    asset::RenderAssetUsages, ecs::system::SystemParam, light::NotShadowCaster, prelude::*,
};
use fps_controller::online::{
    level::{BuiltLevel, Level, MadeOf, OfMap, PartKind, Parts, Piece},
    map::MapFacts,
    modes::{blocks::Slab, stage::StageOpen, tiles::Tile},
    things::{Target, Usable},
};
use serde::Deserialize;
use std::{collections::HashMap, fs, io, path::Path};

#[derive(Deserialize)]
struct BatchData {
    /// That of its material.
    #[serde(default)]
    name: String,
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
    #[serde(default)]
    shadowless: bool,
}

/// `LightType` of Unity. No map has another kind that shines.
const DIRECTIONAL: u32 = 1;
/// Metres to a sun that is only computed like a lamp, and how far it reaches.
const FAR_AWAY: f32 = 1e5;
const EVERYWHERE: f32 = 1e9;

#[derive(Deserialize)]
struct LightData {
    #[serde(rename = "type")]
    kind: u32,
    pos: Vec3,
    dir: Vec3,
    color: Vec3,
    intensity: f32,
    range: f32,
    /// How much of its light its shadows take away.
    shadow: f32,
    /// Whether the edges of its shadows are soft.
    is_soft: bool,
    /// Its shadows only show the way of the slab in Death From Above.
    below_slab: bool,
}

impl LightData {
    fn brightness(&self) -> f32 {
        self.intensity * self.color.element_sum()
    }
}

/// All maps with fog have the same kind, which gets thicker with the square of the distance.
#[derive(Deserialize)]
struct FogData {
    color: Vec3,
    density: f32,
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
    ambient: Vec3,
    sky: Option<SkyData>,
    fog: Option<FogData>,
    lights: Vec<LightData>,
    far_shadows: bool,
    batches: Vec<BatchData>,
    #[serde(default)]
    parts: Vec<PartData>,
    grass: Option<Grass>,
    #[serde(default)]
    air: AirData,
    #[serde(default)]
    canvases: CanvasData,
    #[serde(default)]
    screens: Vec<ScreenData>,
    #[serde(default)]
    sounds: Vec<sounds::SoundData>,
}

struct Batch {
    number: usize,
    name: String,
    mesh: Mesh,
    look: Look,
    part: Option<usize>,
    scroll: Option<Vec2>,
    usable: bool,
    shadowless: bool,
}

/// A map that only has to be put into the world.
pub struct LoadedMap {
    pub id: u32,
    pub name: String,
    pub category: String,
    pub spawn: Vec3,
    ambient: Vec3,
    sky: Option<Sky>,
    fog: Option<Fog>,
    lights: Vec<LightData>,
    far_shadows: bool,
    textures: Vec<Image>,
    batches: Vec<Batch>,
    /// The other look of a part.
    open_looks: Vec<(usize, Look)>,
    grass: Option<Meadow>,
    air: Air,
    canvases: CanvasData,
    screens: Vec<(Screen, Transform)>,
    level: BuiltLevel,
    sounds: Vec<sounds::MapSound>,
}

/// One mesh of a part.
struct PartMesh {
    mesh: Handle<Mesh>,
    coat: Coat,
    usable: bool,
    shadowless: bool,
}

/// What every copy of a part looks like.
#[derive(Resource, Default)]
struct PartLooks {
    meshes: Vec<Vec<PartMesh>>,
    /// Another material for parts that change it.
    open: HashMap<usize, Coat>,
}

/// The materials of the map, for what weapons break out of it.
#[derive(Resource, Default)]
pub struct Walls(HashMap<usize, Surface>);

impl Walls {
    pub fn coat(&self, MadeOf(number): MadeOf) -> Option<&Coat> {
        self.0.get(&number).map(|surface| &surface.coat)
    }

    pub fn surfaces(&self) -> impl Iterator<Item = &Surface> {
        self.0.values()
    }
}

/// A texture that runs over its surface.
#[derive(Component)]
struct Scroll(Vec2);

/// A sun whose shadows come and go.
#[derive(Component)]
struct FadingSun;

#[derive(SystemParam)]
pub struct MapAssets<'w> {
    pub meshes: ResMut<'w, Assets<Mesh>>,
    pub paints: Paints<'w>,
    pub images: ResMut<'w, Assets<Image>>,
    pub skies: Skies<'w>,
    grasses: ResMut<'w, Assets<GrassMaterial>>,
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
    for (number, data) in scene.batches.into_iter().enumerate() {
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
        let mut mesh = build_mesh(mine, corners, look.needs_tangents());
        if data.usable {
            // The outline is made out of it.
            mesh.asset_usage = RenderAssetUsages::default();
        }
        batches.push(Batch {
            number,
            name: data.name,
            mesh,
            look,
            part: data.part,
            scroll: data.scroll,
            usable: data.usable,
            shadowless: data.shadowless,
        });
    }
    let open_looks = scene.parts.iter().enumerate();
    let open_looks = open_looks
        .filter_map(|(part, data)| Some((part, data.open.as_ref()?)))
        .map(|(part, paint)| (part, Look::new(paint, &mut textures)))
        .collect();
    let grass = scene.grass.map(|grass| Meadow::load(grass, &folder));
    let fog = |fog: FogData| Fog {
        color: fog.color,
        density: fog.density,
    };
    let screens = scene.screens.into_iter();
    let screens = screens.filter_map(|screen| screen.read(&folder)).collect();
    Ok(LoadedMap {
        id: scene.id,
        name: scene.name,
        category: scene.category,
        spawn: scene.spawn,
        ambient: scene.ambient,
        sky: scene.sky.map(Sky::from),
        fog: scene.fog.map(fog),
        lights: scene.lights,
        far_shadows: scene.far_shadows,
        air: scene.air.prepare(&mut textures),
        canvases: scene.canvases,
        screens,
        textures: textures.images,
        batches,
        open_looks,
        grass: grass.transpose()?,
        level: level.build(&corners),
        sounds: sounds::prepare(scene.sounds),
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
    /// Lamps will only shine on what is made of these materials.
    pub fn keep_lamps_to(&mut self, materials: &[&str]) {
        for batch in &mut self.batches {
            if !materials.contains(&batch.name.as_str()) {
                batch.look.hide_from_lamps();
            }
        }
    }

    /// Puts everything into the world. It all has the marker [`OfMap`].
    pub fn spawn(self, commands: &mut Commands, assets: &mut MapAssets) {
        spawn_lights(commands, &self.lights);
        if self.far_shadows {
            commands.spawn((OfMap, FarShadows));
        }
        self.spawn_unlit(commands, assets);
    }

    /// The same without the lights, for somebody who has others.
    pub fn spawn_unlit(self, commands: &mut Commands, assets: &mut MapAssets) {
        let images: Vec<Handle<Image>> = self
            .textures
            .into_iter()
            .map(|image| assets.images.add(image))
            .collect();
        let mut looks = PartLooks::default();
        let mut walls = Walls::default();
        for batch in self.batches {
            let mesh = assets.meshes.add(batch.mesh);
            let cover = batch.look.cover();
            let coat = batch.look.add(&images, &mut assets.paints);
            let surface = Surface {
                coat: coat.clone(),
                cover,
            };
            walls.0.insert(batch.number, surface);
            if let Some(part) = batch.part {
                if looks.meshes.len() <= part {
                    looks.meshes.resize_with(part + 1, Vec::new);
                }
                looks.meshes[part].push(PartMesh {
                    mesh,
                    coat,
                    usable: batch.usable,
                    shadowless: batch.shadowless,
                });
                continue;
            }
            let mut entity = commands.spawn((OfMap, Mesh3d(mesh)));
            coat.put_on(&mut entity);
            if let Some(speed) = batch.scroll {
                entity.insert(Scroll(speed));
            }
            if batch.shadowless {
                entity.insert(NotShadowCaster);
            }
        }
        for (part, look) in self.open_looks {
            looks
                .open
                .insert(part, look.add(&images, &mut assets.paints));
        }
        if let Some(grass) = self.grass {
            let sun = brightest_sun(&self.lights);
            let sun = sun.map_or(Vec3::ZERO, |sun| sun.color * sun.intensity);
            let lights = [sun, self.ambient];
            grass.spawn(commands, &mut assets.meshes, &mut assets.grasses, lights);
        }
        self.air
            .spawn(OfMap, commands, &assets.meshes, &images, &mut assets.paints);
        self.canvases.spawn(commands, assets);
        screen::spawn(commands, self.screens);
        commands.insert_resource(looks);
        commands.insert_resource(walls);
        commands.insert_resource(light::ambient(self.ambient));
        if let Some(fog) = self.fog {
            commands.spawn((OfMap, fog));
        }
        if let Some(sky) = self.sky {
            sky.spawn(commands, assets);
        }
        self.level.spawn(commands);
        sounds::spawn(commands, self.sounds);
    }
}

/// The original computes this sun at every pixel, and everything else at the corners of meshes.
fn brightest_sun(lights: &[LightData]) -> Option<&LightData> {
    let suns = lights.iter().filter(|light| light.kind == DIRECTIONAL);
    suns.max_by(|a, b| a.brightness().total_cmp(&b.brightness()))
}

fn spawn_lights(commands: &mut Commands, lights: &[LightData]) {
    let sun = brightest_sun(lights);
    if let Some(sun) = sun {
        let light = light::sun(sun.color, sun.intensity, sun.shadow);
        let direction = sun.dir.normalize_or(Vec3::NEG_Y);
        let place = Transform::default().looking_to(direction, Vec3::Y);
        let mut entity = commands.spawn((OfMap, light, place));
        if sun.below_slab {
            entity.insert(FadingSun);
        }
        if !sun.is_soft {
            entity.insert(SharpShadow);
        }
    }
    for light in lights {
        if sun.is_some_and(|sun| std::ptr::eq(sun, light)) {
            continue;
        }
        let (place, range) = match light.kind {
            DIRECTIONAL => (-light.dir * FAR_AWAY, EVERYWHERE),
            _ => (light.pos, light.range),
        };
        let color = light.color * light.intensity;
        let lamp = Lamp { color, range };
        commands.spawn((OfMap, lamp, Transform::from_translation(place)));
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
    commands.insert_resource(Walls::default());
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
                let mut mesh = children.spawn(Mesh3d(part.mesh.clone()));
                part.coat.put_on(&mut mesh);
                if let Some(target) = target.filter(|_| part.usable) {
                    mesh.insert(Usable(target));
                }
                if part.shadowless {
                    mesh.insert(NotShadowCaster);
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
    mut materials: ResMut<Assets<LitMaterial>>,
    surfaces: Query<(&Scroll, &MeshMaterial3d<LitMaterial>)>,
) {
    let seconds = (time.elapsed_secs_f64() % 1000.0) as f32;
    for (scroll, material) in &surfaces {
        if let Some(mut material) = materials.get_mut(&material.0) {
            material.base.uv_transform.translation = (scroll.0 * seconds).fract();
        }
    }
}

/// The tiles of Tile Drive show the colour of the team that has walked over them last. Nothing
/// else about them changes (`Tile.OnTriggerEnter` `0x1446B80`).
fn paint_tiles(
    mut commands: Commands,
    facts: Res<MapFacts>,
    looks: Res<PartLooks>,
    mut materials: ResMut<Assets<LitMaterial>>,
    mut colors: Local<HashMap<usize, Coat>>,
    tiles: Query<(&Tile, &Piece, &Children), Changed<Tile>>,
    meshes: Query<Entity, With<Mesh3d>>,
) {
    if facts.is_changed() {
        colors.clear();
    }
    for (tile, piece, children) in &tiles {
        let plain = looks.meshes.get(piece.0).and_then(|meshes| meshes.first());
        let color = tile
            .team
            .and_then(|team| facts.team_colors.get(team).map(|color| (team, color)));
        let Some(plain) = plain else {
            continue;
        };
        let coat = match color {
            Some((team, &color)) => colors
                .entry(team)
                .or_insert_with(|| painted(&plain.coat, color, &mut materials)),
            None => &plain.coat,
        };
        for child in children.iter().filter_map(|child| meshes.get(child).ok()) {
            coat.put_on(&mut commands.entity(child));
        }
    }
}

/// The same surface in another colour.
fn painted(coat: &Coat, color: [f32; 3], materials: &mut Assets<LitMaterial>) -> Coat {
    let Coat::Plain(plain) = coat else {
        return coat.clone();
    };
    let Some(mut material) = materials.get(plain).cloned() else {
        return coat.clone();
    };
    material.base.base_color = Color::srgb_from_array(color);
    Coat::Plain(materials.add(material))
}

/// The walls of light around the stage are green for whoever may come in.
fn paint_force_fields(
    mut commands: Commands,
    open: Res<StageOpen>,
    looks: Res<PartLooks>,
    pieces: Query<(Ref<Piece>, &Children)>,
    meshes: Query<Entity, With<Mesh3d>>,
) {
    for (piece, children) in &pieces {
        let Some(green) = looks.open.get(&piece.0) else {
            continue;
        };
        if !open.is_changed() && !looks.is_changed() {
            continue;
        }
        let red = looks.meshes.get(piece.0).and_then(|meshes| meshes.first());
        let coat = if open.0 {
            green
        } else if let Some(red) = red {
            &red.coat
        } else {
            continue;
        };
        for child in children.iter().filter_map(|child| meshes.get(child).ok()) {
            coat.put_on(&mut commands.entity(child));
        }
    }
}

/// The slab of Death From Above has a shadow on its way down. Without any strength it is not drawn
/// at all (`shadow/mod.rs`).
fn fade_shadows(slabs: Query<&Slab>, mut suns: Query<&mut DirectionalLight, With<FadingSun>>) {
    let shadow = slabs.iter().map(Slab::shadow).fold(0.0, f32::max);
    for mut sun in &mut suns {
        if sun.color.alpha() != shadow {
            sun.color.set_alpha(shadow);
        }
    }
}

pub fn install(app: &mut App) {
    air::install(app);
    grass::install(app);
    screen::install(app);
    shield::install(app);
    sky::install(app);
    sounds::install(app);
    water::install(app);
    app.init_resource::<PartLooks>();
    app.init_resource::<Walls>().add_systems(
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

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<LitMaterial>();
        app
    }

    #[test]
    fn textures_run_along_their_surfaces() {
        let step = TimeUpdateStrategy::ManualDuration(Duration::from_millis(200));
        let mut app = app();
        app.insert_resource(step)
            .add_systems(Update, scroll_textures);
        let mut materials = app.world_mut().resource_mut::<Assets<LitMaterial>>();
        let material = materials.add(light::lit(StandardMaterial::default()));
        let speed = Vec2::new(0.0, 0.5);
        app.world_mut()
            .spawn((Scroll(speed), MeshMaterial3d(material.clone())));
        for _ in 0..4 {
            app.update();
        }
        let world = app.world();
        let way = speed * world.resource::<Time>().elapsed_secs();
        assert!(way.y > 0.2 && way.y < 1.0);
        let material = world.resource::<Assets<LitMaterial>>().get(&material);
        assert_eq!(material.unwrap().base.uv_transform.translation, way);
    }

    fn light(kind: u32, intensity: f32, shadow: f32) -> LightData {
        LightData {
            kind,
            pos: Vec3::X,
            dir: Vec3::NEG_Z,
            color: Vec3::new(1.0, 0.5, 0.0),
            intensity,
            range: 8.0,
            shadow,
            is_soft: true,
            below_slab: false,
        }
    }

    #[test]
    fn only_the_brightest_sun_is_computed_at_every_pixel() {
        let mut app = app();
        let lights = [light(1, 0.1, 1.0), light(1, 0.5, 0.25), light(2, 2.0, 1.0)];
        spawn_lights(&mut app.world_mut().commands(), &lights);
        app.world_mut().flush();
        let world = app.world_mut();
        let mut suns = world.query::<(&DirectionalLight, &Transform, Has<SharpShadow>)>();
        let (sun, place, is_sharp) = suns.single(world).unwrap();
        assert_eq!(sun.color, Color::srgba(0.5, 0.25, 0.0, 0.25));
        assert!(!is_sharp);
        assert!(place.forward().distance(Vec3::NEG_Z) < 1e-6);
        let mut lamps = world.query::<(&Lamp, &Transform)>();
        let lamps: Vec<_> = lamps.iter(world).collect();
        assert_eq!(lamps.len(), 2);
        // The other sun stands far behind where its light comes from.
        assert_eq!(lamps[0].1.translation, Vec3::Z * FAR_AWAY);
        assert_eq!(lamps[1].1.translation, Vec3::X);
        assert_eq!(
            (lamps[1].0.color, lamps[1].0.range),
            (Vec3::new(2.0, 1.0, 0.0), 8.0)
        );
    }

    #[test]
    fn the_sun_over_a_slab_has_no_shadows_of_its_own() {
        let mut app = app();
        app.add_systems(Update, fade_shadows);
        let above = LightData {
            is_soft: false,
            below_slab: true,
            ..light(1, 0.5, 1.0)
        };
        spawn_lights(&mut app.world_mut().commands(), &[above]);
        app.update();
        let world = app.world_mut();
        let mut suns = world.query_filtered::<&DirectionalLight, With<SharpShadow>>();
        let sun = suns.single(world).unwrap();
        // The strength is where other colours have their opacity.
        assert_eq!(sun.color, Color::srgba(0.5, 0.25, 0.0, 0.0));
    }

    #[test]
    fn a_painted_tile_only_changes_its_colour() {
        let mut app = app();
        let mut materials = app.world_mut().resource_mut::<Assets<LitMaterial>>();
        let mut plain = light::lit(StandardMaterial::default());
        plain.base.perceptual_roughness = 0.25;
        plain.extension.is_dull = true;
        let plain = Coat::Plain(materials.add(plain));
        let Coat::Plain(red) = painted(&plain, [1.0, 0.0, 0.0], &mut materials) else {
            panic!("another material");
        };
        let red = materials.get(&red).unwrap();
        assert_eq!(red.base.base_color, Color::srgb(1.0, 0.0, 0.0));
        assert!(red.base.perceptual_roughness == 0.25 && red.extension.is_dull);
    }
}
