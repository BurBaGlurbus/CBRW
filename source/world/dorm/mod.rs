pub mod board;
mod button;
mod hud;
mod round;
use crate::{lobby::is_online, map::import::has_format, ui::writing::WritingSystems};
use avian3d::prelude::*;
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::PrimitiveTopology,
    prelude::*,
    render::{
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        view::screenshot::{Screenshot, save_to_disk},
    },
};
use bevy::{
    pbr::{ExtendedMaterial, MaterialExtension},
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};
use board::Board;
use button::Depth;
use fps_controller::{
    controller::*,
    online::{
        Online,
        things::{Target, Usable},
    },
};
use round::Role;
use serde::Deserialize;
use std::{fs, io, path::PathBuf, process::Command};

pub const SPAWN: Vec3 = Vec3::new(-25., -17.8, 14.57);
pub const YAW: f32 = -59.6;
pub const PITCH: f32 = -0.86;
/// Brightness of the ambient light.
const AMBIENT: f32 = 445.;

/// Marker for all entities owned by the winter Dorm scene so `OnExit(AppMode::Dorm)` cleans up cleanly.
#[derive(Component)]
pub struct DormEntity;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
struct Relief {
    #[texture(100)]
    #[sampler(101)]
    height: Handle<Image>,
    #[uniform(102)]
    params: Vec4,
    /// How much light the lamps throw on the walls next to them, `0..=1`.
    #[uniform(102)]
    spill: f32,
}
impl MaterialExtension for Relief {
    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/world/dorm/surface.wesl".into()
    }
}
type SurfaceMaterial = ExtendedMaterial<StandardMaterial, Relief>;

/// `FORMAT` in the importer.
const FORMAT: u32 = 1;

/// A snow pile or the ready button.
#[derive(Deserialize)]
struct Object {
    /// The number that all computers of an online game know.
    id: i32,
    position: Vec3,
    rotation: Quat,
}
#[derive(Deserialize)]
struct Batch {
    name: String,
    role: Role,
    /// Vertices of an object are seen from its own place.
    object: Option<Object>,
    color: [f32; 3],
    glow: [f32; 3],
    count: usize,
    texture: Option<[u32; 3]>,
    normal: Option<[u32; 3]>,
    height: Option<[u32; 3]>,
    occlusion: Option<[u32; 3]>,
    gloss: f32,
    metallic: f32,
    bump: f32,
    parallax: f32,
    ao: f32,
    specular: f32,
}
#[derive(Deserialize)]
struct Shape {
    name: String,
    role: Role,
    center: [f32; 3],
    axes: [[f32; 3]; 3],
    size: [f32; 3],
    sphere: bool,
}
#[derive(Deserialize)]
struct Solid {
    name: String,
    role: Role,
    vertices: Vec<[f32; 3]>,
    indices: Vec<[u32; 3]>,
}
#[derive(Deserialize)]
struct Scene {
    batches: Vec<Batch>,
    boxes: Vec<Shape>,
    triangles: Vec<Solid>,
}
#[derive(Resource)]
struct Dorm(PathBuf, Scene, Vec<u8>);

