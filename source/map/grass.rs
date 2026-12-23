//! The grass of Desert and Plains.
//!
//! The original keeps a point for each tuft, and its shader ("Custom/Grass Geometry Shader 3")
//! grows up to four blades out of each of them, anew for every picture. Here they grow once, while
//! the map loads, and `grass_wind.wesl` only does what changes: the wind, the player who pushes the
//! blades aside, and that there are fewer of them far away.

use super::paint::read_vectors;
use bevy::{
    asset::{RenderAssetUsages, embedded_asset},
    camera::{primitives::Aabb, visibility::NoAutoAabb},
    math::Vec3Swizzles,
    mesh::{
        Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexFormat,
    },
    pbr::{MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};
use fps_controller::{
    online::{level::OfMap, own::Absent},
    player::controller::FpsController,
};
use serde::Deserialize;
use std::{array, collections::BTreeMap, f32::consts::TAU, io, path::Path};

/// Blades of a tuft.
const BLADES: usize = 4;
/// A blade has two corners at each of these steps, and its tip above them.
const STEPS: usize = 5;
const CORNERS: usize = 2 * STEPS + 1;
/// The lowest step is narrower than the others: a stalk.
const STALK: f32 = 0.3;

/// The player pushes blades aside by this much at most, and their tips farther
/// (`grass_wind.wesl`).
const PUSHED: f32 = 0.8;
const PUSHED_TIP: f32 = 1.5;

/// Shader time runs at a twentieth of a second (`_Time.x`).
const SLOWNESS: f64 = 20.0;
/// The wind is the same again after this much: ten turns of its fast waves and one of the slow.
const ROUND: f64 = 20.0 * std::f64::consts::PI;

/// Metres. The tufts of such a square are one mesh, so that nobody draws what is out of sight.
const SQUARE: f32 = 32.0;

/// The foot of the tuft that a corner belongs to.
const TUFT: MeshVertexAttribute =
    MeshVertexAttribute::new("Tuft", 907_311_422, VertexFormat::Float32x3);
/// The number of its blade, and how far up the blade it is.
const STEP: MeshVertexAttribute =
    MeshVertexAttribute::new("Step", 907_311_423, VertexFormat::Float32x2);

/// What the material of the grass says (`importers/map_grass.py`), in Unity's axes.
#[derive(Deserialize, Clone)]
pub struct Grass {
    /// Where the object with all the tufts stands.
    place: Vec3,
    height: f32,
    width: f32,
    /// Tufts are lower than `height` by up to this share.
    uneven: f32,
    /// How far from the middle of its tuft the first blade stands.
    spread: f32,
    /// How far the tips lean over, and how late the blades begin to.
    lean: f32,
    bend: f32,
    /// The first metres with all blades, and then the way on which they get fewer.
    full_until: f32,
    thinning: f32,
    wind_speed: f32,
    wind_strength: f32,
    /// The player pushes away what is nearer than this, and how hard.
    reach: f32,
    push: f32,
    /// How much of the light of the sky there is.
    ambient: f32,
    bottom: Vec3,
    top: Vec3,
}

/// One corner of a blade, seen from the foot of its tuft.
#[derive(Debug, Clone, Copy)]
struct Corner {
    place: Vec3,
    /// 0 at the foot of the blade and 1 at its tip.
    up: f32,
}

/// The usual "random" number of shaders. Only the place decides about it. Graphics cards do not
/// agree about the sine, so the grass of the original looks a little different on each of them.
fn random(place: Vec3) -> f32 {
    let angle = place.dot(Vec3::new(12.9898, 78.233, 53.539));
    let number = f64::from(angle).sin() as f32 * 43758.547;
    number - number.floor()
}

/// Turns around an axis that leans back a little, (0, 1, -0.1), as if it were one metre long.
fn turn(angle: f32) -> Mat3 {
    let (sin, cos) = angle.sin_cos();
    let rest = 1.0 - cos;
    Mat3::from_cols(
        Vec3::new(cos, -0.1 * sin, -sin),
        Vec3::new(0.1 * sin, 1.0, -0.1 * rest),
        Vec3::new(sin, -0.1 * rest, 0.01 * rest + cos),
    )
}

impl Grass {
    /// A blade of a tuft while nothing moves it.
    fn blade(&self, tuft: Vec3, number: usize) -> [Corner; CORNERS] {
        let luck = random(tuft);
        let height = self.height * luck.clamp(1.0 - self.uneven, 1.0 + self.uneven);
        let lean = self.lean * random(tuft.yyz());
        let turn = turn(TAU * luck + number as f32);
        let ahead = self.spread * (1.0 - number as f32 / BLADES as f32);
        array::from_fn(|corner| {
            let step = corner / 2;
            let up = step as f32 / STEPS as f32;
            let width = self.width * if step == 0 { STALK } else { 1.0 - up };
            let side = if corner % 2 == 0 { width } else { -width };
            let place = Vec3::new(side, height * up, ahead + lean * up.powf(self.bend));
            Corner {
                place: turn * place,
                up,
            }
        })
    }

    /// The blades of some tufts, and the box that they never leave.
    fn grow(&self, tufts: &[Vec3]) -> (Mesh, Aabb) {
        let count = tufts.len() * BLADES * CORNERS;
        let mut corners = Vec::with_capacity(count);
        let mut feet = Vec::with_capacity(count);
        let mut steps = Vec::with_capacity(count);
        let mut triangles = Vec::with_capacity(tufts.len() * BLADES * 3 * (CORNERS - 2));
        for &tuft in tufts {
            for number in 0..BLADES {
                let first = corners.len() as u32;
                for corner in self.blade(tuft, number) {
                    corners.push(mirrored(tuft + corner.place));
                    feet.push(mirrored(tuft));
                    steps.push([number as f32, corner.up]);
                }
                let last = first + CORNERS as u32 - 2;
                triangles.extend((first..last).flat_map(|at| [at, at + 1, at + 2]));
            }
        }

        let gust = 3.0 * self.wind_strength;
        let aside = PUSHED * PUSHED_TIP + gust;
        let sway = Vec3::new(aside, PUSHED, aside);
        let least = corners.iter().copied().reduce(Vec3::min);
        let most = corners.iter().copied().reduce(Vec3::max);
        let bounds = Aabb::from_min_max(
            least.unwrap_or_default() - sway,
            most.unwrap_or_default() + sway,
        );
        let mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_indices(Indices::U32(triangles))
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners)
        .with_inserted_attribute(TUFT, feet)
        .with_inserted_attribute(STEP, steps);
        (mesh, bounds)
    }
}

