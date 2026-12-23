//! Headless simulation checks of the controller's feel numbers.
use avian3d::{collision::collider::contact_query, prelude::*};
use bevy::{prelude::*, time::TimeUpdateStrategy};
use fps_controller::controller::*;
use fps_controller::player::body::Hull;
use fps_controller::shake::ShakePreset;
use std::time::Duration;

fn app() -> (App, Entity) {
    app_at(Vec3::new(0.0, 1.95, 0.0))
}

fn app_at(start: Vec3) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        AssetPlugin::default(),
        bevy::mesh::MeshPlugin,
        physics_plugins(),
        FpsControllerPlugin,
    ))
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<ButtonInput<MouseButton>>()
    .init_resource::<bevy::input::mouse::AccumulatedMouseMotion>()
    .insert_resource(Gravity(Vec3::NEG_Y * 9.81))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
        1.0 / 100.0,
    )));
    app.world_mut().spawn((
        Transform::from_xyz(0.0, -0.5, 0.0),
        RigidBody::Static,
        Collider::cuboid(400.0, 1.0, 400.0),
    ));
    let p = app
        .world_mut()
        .spawn(player_bundle(FpsTuning::default(), start))
        .id();
    app.finish();
    app.cleanup();
    (app, p)
}

fn run(app: &mut App, secs: f32) {
    for _ in 0..(secs * 100.0) as usize {
        app.update();
    }
}

fn press(app: &mut App, k: KeyCode) {
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(k);
}
fn release(app: &mut App, k: KeyCode) {
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(k);
}
fn clear_just(app: &mut App) {
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .clear();
}
fn vel(app: &App, p: Entity) -> Vec3 {
    app.world().get::<LinearVelocity>(p).unwrap().0
}
fn pos(app: &App, p: Entity) -> Vec3 {
    app.world().get::<Position>(p).unwrap().0
}

#[test]
fn feel_numbers() {
    let (mut app, p) = app();
    run(&mut app, 1.0);
    let c = app.world().get::<FpsController>(p).unwrap();
    println!("settled y={:.3} grounded={}", pos(&app, p).y, c.grounded);
    assert!(c.grounded, "should be grounded after settling");

    // Walk forward.
    press(&mut app, KeyCode::KeyW);
    let mut t_to_top = None;
    for i in 0..300 {
        app.update();
        clear_just(&mut app);
        let v = vel(&app, p);
        if t_to_top.is_none() && Vec2::new(v.x, v.z).length() > 6.0 {
            t_to_top = Some(i as f32 / 100.0);
        }
    }
    let walk = vel(&app, p);
    assert!((6.45..=7.4).contains(&walk.xz().length()));
    assert!((0.14..=0.18).contains(&t_to_top.unwrap()));
    println!(
        "walk speed {:.2} (reached 6 m/s after {:?} s)",
        Vec2::new(walk.x, walk.z).length(),
        t_to_top
    );

    // Sprint.
    press(&mut app, KeyCode::ShiftLeft);
    run(&mut app, 3.0);
    let sprint = vel(&app, p);
    assert!((12.95..=13.9).contains(&sprint.xz().length()));
    println!("sprint speed {:.2}", Vec2::new(sprint.x, sprint.z).length());

    // Let go: how fast do we stop?
    release(&mut app, KeyCode::KeyW);
    release(&mut app, KeyCode::ShiftLeft);
    let mut stop_t = None;
    for i in 0..300 {
        app.update();
        if stop_t.is_none() && vel(&app, p).length() < 0.05 {
            stop_t = Some(i as f32 / 100.0);
        }
    }
    println!("stop time from sprint {:?} s", stop_t);
    assert!((0.29..=0.35).contains(&stop_t.unwrap()));

    // Jump from standing.
    let y0 = pos(&app, p).y;
    press(&mut app, KeyCode::Space);
    app.update();
    clear_just(&mut app);
    release(&mut app, KeyCode::Space);
    let mut apex = y0;
    let mut air = 0.0;
    for i in 0..400 {
        app.update();
        apex = apex.max(pos(&app, p).y);
        if i > 20 && app.world().get::<FpsController>(p).unwrap().grounded {
            air = i as f32 / 100.0;
            break;
        }
    }
    println!("jump apex +{:.2} m, airtime {:.2} s", apex - y0, air);
    // 3.48 m in a recording of the original and in its physics engine.
    assert!((3.43..=3.53).contains(&(apex - y0)));
    assert!((0.82..=0.88).contains(&air));

    // Sprint then crouch into a slide.
    press(&mut app, KeyCode::KeyW);
    press(&mut app, KeyCode::ShiftLeft);
    run(&mut app, 3.0);
    let before = vel(&app, p);
    press(&mut app, KeyCode::KeyC);
    let mut peak: f32 = 0.0;
    let mut slid = false;
    for _ in 0..200 {
        app.update();
        let c = app.world().get::<FpsController>(p).unwrap();
        slid |= c.stance == Stance::Sliding;
        peak = peak.max(Vec2::new(vel(&app, p).x, vel(&app, p).z).length());
    }
    assert!(slid && (16.3..=16.55).contains(&peak));
    let c = app.world().get::<FpsController>(p).unwrap();
    println!(
        "slide: before {:.2}, peak {:.2}, after 2s {:.2}, slid={}, stance now {:?}",
        Vec2::new(before.x, before.z).length(),
        peak,
        Vec2::new(vel(&app, p).x, vel(&app, p).z).length(),
        slid,
        c.stance
    );
}

fn hspeed(app: &App, p: Entity) -> f32 {
    let v = vel(app, p);
    Vec2::new(v.x, v.z).length()
}
fn ctrl(app: &App, p: Entity) -> &FpsController {
    app.world().get::<FpsController>(p).unwrap()
}

#[test]
fn holding_jump_does_not_rejump() {
    let (mut app, p) = app();
    run(&mut app, 1.0);
    press(&mut app, KeyCode::Space);
    app.update();
    clear_just(&mut app);
    // Keep holding: the game only jumps on key-down.
    let mut landings = 0;
    let mut was_grounded = ctrl(&app, p).grounded;
    for _ in 0..500 {
        app.update();
        let g = ctrl(&app, p).grounded;
        if g && !was_grounded {
            landings += 1;
        }
        was_grounded = g;
    }
    let y = pos(&app, p).y;
    println!("holding jump: landings {landings}, resting y {y:.3}");
    assert_eq!(landings, 1, "holding Space should produce one landing");
    assert!(
        y < 2.0,
        "should be back on the ground while still holding jump"
    );
}

