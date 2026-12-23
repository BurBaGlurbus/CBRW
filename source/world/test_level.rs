//! Diagnostic movement test level with crates, ramps, low ceiling, ice, ladder, and water.

use crate::{
    effect::Grass,
    light::{self, LitMaterial, Mix, Shine, lit},
};
use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::player::controller::{
    FpsController, FpsLook, Ladder, Surface, Water, push_player,
};

/// The light of most maps.
const SUN: Vec3 = Vec3::new(1.0, 0.957, 0.839);
const SUN_INTENSITY: f32 = 0.5;
const AMBIENT: f32 = 0.9434;

pub fn install(app: &mut App) {
    app.insert_resource(light::ambient(Vec3::splat(AMBIENT)))
        .add_systems(Startup, (spawn_level, spawn_hud))
        .add_systems(Update, update_hud);
}

fn spawn_level(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<LitMaterial>>,
) {
    let mut paint = |red, green, blue| materials.add(lit(Color::srgb(red, green, blue).into()));
    let ground_mat = paint(0.55, 0.58, 0.52);
    let box_mat = paint(0.85, 0.45, 0.3);
    let ramp_mat = paint(0.35, 0.5, 0.8);

    let mut solid =
        |commands: &mut Commands, size: Vec3, tf: Transform, mat: Handle<LitMaterial>| {
            commands
                .spawn((
                    Mesh3d(meshes.add(Cuboid::from_size(size))),
                    MeshMaterial3d(mat),
                    tf,
                    RigidBody::Static,
                    Collider::cuboid(size.x, size.y, size.z),
                ))
                .id()
        };

    // Floor.
    let floor = solid(
        &mut commands,
        Vec3::new(200.0, 1.0, 200.0),
        Transform::from_xyz(0.0, -0.5, 0.0),
        ground_mat.clone(),
    );
    commands.entity(floor).insert(Grass);

    // Crates to jump on.
    for (i, h) in [1.0, 2.0, 3.0, 4.5].iter().enumerate() {
        solid(
            &mut commands,
            Vec3::new(3.0, *h, 3.0),
            Transform::from_xyz(-12.0 + i as f32 * 5.0, h * 0.5, -10.0),
            box_mat.clone(),
        );
    }

    // Ramps: 15 deg (walkable), 35 deg (walkable, good for slides), 60 deg (too steep).
    for (i, deg) in [15.0_f32, 35.0, 60.0].iter().enumerate() {
        let len = 20.0;
        let rot = Quat::from_rotation_x(deg.to_radians());
        solid(
            &mut commands,
            Vec3::new(6.0, 0.5, len),
            Transform::from_xyz(
                15.0 + i as f32 * 8.0,
                (len * 0.5) * deg.to_radians().sin() * 0.5,
                -5.0,
            )
            .with_rotation(rot),
            ramp_mat.clone(),
        );
    }

    // A low ceiling to test crouch-blocking.
    solid(
        &mut commands,
        Vec3::new(8.0, 0.5, 8.0),
        Transform::from_xyz(-20.0, 2.6, 10.0),
        box_mat.clone(),
    );
    solid(
        &mut commands,
        Vec3::new(0.5, 2.35, 8.0),
        Transform::from_xyz(-24.0, 1.175, 10.0),
        box_mat.clone(),
    );
    solid(
        &mut commands,
        Vec3::new(0.5, 2.35, 8.0),
        Transform::from_xyz(-16.0, 1.175, 10.0),
        box_mat,
    );

    // Ice ("Ice" tag) and light ice ("IceButNotThatIcy") platforms, 1 m high.
    let ice_mat = paint(0.75, 0.9, 1.0);
    let light_ice_mat = paint(0.6, 0.75, 0.85);
    for (x, surface, mat) in [
        (-9.0, Surface::Ice, ice_mat),
        (1.0, Surface::IceButNotThatIcy, light_ice_mat),
    ] {
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(8.0, 1.0, 30.0))),
            MeshMaterial3d(mat),
            Transform::from_xyz(x, 0.5, 30.0),
            RigidBody::Static,
            Collider::cuboid(8.0, 1.0, 30.0),
            surface,
        ));
    }

    // A 10 m wall with a ladder on its +Z face.
    let wall_mat = paint(0.5, 0.45, 0.4);
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(6.0, 10.0, 1.0))),
        MeshMaterial3d(wall_mat),
        Transform::from_xyz(-30.0, 5.0, -10.0),
        RigidBody::Static,
        Collider::cuboid(6.0, 10.0, 1.0),
    ));
    let ladder_mat = paint(0.6, 0.4, 0.2);
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(1.5, 10.0, 0.1))),
        MeshMaterial3d(ladder_mat),
        Transform::from_xyz(-30.0, 5.0, -9.45),
    ));
    // Trigger volume: origin at its middle, forward (-Z) turned to face +Z, away from the wall.
    commands.spawn((
        Transform::from_xyz(-30.0, 5.0, -9.0).looking_to(Vec3::Z, Vec3::Y),
        Ladder,
        Sensor,
        RigidBody::Static,
        Collider::cuboid(2.0, 10.0, 1.2),
    ));

    // Water pool: a pit with a water trigger inside.
    let water_mat = materials.add(LitMaterial {
        base: StandardMaterial {
            base_color: Color::srgba(0.2, 0.4, 0.9, 0.5),
            alpha_mode: AlphaMode::Premultiplied,
            ..default()
        },
        extension: Shine {
            mix: Mix::Blend,
            ..default()
        },
    });
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(10.0, 6.0, 10.0))),
        MeshMaterial3d(water_mat),
        Transform::from_xyz(30.0, 3.0, 25.0),
        Water,
        Sensor,
        RigidBody::Static,
        Collider::cuboid(10.0, 6.0, 10.0),
    ));

    commands.spawn((
        light::sun(SUN, SUN_INTENSITY, 1.0),
        Transform::from_xyz(10.0, 30.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

#[derive(Component)]
struct Hud;

fn spawn_hud(mut commands: Commands) {
    commands.spawn((
        Hud,
        Text::new(""),
        Node {
            position_type: PositionType::Absolute,
            top: px(10),
            left: px(10),
            ..default()
        },
    ));
}

fn update_hud(
    players: Query<(&LinearVelocity, &FpsController)>,
    mut hud: Single<&mut Text, With<Hud>>,
) {
    let Ok((vel, c)) = players.single() else {
        return;
    };
    let h = Vec2::new(vel.x, vel.z).length();
    hud.0 = format!(
        "speed {:5.2} m/s  (horizontal {:5.2}, vertical {:5.2})\nmax {:4.1}  grounded {}  steep {}  slope {}  {:?}\n\
         surface mode {}  ladder {}  underwater {}\n\
         Click to grab mouse, Esc to release. WASD, Left Shift sprint, Space jump, C crouch/slide.",
        vel.length(),
        h,
        vel.y,
        c.max_speed,
        c.grounded,
        c.on_steep,
        c.on_slope,
        c.stance,
        c.mode,
        c.on_ladder,
        c.underwater
    );
}

/// P: a push like a punch from the front, to try `push_player` and its camera shake.
pub fn test_push(
    keys: Res<ButtonInput<KeyCode>>,
    mut players: Query<(&mut LinearVelocity, &mut FpsController, &FpsLook)>,
) {
    if !keys.just_pressed(KeyCode::KeyP) {
        return;
    }
    for (mut vel, mut c, look) in &mut players {
        let back = Quat::from_rotation_y(look.yaw.to_radians()) * Vec3::Z;
        push_player(&mut vel, &mut c, back * 15.0 + Vec3::Y * 5.0);
    }
}