/// Bevy's z points the other way. The blades are seen from both sides, so nothing else changes.
fn mirrored(place: Vec3) -> Vec3 {
    place.with_z(-place.z)
}

/// Grass that only has to be put into the world.
pub struct Meadow {
    grass: Grass,
    squares: Vec<(Mesh, Aabb)>,
}

impl Meadow {
    pub fn load(grass: Grass, folder: &Path) -> io::Result<Self> {
        let mut squares: BTreeMap<_, Vec<Vec3>> = BTreeMap::new();
        for tuft in read_vectors(&folder.join("grass.bin"))? {
            let tuft = Vec3::from_array(tuft);
            let square = (tuft.xz() / SQUARE).floor().as_ivec2();
            squares.entry(square.to_array()).or_default().push(tuft);
        }
        let squares = squares.values().map(|tufts| grass.grow(tufts)).collect();
        Ok(Self { grass, squares })
    }

    /// Both lights are as the original writes them.
    pub fn spawn(
        self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<GrassMaterial>,
        [sun, sky]: [Vec3; 2],
    ) {
        let grass = &self.grass;
        let material = materials.add(GrassMaterial {
            wind_speed: f64::from(grass.wind_speed),
            numbers: Numbers {
                bottom: grass.bottom,
                full_until: grass.full_until,
                top: grass.top,
                thinning: grass.thinning,
                sun,
                wind_strength: grass.wind_strength,
                sky: sky * grass.ambient,
                push: grass.push,
                player: Vec3::ZERO,
                reach: grass.reach,
                wind: 0.0,
            },
        });
        for (mesh, bounds) in self.squares {
            commands.spawn((
                OfMap,
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material.clone()),
                Transform::from_translation(mirrored(grass.place)),
                bounds,
                NoAutoAabb,
            ));
        }
    }
}

/// `Grass` in `grass_wind.wesl`.
#[derive(ShaderType, Debug, Clone)]
struct Numbers {
    bottom: Vec3,
    full_until: f32,
    top: Vec3,
    thinning: f32,
    sun: Vec3,
    wind_strength: f32,
    sky: Vec3,
    push: f32,
    player: Vec3,
    reach: f32,
    /// How far the waves of the wind have come.
    wind: f32,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct GrassMaterial {
    #[uniform(0)]
    numbers: Numbers,
    wind_speed: f64,
}

impl Material for GrassMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://CBRW/map/grass.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/map/grass.wesl".into()
    }

    /// Draws the shadows too.
    fn prepass_vertex_shader() -> ShaderRef {
        "embedded://CBRW/map/grass_depth.wesl".into()
    }

    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let corners = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            TUFT.at_shader_location(1),
            STEP.at_shader_location(2),
        ])?;
        descriptor.vertex.buffers = vec![corners];
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// `ShaderInteractor.Update` tells the grass where the player of this PC is, and nobody tells it
/// when that player is gone.
fn move_grass(
    time: Res<Time>,
    players: Query<&Transform, (With<FpsController>, Without<Absent>)>,
    mut materials: ResMut<Assets<GrassMaterial>>,
) {
    let player = players.iter().next().map(|body| body.translation);
    for (_, material) in materials.iter_mut() {
        let wind = time.elapsed_secs_f64() / SLOWNESS * material.wind_speed;
        material.numbers.wind = (wind % ROUND) as f32;
        if let Some(player) = player {
            material.numbers.player = player;
        }
    }
}