pub fn install(app: &mut App) -> io::Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dest = root.join("target/dorm");
    let data = crate::effect::game_data();
    let script = root.join("importers/import_dorm.py");
    let mut changed = script.metadata()?.modified()?;
    for file in [
        "resources.assets",
        "resources.assets.resS",
        "level2",
        "level2.resS",
        "sharedassets0.assets",
        "sharedassets2.assets",
        "sharedassets0.assets.resS",
        "sharedassets2.assets.resS",
    ] {
        let path = data.join(file);
        if path.exists() {
            changed = changed.max(path.metadata()?.modified()?);
        }
    }
    let manifest = dest.join("scene.json");
    if !manifest
        .metadata()
        .and_then(|m| m.modified())
        .is_ok_and(|t| t >= changed)
        || !has_format(&manifest, FORMAT)
        || [
            "vertices.bin",
            "portrait.rgba",
            "snowball.rgba",
            "mono.rgba",
            "atkinson.rgba",
            "48.rgba",
            "53.rgba",
            "54.rgba",
            "55.rgba",
            "61.rgba",
            "62.rgba",
            "66.rgba",
            "64.rgba",
            "65.rgba",
            "68.rgba",
            "185.rgba",
            "159.rgba",
            "214.rgba",
            "341.rgba",
        ]
        .iter()
        .any(|name| !dest.join(name).exists())
    {
        let status = Command::new("uv")
            .args([
                "run",
                "--no-project",
                "--with",
                "UnityPy==1.25.4",
                "--with",
                "numpy",
                "python",
            ])
            .arg(script)
            .arg(data)
            .arg(&dest)
            .status()?;
        if !status.success() {
            return Err(io::Error::other("Dorm import failed"));
        }
    }
    let scene: Scene = serde_json::from_slice(&fs::read(manifest)?)?;
    let vertices = fs::read(dest.join("vertices.bin"))?;
    if vertices.len() != scene.batches.iter().map(|b| b.count * 36).sum::<usize>() {
        return Err(io::Error::other("Incomplete dorm cache"));
    }
    bevy::asset::embedded_asset!(app, "source", "surface.wesl");
    app.add_plugins(MaterialPlugin::<SurfaceMaterial>::default())
        .insert_resource(Dorm(dest, scene, vertices))
        .add_systems(
            OnEnter(crate::AppMode::Dorm),
            (
                hud::spawn.run_if(not(is_online)),
                spawn,
                props,
                board::spawn,
            )
                .chain(),
        )
        .add_systems(OnExit(crate::AppMode::Dorm), despawn_dorm)
        .add_systems(
            Update,
            (round::dress, round::darken, button::press, button::spring)
                .run_if(in_state(crate::AppMode::Dorm)),
        )
        .add_systems(
            PostUpdate,
            board::show
                .after(MovementEvents)
                .before(WritingSystems)
                .run_if(in_state(crate::AppMode::Dorm))
                .run_if(resource_exists_and_changed::<Board>),
        )
        .add_systems(
            Update,
            respawn
                .run_if(in_state(crate::AppMode::Dorm))
                .run_if(not(is_online)),
        )
        .add_systems(
            PostUpdate,
            (interact, hud::update, fly)
                .chain()
                .after(MovementEvents)
                .before(TransformSystems::Propagate)
                // In a lobby the host decides who is ready and who has a snowball.
                .run_if(in_state(crate::AppMode::Dorm))
                .run_if(not(is_online)),
        );
    if std::env::args_os().any(|s| s == "--dorm-preview") {
        app.add_systems(
            PostUpdate,
            preview
                .after(MovementEvents)
                .before(interact)
                .run_if(in_state(crate::AppMode::Dorm)),
        );
    }
    Ok(())
}

fn collision(commands: &mut Commands, scene: &Scene) {
    for s in &scene.boxes {
        // Everybody walks through the snow (the layer "Interact" meets no player).
        if s.name.starts_with("SnowballPile") {
            commands.spawn((
                DormEntity,
                Pile,
                Transform::from_translation(s.center.into()),
            ));
            continue;
        }
        let [x, y, z] = s.size;
        let collider = if s.sphere {
            Collider::sphere(x * 0.5)
        } else {
            Collider::cuboid(x, y, z)
        };
        let axes = Mat3::from_cols_array_2d(&s.axes);
        let mut entity = commands.spawn((
            DormEntity,
            s.role,
            Name::new(s.name.clone()),
            RigidBody::Static,
            collider,
            Transform::from_translation(s.center.into())
                .with_rotation(Quat::from_mat3(&axes).normalize()),
        ));
        if s.name == "Ladder" {
            entity.insert((Sensor, Ladder));
        }
    }
    for s in &scene.triangles {
        let vertices = s.vertices.iter().copied().map(Vec3::from).collect();
        if let Some(collider) =
            fps_controller::controller::build_solid_trimesh(vertices, s.indices.clone())
        {
            commands.spawn((
                DormEntity,
                s.role,
                Name::new(s.name.clone()),
                RigidBody::Static,
                Transform::default(),
                collider,
            ));
        }
    }
}