#[test]
fn ice_surfaces() {
    // The ice is 1 m thick so the speculative contact margin (speed x dt) never
    // reaches the normal floor underneath.
    let (mut app, p) = app_at(Vec3::new(0.0, 3.1, 0.0));
    let ice = app
        .world_mut()
        .spawn((
            Transform::from_xyz(0.0, 0.5, 0.0),
            RigidBody::Static,
            Collider::cuboid(100.0, 1.0, 100.0),
            Surface::Ice,
        ))
        .id();
    run(&mut app, 1.0);
    println!("on ice: mode {}", ctrl(&app, p).mode);
    assert_eq!(ctrl(&app, p).mode, 1);
    press(&mut app, KeyCode::KeyW);
    let mut t6 = None;
    for i in 0..400 {
        app.update();
        if t6.is_none() && hspeed(&app, p) > 6.0 {
            t6 = Some(i as f32 / 100.0);
        }
    }
    println!(
        "ice walk {:.2} m/s, reached 6 m/s after {:?} s",
        hspeed(&app, p),
        t6
    );
    release(&mut app, KeyCode::KeyW);
    let mut stop = None;
    for i in 0..600 {
        app.update();
        if stop.is_none() && vel(&app, p).length() < 0.05 {
            stop = Some(i as f32 / 100.0);
        }
    }
    println!("ice stop time {:?} s", stop);
    app.world_mut().despawn(ice);
}

#[test]
fn ladder_climb() {
    let (mut app, p) = app_at(Vec3::new(0.0, 1.95, 2.0));
    // Wall at z = -1, ladder trigger in front of it facing +Z, origin at its middle (y = 5).
    app.world_mut().spawn((
        Transform::from_xyz(0.0, 5.0, -1.0),
        RigidBody::Static,
        Collider::cuboid(6.0, 10.0, 1.0),
    ));
    app.world_mut().spawn((
        Transform::from_xyz(0.0, 5.0, 0.0).looking_to(Vec3::Z, Vec3::Y),
        Ladder,
        Sensor,
        RigidBody::Static,
        Collider::cuboid(2.0, 10.0, 1.2),
    ));
    run(&mut app, 0.5);
    press(&mut app, KeyCode::KeyW);
    let mut max_vy: f32 = 0.0;
    let mut on_ladder = false;
    for _ in 0..150 {
        app.update();
        max_vy = max_vy.max(vel(&app, p).y);
        on_ladder |= ctrl(&app, p).on_ladder;
    }
    println!(
        "ladder: on_ladder seen {on_ladder}, max climb speed {:.2}, height now {:.2}",
        max_vy,
        pos(&app, p).y
    );
    assert!(on_ladder, "should grab the ladder");
    assert!(pos(&app, p).y > 4.0, "should have climbed");
}

#[test]
fn water_sinks_slowly() {
    let (mut app, p) = app_at(Vec3::new(0.0, 12.0, 0.0));
    app.world_mut().spawn((
        Transform::from_xyz(0.0, 5.0, 0.0),
        Water,
        Sensor,
        RigidBody::Static,
        Collider::cuboid(20.0, 10.0, 20.0),
    ));
    let mut seen = false;
    let mut min_vy: f32 = 0.0;
    for _ in 0..300 {
        app.update();
        seen |= ctrl(&app, p).underwater;
        if ctrl(&app, p).underwater {
            min_vy = min_vy.min(vel(&app, p).y);
        }
    }
    println!(
        "water: underwater seen {seen}, fastest sink in water {:.2} m/s, drag {}",
        min_vy,
        ctrl(&app, p).drag
    );
    assert!(seen);
}

#[test]
fn push_recovers() {
    let (mut app, p) = app();
    let cam = app
        .world_mut()
        .spawn((Transform::default(), FpsCamera::new(p)))
        .id();
    run(&mut app, 1.0);
    {
        let mut e = app.world_mut().entity_mut(p);
        let mut v = e.get_mut::<LinearVelocity>().unwrap().0;
        let mut c = std::mem::take(&mut *e.get_mut::<FpsController>().unwrap());
        let mut lv = LinearVelocity(v);
        push_player(&mut lv, &mut c, Vec3::new(0.0, 5.0, 15.0));
        v = lv.0;
        e.get_mut::<LinearVelocity>().unwrap().0 = v;
        *e.get_mut::<FpsController>().unwrap() = c;
    }
    // Camera shake: rotation away from the plain look rotation (yaw 0, pitch 0).
    let shake_deg = |app: &App| {
        let r = app.world().get::<Transform>(cam).unwrap().rotation;
        r.angle_between(Quat::IDENTITY).to_degrees()
    };
    let mut max_shake = 0.0f32;
    for _ in 0..50 {
        app.update();
        max_shake = max_shake.max(shake_deg(&app));
    }
    let half = ctrl(&app, p).speed_mult;
    run(&mut app, 1.0);
    let after = shake_deg(&app);
    println!(
        "push: speedMult after 0.5 s {:.2}, after 1.5 s {:.2}",
        half,
        ctrl(&app, p).speed_mult
    );
    println!("push camera shake: max {max_shake:.2} deg, after 1.5 s {after:.3} deg");
    assert!(half > 0.4 && half < 0.6);
    assert!(max_shake > 0.5, "push should shake the camera");
    assert!(after < 1e-3, "shake should be gone");
}

#[test]
fn only_shaking_ground_ignores_the_setting() {
    let (mut app, p) = app();
    let cam = app
        .world_mut()
        .spawn((Transform::default(), FpsCamera::new(p)))
        .id();
    app.world_mut().resource_mut::<FpsSettings>().camera_shake = false;
    let mut shakes_after = |start: &dyn Fn(&mut FpsController)| {
        start(&mut app.world_mut().get_mut::<FpsController>(p).unwrap());
        app.update();
        let camera = app.world().get::<FpsCamera>(cam).unwrap();
        camera.shaker.instances.len()
    };
    let own: [&dyn Fn(&mut FpsController); 4] = [
        &push_shake,
        &|c| damage_shake(c, 1.0),
        &|c| gun_shake(c, 1.0),
        &|c| shake_camera(c, ShakePreset::HEAVY),
    ];
    for start in own {
        assert_eq!(shakes_after(start), 0);
    }
    let quake = |distance| {
        move |c: &mut FpsController| {
            shake_from_afar(c, ShakePreset::MEDIUM, distance, 50.0);
        }
    };
    assert_eq!(shakes_after(&quake(51.0)), 0, "too far away");
    assert_eq!(shakes_after(&quake(40.0)), 1);
}