/// Modules that other shaders import have to be there before them, and to stay.
#[derive(Resource)]
struct Library(#[expect(dead_code, reason = "keeps it loaded")] Handle<Shader>);

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "grass_wind.wesl");
    embedded_asset!(app, "source", "grass_depth.wesl");
    embedded_asset!(app, "source", "grass.wesl");
    let library = app
        .world()
        .resource::<AssetServer>()
        .load("embedded://CBRW/map/grass_wind.wesl");
    app.insert_resource(Library(library))
        .add_plugins(MaterialPlugin::<GrassMaterial>::default())
        .add_systems(Update, move_grass);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{effect::picture::studio::Studio, light, shadow};
    use fps_controller::settings::GameSettings;

    /// The material "DesertGrass".
    fn desert() -> Grass {
        Grass {
            place: Vec3::new(-5.452916, 0.312_794_7, 50.255_06),
            height: 2.0,
            width: 0.25,
            uneven: 0.15,
            spread: 1.0,
            lean: 0.38,
            bend: 2.0,
            full_until: 40.0,
            thinning: 100.0,
            wind_speed: 50.0,
            wind_strength: 0.05,
            reach: 5.0,
            push: 1.0,
            ambient: 0.4,
            bottom: Vec3::new(1.0, 0.877_417_45, 0.702_830_2),
            top: Vec3::new(1.0, 1.0, 0.551_886_8),
        }
    }

    /// Two tufts of Desert and some corners of their first and last blades, as the original's
    /// compiled shader computes them.
    #[test]
    fn blades_grow_as_in_the_original() {
        type Places = [(usize, usize, [f32; 3]); 8];
        let tufts: [([f32; 3], Places); 2] = [
            (
                [46.111_05, 0.687_205_3, -112.837_326],
                [
                    (0, 0, [-0.1727, -0.1988, -0.9679]),
                    (0, 1, [-0.0234, -0.2003, -0.9826]),
                    (0, 5, [0.0432, 0.4762, -1.1393]),
                    (0, 10, [-0.1233, 1.483, -1.4001]),
                    (3, 0, [0.0641, 0.0003, 0.253]),
                    (3, 1, [-0.0858, -0.0003, 0.2465]),
                    (3, 5, [-0.1643, 0.6793, 0.2572]),
                    (3, 10, [-0.022, 1.7, 0.3374]),
                ],
            ),
            (
                [-36.991_726, 0.687_205_3, -69.667_09],
                [
                    (0, 0, [-0.9872, -0.1176, -0.1638]),
                    (0, 1, [-0.9499, -0.1322, -0.3091]),
                    (0, 5, [-1.0292, 0.5364, -0.4745]),
                    (0, 10, [-1.3344, 1.5492, -0.4979]),
                    (3, 0, [0.2597, -0.0223, 0.028]),
                    (3, 1, [0.2022, -0.0085, 0.1666]),
                    (3, 5, [0.267, 0.6764, 0.2069]),
                    (3, 10, [0.5799, 1.6718, 0.0733]),
                ],
            ),
        ];
        for (tuft, corners) in tufts {
            for (number, corner, wanted) in corners {
                let found = desert().blade(tuft.into(), number)[corner];
                let distance = found.place.distance(wanted.into());
                assert!(
                    distance < 2e-4,
                    "{number} {corner}: {found:?} is not {wanted:?}"
                );
                assert_eq!(found.up, (corner / 2) as f32 / 5.0);
            }
        }
    }

    #[test]
    fn a_square_holds_all_its_blades() {
        let grass = desert();
        let tufts = [Vec3::new(3.0, 0.5, -7.0), Vec3::new(20.0, 2.0, -30.0)];
        let (mesh, bounds) = grass.grow(&tufts);
        assert_eq!(mesh.count_vertices(), 2 * 4 * 11);
        // Nine triangles for each blade.
        assert_eq!(mesh.indices().map(Indices::len), Some(2 * 4 * 9 * 3));

        let (least, most) = (bounds.min(), bounds.max());
        for tuft in tufts {
            for number in 0..BLADES {
                for corner in grass.blade(tuft, number) {
                    // z is mirrored, and there is room for the wind.
                    let place = mirrored(tuft + corner.place);
                    let room = Vec3::new(1.3, 0.79, 1.3);
                    assert!((place - room).cmpgt(least.into()).all());
                    assert!((place + room).cmplt(most.into()).all());
                }
            }
        }
    }

    fn plant(world: &mut World, grass: Grass, tufts: &[Vec3]) {
        let squares = vec![grass.grow(tufts)];
        let meadow = Meadow { grass, squares };
        world.resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
            world.resource_scope(|world, mut materials: Mut<Assets<GrassMaterial>>| {
                let light = [Vec3::splat(0.5), Vec3::splat(0.9)];
                meadow.spawn(&mut world.commands(), &mut meshes, &mut materials, light);
            });
        });
        world.flush();
    }

    /// A blade that does not say where it was a picture ago makes everything around it black.
    #[test]
    #[ignore = "needs a graphics card"]
    fn grass_is_smeared_like_the_ground_around_it() {
        const WALL: f32 = 0.3;
        let mut studio = Studio::furnished([250, 141], |app| {
            app.insert_resource(GameSettings {
                motion_blur: true,
                ambient_occlusion: false,
                anti_aliasing: 0,
                ..default()
            });
            light::install(app);
            shadow::install(app);
            install(app);
        });
        let grass = Grass {
            place: Vec3::ZERO,
            wind_speed: 0.0,
            ..desert()
        };
        let places = (-8..=8).flat_map(|x| [6, 7, 8].map(|z| IVec3::new(x, -1, z)));
        let tufts: Vec<Vec3> = places.map(|place| place.as_vec3()).collect();
        plant(studio.world(), grass, &tufts);
        let wall = Transform::from_xyz(0.0, 0.0, -12.0);
        studio.place(Rectangle::new(100.0, 100.0), wall, WALL);
        let look = |studio: &mut Studio, turn: f32| {
            let eye = Transform::from_rotation(Quat::from_rotation_y(turn));
            studio.aim(eye, default());
        };
        let written = |picture: Vec<[f32; 4]>| -> Vec<Vec3> {
            let colors = picture.iter().map(|&[red, green, blue, _]| {
                let shown = Color::linear_rgb(red, green, blue).to_srgba();
                Vec3::new(shown.red, shown.green, shown.blue)
            });
            colors.collect()
        };
        look(&mut studio, 0.0);
        let still = written(studio.look());
        let turning = written(studio.look_after(|studio| look(studio, 0.05)));
        let turned = written(studio.look());
        for (name, picture) in [
            ("still", &still),
            ("turning", &turning),
            ("turned", &turned),
        ] {
            let grass = picture.iter().filter(|color| color.x > WALL + 0.1).count();
            // The feet of the blades are darkest, and brighter than the wall.
            let dark = picture
                .iter()
                .filter(|color| !(color.min_element() > WALL - 0.01));
            let dark = dark.count();
            println!(
                "{name}: {grass} of {} are grass, {dark} dark",
                picture.len()
            );
            assert!(grass > 3000, "{name}: only {grass} are grass");
            assert_eq!(dark, 0, "{name}");
        }
        let smeared = turning.iter().zip(&turned);
        let smeared = smeared.filter(|(one, other)| one.distance(**other) > 0.1);
        let smeared = smeared.count();
        println!("{smeared} are smeared");
        assert!(smeared > 1000, "only {smeared} are smeared");
    }

    #[test]
    fn grass_follows_the_wind_and_the_player() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<GrassMaterial>()
            .add_systems(Update, move_grass);
        plant(app.world_mut(), desert(), &[Vec3::ZERO]);
        let numbers = |app: &App| {
            let materials = app.world().resource::<Assets<GrassMaterial>>();
            let (_, material) = materials.iter().next().unwrap();
            material.numbers.clone()
        };
        app.update();
        assert_eq!(numbers(&app).player, Vec3::ZERO);
        assert!(numbers(&app).sky.abs_diff_eq(Vec3::splat(0.36), 1e-6));

        let controller = FpsController::new(&default());
        let place = Vec3::new(4.0, 5.0, 6.0);
        let body = (controller, Transform::from_translation(place));
        let player = app.world_mut().spawn(body).id();
        app.update();
        assert_eq!(numbers(&app).player, place);

        // The wind comes back to where it was after 25 seconds.
        let time = app.world().resource::<Time>().elapsed_secs_f64();
        let wind = numbers(&app).wind;
        assert!((f64::from(wind) - time * 2.5).abs() < 1e-4);

        // The grass remembers where a player was who is dead now.
        app.world_mut().entity_mut(player).insert(Absent::default());
        let mut transform = app.world_mut().get_mut::<Transform>(player).unwrap();
        transform.translation = Vec3::ZERO;
        app.update();
        assert_eq!(numbers(&app).player, place);
    }
}