fn spawn(
    mut commands: Commands,
    dorm: Res<Dorm>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut surfaces: ResMut<Assets<SurfaceMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    collision(&mut commands, &dorm.1);
    let mut floats = dorm
        .2
        .chunks_exact(4)
        .map(|x| f32::from_le_bytes(x.try_into().unwrap()));
    for b in &dorm.1.batches {
        let mut positions = Vec::<[f32; 3]>::with_capacity(b.count);
        let mut normals = Vec::<[f32; 3]>::with_capacity(b.count);
        let mut shades = Vec::<[f32; 4]>::with_capacity(b.count);
        let mut uv = Vec::<[f32; 2]>::with_capacity(b.count);
        for _ in 0..b.count {
            positions.push(std::array::from_fn(|_| floats.next().unwrap()));
            normals.push(std::array::from_fn(|_| floats.next().unwrap()));
            uv.push(std::array::from_fn(|_| floats.next().unwrap()));
            let mut light = floats.next().unwrap();
            // Reduce direct wash on the tiled entrance wall above the sign.
            if b.name == "Tiles" && normals.last().unwrap()[2] > 0.95 {
                light *= 0.73;
            }
            if b.name == "Tiles"
                && positions.last().unwrap()[2] < -28.
                && normals.last().unwrap()[0].abs() > 0.95
            {
                light *= 0.79;
            }
            shades.push([light, light, light, 1.]);
        }
        // The outline of a thing is made out of its mesh.
        let usage = match b.object {
            Some(_) => RenderAssetUsages::default(),
            None => RenderAssetUsages::RENDER_WORLD,
        };
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, usage);
        mesh.insert_indices(bevy::mesh::Indices::U32((0..b.count as u32).collect()));
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, shades);
        let mut load_texture = |[id, width, height]: [u32; 3], normal: bool, ao: bool| {
            let mut img = Image::new_uninit(
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                if normal || ao || matches!(id, 54 | 55 | 66 | 214) {
                    TextureFormat::Rgba8Unorm
                } else {
                    TextureFormat::Rgba8UnormSrgb
                },
                RenderAssetUsages::RENDER_WORLD,
            );
            let mut bytes = fs::read(dorm.0.join(format!("{id}.rgba"))).unwrap();
            if normal {
                // Unity DXT5nm stores tangent X in alpha and Y in green.
                let strength = b.bump * if id == 61 { 0.45 } else { 1. };
                for p in bytes.chunks_exact_mut(4) {
                    let x = (p[3] as f32 / 127.5 - 1.) * strength;
                    let y = (p[1] as f32 / 127.5 - 1.) * strength;
                    let z = (1. - x * x - y * y).max(0.).sqrt();
                    p.copy_from_slice(&[
                        (127.5 * (1. + x)) as u8,
                        (127.5 * (1. + y)) as u8,
                        (127.5 * (1. + z)) as u8,
                        255,
                    ]);
                }
            } else if id == 341 {
                // Restore the broad snow variation lost to mip filtering without
                // increasing the high-frequency normal detail.
                for pixel in bytes.chunks_exact_mut(4) {
                    for (c, center) in pixel.iter_mut().zip([175.5, 194.4, 219.7]) {
                        *c = (center + (*c as f32 - center) * 1.36).round() as u8;
                    }
                }
            } else if ao {
                // Unity mixes occlusion with white at the material's strength.
                for p in bytes.chunks_exact_mut(4) {
                    p[0] = (255. - b.ao * (255. - p[1] as f32)).round() as u8;
                }
            }
            img.data = Some(bytes);
            img.texture_descriptor.mip_level_count = width.max(height).ilog2() + 1;
            img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                anisotropy_clamp: if matches!(id, 159 | 185 | 214 | 341) {
                    2
                } else {
                    8
                },
                lod_min_clamp: if matches!(id, 185 | 341) { 1.85 } else { 0. },
                address_mode_u: ImageAddressMode::Repeat,
                address_mode_v: ImageAddressMode::Repeat,
                ..ImageSamplerDescriptor::linear()
            });
            images.add(img)
        };
        let texture = b.texture.map(|tex| load_texture(tex, false, false));
        let normal_map_texture = b.normal.map(|descriptor| {
            mesh.generate_tangents()
                .expect("Dorm mesh requires UVs for normal mapping");

            load_texture(descriptor, true, false)
        });
        let [r, g, blue] = match b.name.as_str() {
            "Mirror" => [0.515, 0.61, 0.63],
            "Mirror2" => [0.32, 0.44, 0.45],
            "MarblesBlack" => [0.255, 0.241, 0.229],
            "SandSnowBig" => [1.018, 1.014, 0.983],
            "Red" => [0.87, 0.44, 0.365],
            "Green" => [0.25, 0.745, 0.325],
            "Button" => [0.85, 0.09, 0.04],
            "Black" => [0.207, 0.199, 0.195],
            "ScreenMaterial" => [0.012; 3],
            "Tiles" => [0.55, 0.93, 1.115],
            "Brick3" => [1.04, 1.035, 1.02],
            _ if b.height.is_some_and(|map| map[0] == 54) && b.texture.is_none() => [0.735; 3],
            _ => b.color,
        };
        let [er, eg, eb] = b.glow;
        let glow = match b.name.as_str() {
            "White_EmissionLess" => 1.15,
            "Red2 1" => 1.10,
            "Blue 2" => 1.39,
            _ => 1.28,
        };
        let mat = StandardMaterial {
            base_color: Color::srgb(r, g, blue),
            base_color_texture: texture,
            normal_map_texture,
            flip_normal_map_y: true,
            emissive: LinearRgba::rgb(er, eg, eb) * glow,
            perceptual_roughness: (1. - b.gloss).clamp(0.36, 1.),
            reflectance: 0.23 * b.specular,
            metallic: b.metallic,
            occlusion_texture: b.occlusion.map(|map| load_texture(map, false, true)),
            ..default()
        };
        let mut entity = commands.spawn((
            DormEntity,
            b.role,
            Name::new(b.name.clone()),
            Mesh3d(meshes.add(mesh)),
        ));
        if let Some(map) = b.height {
            let extension = Relief {
                height: load_texture(map, false, false),
                params: Vec4::new(
                    b.parallax,
                    f32::from(b.name == "SandSnowBig"),
                    f32::from(b.name == "Tiles"),
                    f32::from(b.name == "MarblesBlack") - f32::from(b.name == "Brick3"),
                ),
                spill: 1.,
            };
            entity.insert(MeshMaterial3d(surfaces.add(ExtendedMaterial {
                base: mat,
                extension,
            })));
        } else {
            entity.insert(MeshMaterial3d(mats.add(mat)));
        }
        if b.name == "Tiles" || b.name == "Brick3" {
            entity.insert(bevy::light::NotShadowCaster);
        }
        if let Some(object) = &b.object {
            entity.insert((
                Usable(Target::Object(object.id)),
                Transform::from_translation(object.position)
                    .with_rotation(object.rotation.normalize()),
            ));
            if b.role == Role::Button {
                entity.insert(Depth::default());
            }
        }
    }
    commands.insert_resource(GlobalAmbientLight {
        brightness: AMBIENT,
        ..default()
    });
    commands.spawn((
        DormEntity,
        Role::Lamp,
        fps_controller::settings::NoDynamicShadow,
        DirectionalLight {
            illuminance: 1680.,
            color: Color::srgb(1., 0.99, 0.98),
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(0., 0.77, 0.64).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        DormEntity,
        Role::Lamp,
        PointLight {
            intensity: 1_900_000.,
            range: 150.,
            radius: 8.,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(1., 5.267, 5.5),
    ));
}

fn despawn_dorm(mut commands: Commands, entities: Query<Entity, With<DormEntity>>) {
    for e in &entities {
        commands.entity(e).despawn();
    }
    commands.remove_resource::<Props>();
}

fn respawn(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<FpsSettings>,
    mut players: Query<(
        &mut Position,
        &mut LinearVelocity,
        &mut FpsLook,
        &mut FpsController,
        &mut Collider,
        &FpsTuning,
    )>,
) {
    for (mut pos, mut vel, mut look, mut c, mut collider, tuning) in &mut players {
        if (!settings.ui_open && keys.just_pressed(KeyCode::KeyR)) || pos.y < -60. {
            pos.0 = SPAWN;
            vel.0 = Vec3::ZERO;
            look.yaw = YAW;
            look.pitch = PITCH;
            *c = FpsController::default();
            *collider = tuning.collider(Stance::Standing);
        }
    }
}

fn preview(
    mut frame: Local<u32>,
    mut camera: Single<&mut Transform, With<FpsCamera>>,
    visible: Query<&ViewVisibility, With<Mesh3d>>,
    mut commands: Commands,
    mut player: Single<(&mut Position, &FpsController, &mut FpsLook)>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    props: Res<Props>,
    mut board: ResMut<Board>,
    thrown: Query<&Snowball>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    if *frame == 292 || *frame == 322 {
        *board = Board::alone(*frame == 292);
    }
    // Preview-only viewpoints fitted to the supplied 7.5, 12.5, 18.5 and
    // 19.5 second frames. Allow the renderer to settle between captures.
    for (start, name, position, yaw, pitch) in [
        (202, "bunks", [20.92, -16.367, 17.09], -177.8_f32, -1.8_f32),
        (232, "door", [-3.599, -16.157, -17.854], -23.948, -4.668),
        (262, "ceiling", [12.299, -9.68, -23.856], -194.108, 16.207),
        (292, "screen", [10.414, -14.014, -8.345], -0.47, 9.924),
    ] {
        if (start..start + 30).contains(&*frame) {
            camera.translation = position.into();
            camera.rotation =
                Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.);
            if *frame == start + 22 {
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(format!("target/{name}.png")));
            }
        }
    }
    let tick = frame.saturating_sub(112);
    if tick == 245 {
        println!(
            "camera {:?}, visible {}",
            camera.translation,
            visible.iter().filter(|v| v.get()).count()
        );
        println!(
            "Dorm player {:?}, grounded {}",
            player.0.0, player.1.grounded
        );
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk("target/dorm.png"));
    }
    // Exercise the same interaction path as live input, only in preview mode.
    // A few centimetres of contact settling beside the snow pile changes
    // how much of the nearby pillar is visible. Hold this comparison pose.
    if (265..=294).contains(&tick) {
        camera.translation = Vec3::new(-17.38, -16.3666, -28.605);
    }
    match tick {
        260 => {
            player.0.0 = Vec3::new(-17.16, -18.0975, -28.61);
            player.2.yaw = 154.64;
            player.2.pitch = 5.1;
            keys.press(KeyCode::KeyE);
        }
        261 | 306 => keys.release(KeyCode::KeyE),
        275 => {
            println!("Second view {:?}", camera.translation);
            assert!(props.carrying);
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk("target/snowball.png"));
        }
        285 => mouse.press(MouseButton::Left),
        286 => {
            mouse.release(MouseButton::Left);
            assert!(!props.carrying && !thrown.is_empty());
        }
        290 => {
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk("target/after-throw.png"));
        }
        295 => player.0.0 = Vec3::new(1., -18., -11.),
        305 => keys.press(KeyCode::KeyE),
        320 => {
            assert!(props.ready);
            println!("Pickup, throw and ready check passed");
            exit.write(AppExit::Success);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    #[test]
    #[ignore = "requires imported Steam Dorm"]
    fn dorm_route() {
        let scene: Scene =
            serde_json::from_slice(&fs::read("target/dorm/scene.json").unwrap()).unwrap();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            bevy::mesh::MeshPlugin,
            PhysicsPlugins::default(),
            FpsControllerPlugin,
        ))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<bevy::input::mouse::AccumulatedMouseMotion>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_millis(10),
        ));
        collision(&mut app.world_mut().commands(), &scene);
        let player = app
            .world_mut()
            .spawn(player_bundle(FpsTuning::default(), SPAWN))
            .id();
        app.world_mut().get_mut::<FpsLook>(player).unwrap().yaw = YAW;
        app.finish();
        app.cleanup();
        for _ in 0..80 {
            app.update();
        }
        let start = app.world().get::<Position>(player).unwrap().0;
        assert!((start.y + 18.0975).abs() < 0.03);
        assert!(app.world().get::<FpsController>(player).unwrap().grounded);
        for key in [KeyCode::KeyW, KeyCode::ShiftLeft] {
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(key);
        }
        for _ in 0..100 {
            app.update();
        }
        let end = app.world().get::<Position>(player).unwrap().0;
        println!("Sprint {:?} -> {:?}", start, end);
        assert!(end.distance(start) > 9. && (end.y - start.y).abs() < 0.05);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyC);
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(
            app.world().get::<FpsController>(player).unwrap().stance,
            Stance::Sliding
        );
        app.world_mut().despawn(player);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
        let climber = app
            .world_mut()
            .spawn(player_bundle(
                FpsTuning::default(),
                Vec3::new(21., -18., -13.4),
            ))
            .id();
        app.world_mut().get_mut::<FpsLook>(climber).unwrap().yaw = -90.;
        for _ in 0..50 {
            app.update();
        }
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        let mut top = -20f32;
        for _ in 0..130 {
            app.update();
            top = top.max(app.world().get::<Position>(climber).unwrap().y);
        }
        println!("Bunk climb y={top}");
        assert!(top > -15.);
    }
}