#[test]
fn jump_across_render_rates() {
    for fps in [30, 60, 144, 240] {
        let (mut app, p) = app();
        run(&mut app, 1.);
        let start = pos(&app, p).y;
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1. / fps as f64,
        )));
        press(&mut app, KeyCode::Space);
        let mut peak = 0f32;
        let mut left_ground = false;
        let mut landing = None;
        for frame in 0..fps * 2 {
            app.update();
            clear_just(&mut app);
            peak = peak.max(pos(&app, p).y - start);
            if !ctrl(&app, p).grounded {
                left_ground = true;
            } else if left_ground {
                landing = Some(frame as f32 / fps as f32);
                break;
            }
        }
        println!("{fps} Hz apex {peak:.3} airtime {landing:?}");
        assert!((3.42..3.54).contains(&peak));
        assert!((0.80..0.93).contains(&landing.unwrap()));
    }
}

#[test]
fn floor_seams_do_not_pop_player() {
    fn build_unwelded_grid() -> (Vec<Vec3>, Vec<[u32; 3]>) {
        // Flat 60x60 m floor split into 2 m x 2 m quads (1800 unwelded triangles) at y = 0.0
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let step = 2.0_f32;
        for iz in -15..15 {
            for ix in -15..15 {
                let x0 = ix as f32 * step;
                let x1 = x0 + step;
                let z0 = iz as f32 * step;
                let z1 = z0 + step;
                let base = verts.len() as u32;
                verts.push(Vec3::new(x0, 0.0, z0));
                verts.push(Vec3::new(x0, 0.0, z1));
                verts.push(Vec3::new(x1, 0.0, z1));
                indices.push([base, base + 1, base + 2]);
                verts.push(Vec3::new(x0, 0.0, z0));
                verts.push(Vec3::new(x1, 0.0, z1));
                verts.push(Vec3::new(x1, 0.0, z0));
                indices.push([base + 3, base + 4, base + 5]);
            }
        }
        (verts, indices)
    }

    fn run_floor_test(
        label: &str,
        spawn_floor: impl FnOnce(&mut App),
        start: Vec3,
    ) -> (f32, f32, usize, Vec3) {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            bevy::mesh::MeshPlugin,
            physics_plugins(),
            FpsControllerPlugin,
        ))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<bevy::input::mouse::AccumulatedMouseMotion>()
        .insert_resource(Gravity(Vec3::NEG_Y * 9.81))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / 100.0,
        )));
        spawn_floor(&mut app);
        let p = app
            .world_mut()
            .spawn(player_bundle(FpsTuning::default(), start))
            .id();
        app.finish();
        app.cleanup();

        run(&mut app, 1.0);
        let rest_y = pos(&app, p).y;
        press(&mut app, KeyCode::KeyW);
        press(&mut app, KeyCode::ShiftLeft);
        let mut max_lift = 0.0_f32;
        let mut max_vy = 0.0_f32;
        let mut air_ticks = 0usize;
        for _ in 0..200 {
            app.update();
            clear_just(&mut app);
            let dy = pos(&app, p).y - rest_y;
            let vy = vel(&app, p).y;
            max_lift = max_lift.max(dy);
            max_vy = max_vy.max(vy);
            if dy > 0.02 || !ctrl(&app, p).grounded {
                air_ticks += 1;
            }
        }
        let end_pos = pos(&app, p);
        println!(
            "{label}: rest_y={rest_y:.4}, max_lift={max_lift:.4} m, max_vy={max_vy:.4} m/s, bump_ticks={air_ticks}, end_pos={end_pos:.2}"
        );
        (max_lift, max_vy, air_ticks, end_pos)
    }

    // 1. Unwelded trimesh passed through build_solid_trimesh -> zero ghost lift.
    let (lift, vy, bumps, _) = run_floor_test(
        "build_solid_trimesh (1800 unwelded tris)",
        |app| {
            let (v, i) = build_unwelded_grid();
            let col = build_solid_trimesh(v, i).expect("welded trimesh");
            app.world_mut()
                .spawn((Transform::default(), RigidBody::Static, col));
        },
        Vec3::new(0.0, 2.5, 25.0),
    );
    assert!(lift < 0.01, "trimesh floor popped player by {lift:.4} m");
    assert!(vy < 0.1, "trimesh floor kicked vy={vy:.4} m/s");
    assert_eq!(bumps, 0, "trimesh floor had {bumps} bump ticks");

    // 2. Flush adjacent cuboids (2 m tiles) -> the smoothed seams launch nobody.
    let (lift, vy, bumps, _) = run_floor_test(
        "flush adjacent cuboids (2m tiles)",
        |app| {
            for iz in -15..15 {
                app.world_mut().spawn((
                    Transform::from_xyz(0.0, -0.5, iz as f32 * 2.0 + 1.0),
                    RigidBody::Static,
                    Collider::cuboid(60.0, 1.0, 2.0),
                ));
            }
        },
        Vec3::new(0.0, 2.5, 25.0),
    );
    assert!(lift < 0.01, "adjacent cuboids popped player by {lift:.4} m");
    assert!(vy < 0.1, "adjacent cuboids kicked vy={vy:.4} m/s");
    assert_eq!(bumps, 0, "adjacent cuboids had {bumps} bump ticks");

    // 3. Real 25-degree ramp is still climbed cleanly (not flattened).
    let (ramp_lift, _, _, _) = run_floor_test(
        "real 25-deg ramp",
        |app| {
            app.world_mut().spawn((
                Transform::from_xyz(0.0, -0.5, 20.0),
                RigidBody::Static,
                Collider::cuboid(20.0, 1.0, 30.0),
            ));
            let angle = 25.0_f32.to_radians();
            app.world_mut().spawn((
                Transform::from_xyz(0.0, 1.8, -4.0).with_rotation(Quat::from_rotation_x(angle)),
                RigidBody::Static,
                Collider::cuboid(20.0, 1.0, 20.0),
            ));
        },
        Vec3::new(0.0, 2.5, 16.0),
    );
    assert!(
        ramp_lift > 1.5,
        "player should climb real 25-deg ramp, got lift={ramp_lift:.3}"
    );

    // 4. Real vertical wall still blocks the player.
    let (_, _, _, wall_end) = run_floor_test(
        "real vertical wall",
        |app| {
            app.world_mut().spawn((
                Transform::from_xyz(0.0, -0.5, 0.0),
                RigidBody::Static,
                Collider::cuboid(60.0, 1.0, 60.0),
            ));
            app.world_mut().spawn((
                Transform::from_xyz(0.0, 2.0, 10.0),
                RigidBody::Static,
                Collider::cuboid(20.0, 4.0, 1.0),
            ));
        },
        Vec3::new(0.0, 2.5, 18.0),
    );
    assert!(
        wall_end.z > 10.4,
        "wall at z=10.5 should block player, ended at z={:.2}",
        wall_end.z
    );
}

