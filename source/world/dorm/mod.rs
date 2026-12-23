pub mod board;
mod button;
mod hud;
mod round;
use crate::{
    light::{self, Lamp, LitMaterial, lit},
    lobby::is_online,
    map::{
        import::has_format,
        paint::{Look, Paint, Paints, Textures, build_mesh, read_vectors},
        viewpoint,
    },
    ui::writing::WritingSystems,
};
use avian3d::prelude::*;
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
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
/// The lights of the scene (`level2`): the grey of the ambient light, a sun without shadows, and a
/// lamp below the ceiling.
const AMBIENT: f32 = 0.773_584_9;
const SUN: Vec3 = Vec3::new(1., 0.956_862_75, 0.839_215_7);
const SUN_INTENSITY: f32 = 0.4;
const TO_SUN: Vec3 = Vec3::new(0., 0.767, 0.6415);
const LAMP: Lamp = Lamp {
    color: Vec3::splat(0.2),
    range: 150.,
};
const LAMP_PLACE: Vec3 = Vec3::new(1., 5.267_067, 5.5);
/// The grey of a snowball (its material "White").
const SNOW: f32 = 0.952_830_2;

/// Marker for all entities owned by the winter Dorm scene so `OnExit(AppMode::Dorm)` cleans up cleanly.
#[derive(Component)]
pub struct DormEntity;

/// `FORMAT` in the importer.
const FORMAT: u32 = 2;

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
    #[serde(flatten)]
    paint: Paint,
    role: Role,
    /// Vertices of an object are seen from its own place.
    object: Option<Object>,
    count: usize,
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
struct Dorm(PathBuf, Scene, Vec<[f32; 8]>);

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
    let vertices = read_vectors(&dest.join("vertices.bin"))?;
    if vertices.len() != scene.batches.iter().map(|b| b.count).sum::<usize>() {
        return Err(io::Error::other("Incomplete dorm cache"));
    }
    app.insert_resource(Dorm(dest, scene, vertices))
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
        let steps = if viewpoint::install(app) {
            picture.into_configs()
        } else {
            preview.into_configs()
        };
        app.add_systems(
            PostUpdate,
            steps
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
    mut images: ResMut<Assets<Image>>,
    mut paints: Paints,
) {
    let Dorm(folder, scene, vertices) = &*dorm;
    collision(&mut commands, scene);
    let mut textures = Textures::new(folder.join("textures"));
    let looks = scene.batches.iter();
    let looks: Vec<_> = looks
        .map(|batch| Look::new(&batch.paint, &mut textures))
        .collect();
    let textures: Vec<_> = textures.images.into_iter().map(|i| images.add(i)).collect();
    let mut rest = vertices.iter().copied();
    for (batch, look) in scene.batches.iter().zip(looks) {
        let mine: Vec<_> = rest.by_ref().take(batch.count).collect();
        let corners = (0..batch.count as u32).collect();
        let mut mesh = build_mesh(&mine, corners, look.needs_tangents());
        if batch.object.is_some() {
            // The outline of a thing is made out of its mesh.
            mesh.asset_usage = RenderAssetUsages::default();
        }
        let mut entity = commands.spawn((DormEntity, batch.role, Mesh3d(meshes.add(mesh))));
        look.add(&textures, &mut paints).put_on(&mut entity);
        if let Some(object) = &batch.object {
            entity.insert((
                Usable(Target::Object(object.id)),
                Transform::from_translation(object.position)
                    .with_rotation(object.rotation.normalize()),
            ));
            if batch.role == Role::Button {
                entity.insert(Depth::default());
            }
        }
    }
    commands.insert_resource(light::ambient(Vec3::splat(AMBIENT)));
    commands.spawn((
        DormEntity,
        Role::Lamp,
        light::sun(SUN, SUN_INTENSITY, 0.),
        Transform::default().looking_to(-TO_SUN, Vec3::Y),
    ));
    commands.spawn((
        DormEntity,
        Role::Lamp,
        LAMP,
        Transform::from_translation(LAMP_PLACE),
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

/// The frame of a preview with `--from` in which it takes its picture.
const PICTURE: u32 = 357;
/// So many frames the camera of a preview stands somewhere before it takes a picture.
const SETTLING: u32 = 22;

/// Where the recording's camera stood after 7.5, 12.5, 18.5, 19.5 and 0 seconds: the frame from
/// which on ours stands there, the name of the picture, the place, and yaw and pitch in degrees.
/// They were found with more than 700 features that our picture shares with a frame of the
/// recording. Half of those lie within 0.4 pixels of 1920.
const VIEWS: [(u32, &str, [f32; 3], f32, f32); 5] = [
    (202, "bunks", [20.549, -15.193, 17.512], -174.17, -6.146),
    (232, "door", [-2.927, -16.365, -17.351], -21.967, -3.956),
    (262, "ceiling", [12.355, -10.043, -23.856], 165.686, 16.95),
    (292, "screen", [10.76, -13.199, -8.411], -0.113, 9.052),
    (335, "dorm", [-24.996, -16.367, 14.887], -58.67, -1.148),
];

/// All that a preview with `--from` does.
fn picture(mut frame: Local<u32>, mut commands: Commands, mut exit: MessageWriter<AppExit>) {
    *frame += 1;
    if *frame == PICTURE {
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk("target/dorm.png"));
    } else if *frame == PICTURE + 30 {
        exit.write(AppExit::Success);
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
    for (start, name, position, yaw, pitch) in VIEWS {
        if (start..start + 30).contains(&*frame) {
            **camera = viewpoint::place(position, yaw, pitch);
            if *frame == start + SETTLING {
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(format!("target/{name}.png")));
            }
        }
    }
    let tick = frame.saturating_sub(112);
    if tick == 245 {
        println!("visible {}", visible.iter().filter(|v| v.get()).count());
        println!(
            "Dorm player {:?}, grounded {}",
            player.0.0, player.1.grounded
        );
    }
    // Where the recording's camera stood after 15 seconds, on its way from the snow.
    if (265..=294).contains(&tick) {
        **camera = viewpoint::place([-12.169, -16.366, -28.244], 145.788, 6.497);
    }
    // Exercise the same interaction path as live input, only in preview mode.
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
    snow: Handle<LitMaterial>,
    ready: bool,
    carrying: bool,
}

fn props(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<LitMaterial>>,
    online: Option<Res<Online>>,
) {
    commands.insert_resource(match online {
        Some(_) => Board::default(),
        None => Board::alone(false),
    });
    let ball = meshes.add(Sphere::new(0.21).mesh().ico(1).unwrap());
    let snow = mats.add(lit(StandardMaterial {
        base_color: Color::srgb(SNOW, SNOW, SNOW),
        perceptual_roughness: 1.,
        ..default()
    }));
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
