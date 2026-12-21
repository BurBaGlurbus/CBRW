//! Headless simulation checks of the controller's feel numbers.
use avian3d::prelude::*;
use bevy::{prelude::*, time::TimeUpdateStrategy};
use fps_controller::controller::*;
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
        PhysicsPlugins::default(),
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