/// Numbers for corners that already stand three by three.
fn three_by_three(corners: &[Vec3]) -> Vec<[u32; 3]> {
    let count = corners.len() as u32 / 3;
    (0..count)
        .map(|triangle| [0, 1, 2].map(|corner| triangle * 3 + corner))
        .collect()
}

/// Where a wall stands in the middle of a floor, three triangles share an edge, and a sheet with
/// two sides has every triangle twice. The floor carries a player all the same.
#[test]
fn a_mesh_keeps_all_its_triangles() {
    let [left, right, back, front, top] = [
        [-4.0, 10.0, 0.0],
        [4.0, 10.0, 0.0],
        [0.0, 10.0, -4.0],
        [0.0, 10.0, 4.0],
        [0.0, 14.0, 0.0],
    ]
    .map(Vec3::from);
    let floor = [left, right, back];
    let wall_on_a_floor = [[left, right, top], floor, [right, left, front]].concat();
    let sheet = [[left, back, right], floor].concat();
    for corners in [wall_on_a_floor, sheet] {
        let triangles = three_by_three(&corners);
        let mesh = build_solid_trimesh(corners, triangles).unwrap();
        let (mut app, p) = app_at(Vec3::new(0.0, 12.0, -1.3));
        app.world_mut()
            .spawn((Transform::default(), RigidBody::Static, mesh));
        run(&mut app, 0.5);
        let height = pos(&app, p).y - 10.0;
        assert!((height - RESTING).abs() < 0.01, "stands at {height}");
    }
}

/// The triangles of all solid meshes of an imported map, corner by corner.
fn meshes_of(map: &std::path::Path) -> Vec<Vec<Vec3>> {
    let scene = std::fs::read(map.join("scene.json")).unwrap();
    let scene: serde_json::Value = serde_json::from_slice(&scene).unwrap();
    let numbers: Vec<f32> = std::fs::read(map.join("colliders.bin"))
        .unwrap()
        .chunks_exact(4)
        .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
        .collect();
    let colliders = scene["colliders"].as_array().unwrap().iter();
    colliders
        .filter(|collider| collider["shape"] == "mesh")
        .map(|mesh| {
            let [first, count] =
                ["offset", "count"].map(|key| mesh[key].as_u64().unwrap() as usize);
            let corners = numbers[first * 3..(first + count) * 3].chunks_exact(3);
            corners.map(Vec3::from_slice).collect()
        })
        .collect()
}

/// A little ball just above every floor triangle has to feel ground below it.
#[test]
#[ignore = "requires imported maps"]
fn no_floor_of_the_maps_has_a_hole() {
    let mut holes = Vec::new();
    for map in std::fs::read_dir("target/maps").unwrap() {
        let map = map.unwrap().path();
        if !map.join("colliders.bin").exists() {
            continue;
        }
        for corners in meshes_of(&map) {
            let mesh = build_solid_trimesh(corners.clone(), three_by_three(&corners)).unwrap();
            for triangle in corners.chunks_exact(3) {
                let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
                let area = (b - a).cross(c - a) * 0.5;
                if area.length() < 0.01 || area.normalize().y < 0.7 {
                    continue;
                }
                let place = (a + b + c) / 3.0 + area.normalize() * 0.005;
                let mut ground = Vec::new();
                contact_query::contact_manifolds(
                    &Collider::sphere(0.01),
                    place,
                    Quat::IDENTITY,
                    &mesh,
                    Vec3::ZERO,
                    Quat::IDENTITY,
                    0.0,
                    &mut ground,
                );
                if !ground.iter().any(|contact| contact.normal.y < -0.5) {
                    holes.push((map.file_name().unwrap().to_owned(), place, area.length()));
                }
            }
        }
    }
    let area: f32 = holes.iter().map(|hole| hole.2).sum();
    assert!(
        holes.is_empty(),
        "{} holes, {area} m2, for example {:?}",
        holes.len(),
        &holes[..holes.len().min(5)]
    );
}

#[test]
fn a_push_never_gets_lost_on_level_ground() {
    let (mut app, p) = app();
    for step in 0..60 {
        // Exactly the height of a standing player, somewhere on the ground.
        let (x, z) = (step as f32 * 37.7 % 300.0, step as f32 * 91.3 % 300.0);
        let place = Vec3::new(x - 150.0, 1.9, z - 150.0);
        app.world_mut().get_mut::<Position>(p).unwrap().0 = place;
        app.world_mut().get_mut::<LinearVelocity>(p).unwrap().0 = Vec3::ZERO;
        run(&mut app, 0.6);
        let (sin, cos) = (step as f32 * 2.4).sin_cos();
        let world = app.world_mut();
        let mut players = world.query::<(&mut LinearVelocity, &mut FpsController)>();
        let (mut velocity, mut controller) = players.single_mut(world).unwrap();
        push_player(
            &mut velocity,
            &mut controller,
            Vec3::new(cos, 0.0, sin) * 10.0,
        );
        run(&mut app, 0.02);
        let speed = vel(&app, p).xz().length();
        assert!(speed > 9.5, "at {place}: {speed}");
    }
}

/// Avian 0.8 puts a collider back among the things around if it is switched off a second time.
#[test]
fn what_is_switched_off_carries_nobody() {
    let switch_off_twice = |scene: &mut Scene, collider: Entity| {
        for _ in 0..2 {
            let world = scene.app.world_mut();
            world.entity_mut(collider).insert(ColliderDisabled);
            scene.run(0.1);
        }
    };
    let mut scene = Scene::new(Vec3::new(0.0, 8.0, 0.0));
    let stone = scene.solid(
        RigidBody::Static,
        Vec3::new(4.0, 1.0, 4.0),
        Transform::from_xyz(0.0, 5.0, 0.0),
    );
    scene.run(0.5);
    assert!((scene.now().place.y - 5.5 - RESTING).abs() < 0.01);
    switch_off_twice(&mut scene, stone);
    scene.run(1.5);
    assert!((scene.now().place.y - RESTING).abs() < 0.01);
    let player = scene.player;
    switch_off_twice(&mut scene, player);
    scene.run(1.0);
    assert!(scene.now().place.y < 0.0 && !scene.now().grounded);
}