#[derive(Component)]
struct Pile;
#[derive(Component)]
struct Snowball(Vec3);
#[derive(Component)]
struct Held;

#[derive(Resource)]
struct Props {
    ball: Handle<Mesh>,
    snow: Handle<StandardMaterial>,
    ready: bool,
    carrying: bool,
}

fn props(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    online: Option<Res<Online>>,
) {
    commands.insert_resource(match online {
        Some(_) => Board::default(),
        None => Board::alone(false),
    });
    let ball = meshes.add(Sphere::new(0.21).mesh().ico(1).unwrap());
    let snow = mats.add(Color::srgb(1., 0.99, 0.96));
    commands.spawn((
        DormEntity,
        Held,
        Mesh3d(ball.clone()),
        MeshMaterial3d(snow.clone()),
        Transform::default(),
        Visibility::Hidden,
        bevy::light::NotShadowCaster,
    ));
    commands.insert_resource(Props {
        ball,
        snow,
        ready: false,
        carrying: false,
    });
}

#[allow(clippy::too_many_arguments)]
fn interact(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    settings: Res<FpsSettings>,
    camera: Single<&Transform, With<FpsCamera>>,
    player: Single<&Position, With<FpsController>>,
    piles: Query<&Transform, (With<Pile>, Without<Held>)>,
    mut props: ResMut<Props>,
    mut board: ResMut<Board>,
    mut buttons: Query<&mut Depth>,
    mut hand: Single<(&mut Transform, &mut Visibility), (With<Held>, Without<FpsCamera>)>,
) {
    if !settings.ui_open {
        if keys.just_pressed(KeyCode::KeyR) {
            props.carrying = false;
        }
        if settings.keys.interact.just_pressed(&keys, &mouse) {
            if player.0.distance(Vec3::new(1., -18., -13.86)) < 4.5 {
                props.ready = !props.ready;
                *board = Board::alone(props.ready);
                buttons.iter_mut().for_each(|mut depth| depth.press());
            } else if piles.iter().any(|p| player.0.distance(p.translation) < 4.5) {
                props.carrying = true;
            }
        }
        if props.carrying && settings.keys.left_click.just_pressed(&keys, &mouse) {
            props.carrying = false;
            commands.spawn((
                DormEntity,
                Snowball(camera.forward() * 34.),
                Mesh3d(props.ball.clone()),
                MeshMaterial3d(props.snow.clone()),
                Transform::from_translation(camera.translation),
            ));
        }
    }
    hand.0.translation = camera.transform_point(Vec3::new(0.515, -0.625, -0.66));
    *hand.1 = if props.carrying {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
}

fn fly(
    mut commands: Commands,
    time: Res<Time>,
    spatial: SpatialQuery,
    player: Single<Entity, With<FpsController>>,
    sensors: Query<(), With<Sensor>>,
    mut balls: Query<(Entity, &mut Transform, &mut Snowball)>,
) {
    let dt = time.delta_secs();
    let filter = SpatialQueryFilter::from_excluded_entities([*player]);
    for (id, mut tr, mut ball) in &mut balls {
        ball.0.y -= 9.81 * dt;
        let delta = ball.0 * dt;
        let hit = spatial.cast_ray_predicate(
            tr.translation,
            Dir3::new(ball.0).unwrap(),
            delta.length() + 0.21,
            true,
            &filter,
            &|e| !sensors.contains(e),
        );
        if hit.is_some() || tr.translation.length() > 120. {
            commands.entity(id).despawn();
        } else {
            tr.translation += delta;
        }
    }
}
