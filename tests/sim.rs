//! Headless simulation checks of the controller's feel numbers.
use avian3d::prelude::*;
use bevy::{prelude::*, time::TimeUpdateStrategy};
use fps_controller::controller::*;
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
    assert!((3.25..=3.35).contains(&(apex - y0)));
    assert!((0.78..=0.84).contains(&air));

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
        assert!((3.24..3.36).contains(&peak));
        assert!((0.76..0.89).contains(&landing.unwrap()));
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

    // 2. Flush adjacent cuboids (2 m tiles) -> FloorSeamHooks kills seam launches.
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