/// Avian stops fast bodies at the first thing in their way that it does not count as touched.
/// Beside a wall that cost a part of some jumps and falls. PhysX only looks ahead with contacts.
#[test]
fn nobody_is_held_back_beside_a_wall() {
    for wall in [Scene::block as Obstacle, Scene::mesh] {
        let mut scene = Scene::new(Vec3::new(0.0, 60.0, 0.0));
        wall(
            &mut scene,
            Vec3::new(-190.0, -1.0, -4.0),
            Vec3::new(190.0, 90.0, -3.0),
        );
        scene.look(60.0);
        scene.hold(SPRINT);
        let mut way = scene.run(4.0);
        for _ in 0..12 {
            scene.jump();
            way.extend(scene.run(1.1));
        }
        for (i, seen) in way.windows(2).enumerate() {
            let moved = seen[1].place - seen[0].place;
            let missing = |i: usize| (seen[i].velocity * 0.02 - moved).length();
            let is_free = moved == Vec3::ZERO || missing(0).min(missing(1)) < 0.03;
            assert!(is_free, "frame {i}: {moved} at {}", seen[1].velocity);
        }
    }
}

// ---------------------------------------------------------------------------
// What the shape of the body decides
// ---------------------------------------------------------------------------

const WALK: &[KeyCode] = &[KeyCode::KeyW];
const SPRINT: &[KeyCode] = &[KeyCode::KeyW, KeyCode::ShiftLeft];
const CROUCH: KeyCode = KeyCode::KeyC;
/// A standing player's middle on level ground.
const RESTING: f32 = 1.9025;

/// What a player does in one frame.
struct Seen {
    place: Vec3,
    velocity: Vec3,
    grounded: bool,
}

/// A player on level ground at height 0, and what a case puts there. All of it can be turned
/// about the vertical, so that another side of the body leads.
struct Scene {
    app: App,
    player: Entity,
    turn: Quat,
}

impl Scene {
    fn new(start: Vec3) -> Self {
        Self::turned(0.0, start)
    }

    fn turned(degrees: f32, start: Vec3) -> Self {
        let turn = Quat::from_rotation_y(degrees.to_radians());
        let (app, player) = app_at(turn * start);
        let mut scene = Self { app, player, turn };
        scene.look(degrees);
        scene
    }

    fn look(&mut self, degrees: f32) {
        let mut look = self.app.world_mut().get_mut::<FpsLook>(self.player);
        look.as_mut().unwrap().yaw = degrees;
    }

    fn solid(&mut self, body: RigidBody, size: Vec3, place: Transform) -> Entity {
        let place = Transform::from_rotation(self.turn) * place;
        let collider = Collider::cuboid(size.x, size.y, size.z);
        self.app.world_mut().spawn((place, body, collider)).id()
    }

    /// A box between its lowest and its highest corner.
    fn block(&mut self, low: Vec3, high: Vec3) {
        let place = Transform::from_translation((low + high) * 0.5);
        self.solid(RigidBody::Static, high - low, place);
    }

    /// The same as a block, but out of triangles, as most of the maps are.
    fn mesh(&mut self, low: Vec3, high: Vec3) {
        let corner = |i| Vec3::select(BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0), high, low);
        let sides = [
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ];
        let triangles = sides.map(|[a, b, c, d]| [[a, b, c], [a, c, d]]).concat();
        let mesh = build_solid_trimesh((0..8).map(corner).collect(), triangles).unwrap();
        let place = Transform::from_rotation(self.turn);
        let world = self.app.world_mut();
        world.spawn((place, RigidBody::Static, mesh));
    }

    /// Rises from z = 0 towards -z.
    fn ramp(&mut self, degrees: f32, length: f32) {
        let tilt = Quat::from_rotation_x(degrees.to_radians());
        let place = Transform::from_translation(tilt * Vec3::new(0.0, -0.5, -length * 0.5));
        let size = Vec3::new(40.0, 1.0, length);
        self.solid(RigidBody::Static, size, place.with_rotation(tilt));
    }

    fn somebody_else(&mut self) {
        self.app.world_mut().spawn((
            Transform::from_xyz(0.0, RESTING, 0.0),
            RigidBody::Kinematic,
            Hull::new(Vec3::new(1.2, 1.9, 1.2)).collider(),
            PlayerLayer,
        ));
    }

    fn put(&mut self, place: Vec3) {
        let place = self.turn * place;
        let mut player = self.app.world_mut().entity_mut(self.player);
        player.get_mut::<Position>().unwrap().0 = place;
        player.get_mut::<LinearVelocity>().unwrap().0 = Vec3::ZERO;
    }

    fn hold(&mut self, keys: &[KeyCode]) {
        for key in keys {
            press(&mut self.app, *key);
        }
    }

    fn jump(&mut self) {
        press(&mut self.app, KeyCode::Space);
        self.run(0.01);
        release(&mut self.app, KeyCode::Space);
    }

    fn now(&self) -> Seen {
        let back = self.turn.inverse();
        Seen {
            place: back * pos(&self.app, self.player),
            velocity: back * vel(&self.app, self.player),
            grounded: ctrl(&self.app, self.player).grounded,
        }
    }

    fn run(&mut self, seconds: f32) -> Vec<Seen> {
        (0..(seconds * 100.0).round() as usize)
            .map(|_| {
                self.app.update();
                clear_just(&mut self.app);
                self.now()
            })
            .collect()
    }
}

fn highest(way: &[Seen]) -> f32 {
    way.iter().map(|seen| seen.place.y).fold(f32::MIN, f32::max)
}

/// The last of the distances 0, 2, 4 .. 160 cm that is still good, if every shorter one is.
fn farthest(mut is_good: impl FnMut(f32) -> bool) -> f32 {
    let distance = |step: i32| step as f32 * 0.02;
    if !is_good(0.0) {
        return f32::NAN;
    }
    let (mut good, mut bad) = (0, 80);
    while bad - good > 1 {
        let middle = (good + bad) / 2;
        if is_good(distance(middle)) {
            good = middle;
        } else {
            bad = middle;
        }
    }
    distance(good)
}

/// Puts an obstacle between two corners into the scene.
type Obstacle = fn(&mut Scene, Vec3, Vec3);

/// Runs for 2 s against a step that is 3 m away: how far, and how high over the step at most?
fn against_a_step(turn: f32, height: f32, keys: &[KeyCode], step: Obstacle) -> (f32, f32) {
    let mut scene = Scene::turned(turn, Vec3::new(0.0, 1.95, 0.0));
    step(
        &mut scene,
        Vec3::new(-20.0, 0.0, -43.0),
        Vec3::new(20.0, height, -3.0),
    );
    scene.run(0.5);
    scene.hold(keys);
    let way = scene.run(2.0);
    (-scene.now().place.z, highest(&way) - RESTING - height)
}

/// Whether somebody who walks and jumps gets on top of a block.
fn jumps_onto(height: f32) -> f32 {
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 0.0));
    scene.block(Vec3::new(-20.0, 0.0, -43.0), Vec3::new(20.0, height, -3.0));
    scene.run(0.5);
    scene.hold(WALK);
    let mut jumped = false;
    let mut is_up = false;
    for _ in 0..250 {
        if !jumped && scene.now().place.z < -0.9 {
            scene.jump();
            jumped = true;
        } else {
            scene.run(0.01);
        }
        let now = scene.now();
        is_up |= now.grounded && now.place.y > RESTING + height - 0.05;
    }
    is_up as u8 as f32
}

/// How far the body's middle can be beyond the edge that it stands on.
fn beyond_an_edge(turn: f32) -> f32 {
    farthest(|distance| {
        let mut scene = Scene::turned(turn, Vec3::new(0.0, 4.95, 2.0));
        scene.block(Vec3::new(-20.0, 0.0, 0.0), Vec3::new(20.0, 3.0, 40.0));
        scene.run(1.0);
        let height = scene.now().place.y;
        scene.put(Vec3::new(0.0, height, -distance));
        scene.run(2.0);
        scene.now().place.y > height - 0.1
    })
}

/// How far beyond the edge somebody is who has run off it and is 5 cm lower.
fn falls_after(keys: &[KeyCode]) -> f32 {
    let mut scene = Scene::new(Vec3::new(0.0, 4.95, 12.0));
    scene.block(Vec3::new(-20.0, 0.0, 0.0), Vec3::new(20.0, 3.0, 40.0));
    scene.run(0.5);
    scene.hold(keys);
    let way = scene.run(3.0);
    let lower = way.iter().find(|seen| seen.place.y < RESTING + 2.95);
    -lower.unwrap().place.z
}

/// Stands on a slope: how far is the middle from it, and how far does it slide in 2 s?
fn on_a_slope(degrees: f32) -> (f32, f32) {
    let tilt = Quat::from_rotation_x(degrees.to_radians());
    let mut scene = Scene::new(tilt * Vec3::NEG_Z * 20.0 + Vec3::Y * 3.5);
    scene.ramp(degrees, 80.0);
    scene.run(1.0);
    let first = scene.now().place;
    scene.run(2.0);
    let slid = scene.now().place.distance(first);
    (first.dot(tilt * Vec3::Y), slid)
}

/// The greatest height within 4 s of running up a slope from 8 m away.
fn up_a_slope(degrees: f32, keys: &[KeyCode]) -> f32 {
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 8.0));
    scene.ramp(degrees, 80.0);
    scene.run(0.5);
    scene.hold(keys);
    highest(&scene.run(4.0))
}

/// Runs up a ramp of 10 m and flies over the level ground behind it: how high at most?
fn over_a_ramp(degrees: f32, keys: &[KeyCode]) -> f32 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (top, end) = (10.0 * sin, -10.0 * cos);
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 6.0));
    scene.ramp(degrees, 10.0);
    scene.block(Vec3::new(-20.0, 0.0, end - 60.0), Vec3::new(20.0, top, end));
    scene.run(0.5);
    scene.hold(keys);
    highest(&scene.run(4.0)) - top - RESTING
}

/// Runs over a gap that is 8 m away for 3 s: how deep, and how far?
fn over_a_gap(width: f32, keys: &[KeyCode]) -> (f32, f32) {
    let mut scene = Scene::new(Vec3::new(0.0, 6.95, 8.0));
    scene.block(Vec3::new(-20.0, 0.0, 0.0), Vec3::new(20.0, 5.0, 40.0));
    scene.block(
        Vec3::new(-20.0, 0.0, -60.0 - width),
        Vec3::new(20.0, 5.0, -width),
    );
    scene.run(0.6);
    let height = scene.now().place.y;
    scene.hold(keys);
    let way = scene.run(3.0);
    let lowest = way.iter().map(|seen| seen.place.y).fold(f32::MAX, f32::min);
    (lowest - height, 8.0 - scene.now().place.z)
}

/// Sprints against a wall: how fast along it, and how far from it?
fn along_a_wall(degrees: f32, wall: Obstacle) -> (f32, f32) {
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 2.0));
    wall(
        &mut scene,
        Vec3::new(-90.0, 0.0, -4.0),
        Vec3::new(90.0, 12.0, -3.0),
    );
    scene.look(degrees);
    scene.run(0.5);
    scene.hold(SPRINT);
    scene.run(4.0);
    let end = scene.now();
    (end.velocity.xz().length(), end.place.z + 3.0)
}

/// How far a wall can reach in front of the body's middle and still be passed.
fn past_a_wall(turn: f32) -> f32 {
    let blocked = farthest(|distance| {
        let mut scene = Scene::turned(turn, Vec3::new(distance, 1.95, 2.0));
        scene.block(Vec3::new(-20.0, 0.0, -4.0), Vec3::new(0.0, 12.0, -3.0));
        scene.run(0.5);
        scene.hold(WALK);
        scene.run(2.5);
        scene.now().place.z > -5.0
    });
    blocked + 0.02
}

/// A jump at this distance from a slab that hangs between these heights: how high?
fn jump_below(low: f32, high: f32, distance: f32) -> f32 {
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, distance));
    scene.block(Vec3::new(-20.0, low, -20.0), Vec3::new(20.0, high, 0.0));
    scene.run(0.5);
    scene.jump();
    highest(&scene.run(1.5)) - RESTING
}

/// Whether somebody gets through below something that is this high.
fn fits_below(height: f32, crouched: bool) -> f32 {
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 2.0));
    scene.block(
        Vec3::new(-20.0, height, -8.0),
        Vec3::new(20.0, height + 6.0, -2.0),
    );
    if crouched {
        scene.hold(&[CROUCH]);
    }
    scene.run(1.0);
    scene.hold(WALK);
    scene.run(5.0);
    (scene.now().place.z < -9.0) as u8 as f32
}

/// Stands up at the edge of a slab 3 m above the ground: is that allowed, where does it push
/// the body, and how fast?
fn stands_up_at(distance: f32) -> (f32, f32, f32) {
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 3.0));
    scene.block(Vec3::new(-20.0, 3.0, -20.0), Vec3::new(20.0, 9.0, 0.0));
    scene.hold(&[CROUCH]);
    scene.run(1.0);
    let height = scene.now().place.y;
    scene.put(Vec3::new(0.0, height, distance));
    scene.run(0.2);
    release(&mut scene.app, CROUCH);
    let way = scene.run(1.5);
    let speeds = way.iter().map(|seen| seen.velocity.length());
    let stance = ctrl(&scene.app, scene.player).stance;
    (
        (stance == Stance::Standing) as u8 as f32,
        scene.now().place.z,
        speeds.fold(0.0, f32::max),
    )
}

/// Climbs a wall of 10 m: when is the player on it, and how high does he fly?
fn up_a_ladder() -> (f32, f32) {
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 3.0));
    scene.block(Vec3::new(-10.0, 0.0, -20.0), Vec3::new(10.0, 10.0, -0.5));
    scene.app.world_mut().spawn((
        Transform::from_xyz(0.0, 5.0, -0.4).looking_to(Vec3::Z, Vec3::Y),
        Ladder,
        Sensor,
        RigidBody::Static,
        Collider::cuboid(2.0, 10.0, 0.4),
    ));
    scene.run(0.5);
    scene.hold(WALK);
    let way = scene.run(3.0);
    let frame = way.iter().position(|seen| seen.place.y > 9.95 + RESTING);
    (frame.unwrap() as f32 / 100.0, highest(&way))
}

/// How far beside another player's middle somebody can stand on the head.
fn on_a_head() -> f32 {
    farthest(|distance| {
        let mut scene = Scene::new(Vec3::new(0.0, 6.0, distance));
        scene.somebody_else();
        scene.run(2.0);
        scene.now().place.y > 5.0
    })
}

/// Walks for 2 s at another player who is 3 m away and this far beside the way.
fn against_somebody(beside: f32) -> f32 {
    let mut scene = Scene::new(Vec3::new(beside, 1.95, 3.0));
    scene.somebody_else();
    scene.run(0.5);
    scene.hold(WALK);
    scene.run(2.0);
    3.0 - scene.now().place.z
}

/// How far over a lift the player's middle is after 2 s.
fn on_a_lift(speed: f32) -> f32 {
    let mut scene = Scene::new(Vec3::new(0.0, 22.0, 0.0));
    let place = Transform::from_xyz(0.0, 19.5, 0.0);
    let lift = scene.solid(RigidBody::Kinematic, Vec3::new(6.0, 1.0, 6.0), place);
    scene.run(1.0);
    let world = scene.app.world_mut();
    world
        .entity_mut(lift)
        .insert(LinearVelocity(Vec3::Y * speed));
    scene.run(2.0);
    let top = scene.app.world().get::<Position>(lift).unwrap().0.y + 0.5;
    scene.now().place.y - top
}

/// A block hits the player from behind: how fast does he get, and how high?
fn hit_by_a_hammer(speed: f32) -> (f32, f32) {
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 0.0));
    let place = Transform::from_xyz(0.0, 2.0, 6.0);
    let hammer = scene.solid(RigidBody::Kinematic, Vec3::splat(2.0), place);
    scene.run(0.5);
    let world = scene.app.world_mut();
    world
        .entity_mut(hammer)
        .insert(LinearVelocity(Vec3::NEG_Z * speed));
    let way = scene.run(8.0 / speed);
    let speeds = way.iter().map(|seen| seen.velocity.length());
    (speeds.fold(0.0, f32::max), highest(&way) - RESTING)
}

/// Height and airtime of a jump without a run.
fn standing_jump() -> (f32, f32) {
    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 0.0));
    scene.run(1.0);
    scene.jump();
    let way = scene.run(1.5);
    let landing = way.iter().skip(20).position(|seen| seen.grounded);
    (
        highest(&way) - RESTING,
        landing.unwrap() as f32 / 100.0 + 0.21,
    )
}

/// Compares numbers with what they should be, and shows the original's beside them.
#[derive(Default)]
struct Table {
    wrong: Vec<String>,
}

impl Table {
    /// `original`: the same controller in the physics engine of the game, PhysX 4.1 as Unity
    /// builds it, with the bodies and settings of the game (see NOTES.md, "Physics").
    fn row(&mut self, what: &str, value: f32, here: f32, original: f32, within: f32) {
        println!("{what:<58} {value:>9.3}   original {original:>9.3}");
        let is_wrong = (value - here).abs() > within;
        if is_wrong || value.is_nan() {
            let line = format!("{what}: {value:.4} instead of {here}");
            self.wrong.push(line);
        }
    }
}

/// The four numbers of a row: measured, expected here, the original's, and how far the first two
/// may be apart.
#[test]
#[rustfmt::skip]
fn the_body_meets_the_world() {
    let mut table = Table::default();
    let mut row = |what: &str, value, here, original, within| {
        table.row(what, value, here, original, within);
    };

    let mut scene = Scene::new(Vec3::new(0.0, 1.95, 0.0));
    scene.run(1.0);
    let y = scene.now().place.y;
    row("stands: middle over the ground", y, 1.9025, 1.9025, 0.001);
    scene.hold(&[CROUCH]);
    scene.run(1.0);
    let y = scene.now().place.y;
    row("crouches: middle over the ground", y, 1.092, 1.092, 0.001);

    let (height, airtime) = standing_jump();
    row("jump from standing: height", height, 3.480, 3.480, 0.01);
    row("jump from standing: airtime", airtime, 0.86, 0.86, 0.015);
    row("walks and jumps onto 3.2 m", jumps_onto(3.2), 1.0, 1.0, 0.0);
    row("walks and jumps onto 3.4 m", jumps_onto(3.4), 1.0, 1.0, 0.0);
    row("walks and jumps onto 3.6 m", jumps_onto(3.6), 0.0, 0.0, 0.0);

    // 3 m away. Whoever is stopped gets as far as the radius allows.
    let step = |turn, height, keys| against_a_step(turn, height, keys, Scene::block).0;
    row("walks up a step of 0.02 m", step(0.0, 0.02, WALK), 2.4, 2.4, 0.01);
    row("walks up a step of 0.05 m", step(0.0, 0.05, WALK), 2.4, 2.4, 0.01);
    row("walks up a step of 0.1 m", step(0.0, 0.1, WALK), 2.4, 2.4, 0.01);
    row("walks up a step of 0.2 m", step(0.0, 0.2, WALK), 2.4, 2.4, 0.01);
    row("walks up a step of 0.4 m", step(0.0, 0.4, WALK), 2.4, 2.4, 0.01);
    row("walks up a step of 0.6 m", step(0.0, 0.6, WALK), 2.4, 2.4, 0.01);
    row("... with a flat side in front", step(9.0, 0.2, WALK), 2.407, 2.407, 0.01);
    let way = against_a_step(0.0, 0.2, WALK, Scene::mesh).0;
    row("... made of triangles", way, 2.4, 2.4, 0.01);
    let (way, over) = against_a_step(0.0, 0.2, SPRINT, Scene::block);
    row("sprints up a step of 0.2 m", way, 2.4, 2.4, 0.01);
    row("... highest over it", over, -0.2, -0.2, 0.01);

    row("stands beyond an edge, corner", beyond_an_edge(0.0), 0.58, 0.58, 0.021);
    row("stands beyond an edge, flat side", beyond_an_edge(9.0), 0.58, 0.58, 0.021);
    row("walks off an edge, 5 cm down", falls_after(WALK), 1.325, 1.325, 0.03);
    row("sprints off an edge, 5 cm down", falls_after(SPRINT), 2.12, 2.12, 0.03);

    for (degrees, here, original) in [
        (15.0, 1.991, 1.991),
        (35.0, 1.901, 1.901),
        (44.0, 1.784, 1.784),
    ] {
        let (over, slid) = on_a_slope(degrees);
        let what = format!("stands on {degrees} degrees: middle over it");
        row(&what, over, here, original, 0.003);
        row("... slides in 2 s", slid, 0.0, 0.0, 0.001);
    }
    let (over, slid) = on_a_slope(46.0);
    row("stands on 46 degrees: middle over it", over, 1.752, 1.752, 0.003);
    row("... slides in 2 s", slid, 9.01, 9.01, 0.05);
    let (over, slid) = on_a_slope(60.0);
    row("stands on 60 degrees: middle over it", over, 1.470, 1.470, 0.003);
    row("... slides in 2 s", slid, 4.60, 4.60, 0.05);
    row("walks up 15 degrees", up_a_slope(15.0, WALK), 6.89, 6.83, 0.1);
    row("walks up 35 degrees", up_a_slope(35.0, WALK), 14.58, 14.50, 0.1);
    row("walks up 44 degrees", up_a_slope(44.0, WALK), 18.98, 18.84, 0.1);
    row("walks up 46 degrees", up_a_slope(46.0, WALK), 2.72, 2.48, 0.2);

    row("walks over a ramp of 15", over_a_ramp(15.0, WALK), 0.101, 0.201, 0.05);
    row("sprints over a ramp of 15", over_a_ramp(15.0, SPRINT), 0.477, 0.432, 0.1);
    row("walks over a ramp of 35", over_a_ramp(35.0, WALK), 0.633, 0.604, 0.05);
    row("sprints over a ramp of 35", over_a_ramp(35.0, SPRINT), 1.882, 1.777, 0.1);

    let (depth, _) = over_a_gap(0.6, WALK);
    row("walks over a gap of 0.6 m: depth", depth, -0.0025, -0.0025, 0.004);
    // He hangs at the far edge, which is level with this one, until he jumps.
    let (depth, way) = over_a_gap(1.1, WALK);
    row("walks over a gap of 1.1 m: depth", depth, -0.0025, -0.0025, 0.004);
    row("... way", way, 8.5, 8.5, 0.1);
    row("walks over a gap of 2 m: depth", over_a_gap(2.0, WALK).0, -5.0, -5.0, 0.01);

    for (degrees, speed) in [(0.0, 0.0), (45.0, 8.839), (80.0, 12.944)] {
        for (wall, made_of) in [(Scene::block as Obstacle, "a box"), (Scene::mesh, "triangles")] {
            let (along, distance) = along_a_wall(degrees, wall);
            let what = format!("sprints at a wall of {made_of}, {degrees} degrees: speed");
            row(&what, along, speed, speed, 0.02);
            row("... distance", distance, 0.6, 0.6, 0.001);
        }
    }
    row("a wall ends beside the middle", past_a_wall(9.0), 0.1, 0.1, 0.021);

    row("jumps below 5 m", jump_below(5.0, 6.0, -10.0), 1.1975, 1.197, 0.005);
    let past = 0.02 + farthest(|distance| jump_below(4.5, 5.5, distance) < 3.0);
    row("jumps past a slab from", past, 0.74, 0.74, 0.021);
    row("crouches below 2.2 m", fits_below(2.2, true), 1.0, 1.0, 0.0);
    row("crouches below 2.1 m", fits_below(2.1, true), 0.0, 0.0, 0.0);
    row("walks below 3.85 m", fits_below(3.85, false), 1.0, 1.0, 0.0);
    row("walks below 3.75 m", fits_below(3.75, false), 0.0, 0.0, 0.0);
    let (stands, ..) = stands_up_at(0.39);
    row("stands up 0.39 m beside a slab", stands, 0.0, 0.0, 0.0);
    let (stands, place, speed) = stands_up_at(0.42);
    row("stands up 0.42 m beside a slab", stands, 1.0, 1.0, 0.0);
    row("... is moved to", place, 0.6, 0.6, 0.002);
    row("... with a speed of", speed, 0.0, 0.0, 0.05);

    let (seconds, height) = up_a_ladder();
    row("climbs 10 m: seconds", seconds, 1.48, 1.48, 0.011);
    row("... highest", height, 13.70, 13.70, 0.03);

    row("stands on a head, beside its middle", on_a_head(), 1.2, 1.2, 0.021);
    // Two round bodies exactly head-on: whether and when it slips past is chance, but it has to
    // stop first and must not get through.
    row("walks at somebody", against_somebody(0.0), 5.75, 1.8, 4.0);
    row("... 0.1 m beside", against_somebody(0.1), 9.63, 9.63, 0.1);
    row("... 0.6 m beside", against_somebody(0.6), 12.53, 12.53, 0.1);
    row("rides a lift up", on_a_lift(2.0), 1.9025, 1.9025, 0.002);
    row("rides a lift down", on_a_lift(-6.0), 1.9025, 1.9025, 0.002);
    let (speed, height) = hit_by_a_hammer(20.0);
    row("hammer of 20 m/s: speed", speed, 20.0, 20.0, 0.05);
    row("... highest", height, 0.0, 0.0, 0.005);

    assert!(table.wrong.is_empty(), "\n{}", table.wrong.join("\n"));
}
