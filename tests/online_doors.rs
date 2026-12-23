//! The swinging doors of the two saloons, in an online game without a window.

mod common;

use avian3d::prelude::*;
use bevy::prelude::*;
use common::*;
use fps_controller::controller::FpsLook;
use fps_controller::net::convert::vector;
use fps_controller::online::level::Parts;
use serde_json::{Value, json};

/// The wing that hangs at x = 3 and the one at x = -3. Between them are 0.2 m.
const RIGHT: usize = 0;
const LEFT: usize = 1;

/// One wing, as the importer writes it for the Sunny Saloon.
fn wing(middle: f32, rotation: [f32; 4]) -> Value {
    json!({
        "kind": "door",
        "position": [middle, FLOOR + 1.75, 0.0],
        "rotation": rotation,
        "hinge": [1.45, -0.5, 0.0],
        "mass": 2.0,
        "drag": 0.05,
        "spring": 30.0,
        "damper": 1.0,
        "limit": 90.0,
        "bounce": 1.0,
        "slowest_bounce": 0.2,
    })
}

/// A flat map with a door across the way.
fn saloon() -> Value {
    let panel = |part: usize| with(block([0.0; 3], [2.9, 3.5, 0.15]), json!({ "part": part }));
    let wings = [
        wing(1.55, [0.0, 0.0, 0.0, 1.0]),
        wing(-1.55, [0.0, 1.0, 0.0, 0.0]),
    ];
    let door = json!({ "parts": wings, "colliders": [panel(RIGHT), panel(LEFT)] });
    with(flat_map(), door)
}

/// How far a wing is open, in degrees.
fn opening(game: &Game, wing: usize) -> f32 {
    let world = game.app.world();
    let parts = world.resource::<Parts>();
    let door = parts.entity(wing).expect("a door");
    let closed = parts.pose(wing).expect("a part").rotation;
    let rotation = world.get::<Rotation>(door).expect("a body").0;
    let (yaw, pitch, roll) = (rotation * closed.inverse()).to_euler(EulerRot::YXZ);
    assert!(pitch.abs() + roll.abs() < 1e-3, "a door stays upright");
    yaw.to_degrees()
}

/// The end of a wing that nobody holds, on the floor.
fn free_end(game: &Game, wing: usize) -> Vec2 {
    let world = game.app.world();
    let parts = world.resource::<Parts>();
    let door = parts.entity(wing).expect("a door");
    let place = world.get::<Position>(door).expect("a body").0;
    let rotation = world.get::<Rotation>(door).expect("a body").0;
    (place + rotation * Vec3::NEG_X * 1.45).xz()
}

/// How far a wing opens during the next frames.
fn widest_opening(game: &mut Game, wing: usize, frames: usize) -> f32 {
    let mut widest = 0.0_f32;
    for _ in 0..frames {
        game.frame();
        widest = widest.max(opening(game, wing).abs());
    }
    widest
}

/// This player stands in front of the door, and the friend is far away.
fn in_front(x: f32) -> Game {
    let mut game = Game::practice_on(saloon(), &[FRIEND]);
    game.wait_for_everybody();
    game.bots[0].go_to(Vec3::new(60.0, STANDING, 60.0));
    game.run(0.5);
    game.stand_at(x, 5.0);
    game
}

#[test]
fn a_door_lets_a_player_through_and_closes_again() {
    let mut game = in_front(1.2);
    assert_eq!(opening(&game, RIGHT), 0.0);
    let hinge = Vec2::new(3.0, 0.0);
    game.press(KeyCode::KeyW);
    let mut widest = 0.0_f32;
    for _ in 0..150 {
        game.frame();
        widest = widest.max(opening(&game, RIGHT).abs());
        let length = free_end(&game, RIGHT).distance(hinge);
        assert!(
            (length - 2.9).abs() < 1e-2,
            "it hangs on its hinge: {length}"
        );
    }
    game.release(KeyCode::KeyW);
    let place = game.position();
    assert!(place.z < -3.0, "the door does not stop anybody: {place}");
    assert!((60.0..=90.5).contains(&widest), "{widest} degrees");
    assert!(opening(&game, LEFT).abs() < 45.0);
    game.run(0.5);
    assert!(opening(&game, RIGHT).abs() > 1.0, "it swings");
    game.run(45.0);
    let (right, left) = (opening(&game, RIGHT), opening(&game, LEFT));
    assert!(right.abs() < 0.5 && left.abs() < 0.5, "{right} {left}");
}

#[test]
fn others_push_a_door_open() {
    let mut game = in_front(0.0);
    game.stand_at(-20.0, 5.0);
    let start = Vec3::new(1.2, STANDING, 4.0);
    game.bots[0].go_to(vector(start));
    game.run(1.0);
    let mut widest = 0.0_f32;
    for step in 0..100 {
        game.bots[0].go_to(vector(start - Vec3::Z * 0.08 * step as f32));
        game.frame();
        widest = widest.max(opening(&game, RIGHT).abs());
    }
    assert!((60.0..=90.5).contains(&widest), "{widest} degrees");
}

#[test]
fn a_wide_open_door_holds_whoever_leans_against_it() {
    let mut game = in_front(1.2);
    game.press(KeyCode::KeyW);
    game.run_until("the way through", 3.0, |game| game.position().z < -1.0);
    game.release(KeyCode::KeyW);
    // To the side, where the door stands across the way when it is wide open. Its middle is at
    // x = 3 then, and half a door and half a player are 0.675 m thick.
    game.set(LinearVelocity::ZERO);
    game.set(FpsLook::default());
    game.press(KeyCode::KeyD);
    game.run(3.0);
    let (place, angle) = (game.position(), opening(&game, RIGHT));
    assert!((2.3..2.45).contains(&place.x), "{place}, {angle} degrees");
    assert!((-90.5..=-85.0).contains(&angle), "{angle} degrees");
    game.release(KeyCode::KeyD);
    game.stand_at(0.0, 5.0);
    game.run(0.7);
    let angle = opening(&game, RIGHT);
    assert!(angle.abs() < 45.0, "it closes again: {angle} degrees");
}

/// The two wings as the importer has written them, on the floor of the flat map.
#[test]
#[ignore = "reads the original's files"]
fn the_doors_of_the_sunny_saloon_let_a_player_in() {
    let file = std::fs::read_to_string("target/maps/level9/scene.json").expect("the map");
    let mut scene: Value = serde_json::from_str(&file).expect("a map");
    let mut parts = scene["parts"].take();
    let wings = parts.as_array_mut().expect("the parts");
    assert_eq!(wings.len(), 2);
    for wing in wings {
        assert_eq!(wing["kind"], "door");
        wing["position"][1] = json!(FLOOR + 1.75);
    }
    let colliders = scene["colliders"].as_array().expect("the ground");
    let panels = colliders
        .iter()
        .filter(|collider| collider["part"].is_u64());
    let door = json!({ "parts": parts, "colliders": panels.collect::<Vec<_>>() });
    let mut game = Game::practice_on(with(flat_map(), door), &[]);
    game.wait_for_everybody();
    // The doorway reaches from x = -4 to x = 2.
    let hinges = [0, 1].map(|wing| free_end(&game, wing));
    assert!(
        hinges[0].abs_diff_eq(Vec2::new(-1.1, -3.0), 1e-3),
        "{hinges:?}"
    );
    assert!(
        hinges[1].abs_diff_eq(Vec2::new(-0.9, -3.0), 1e-3),
        "{hinges:?}"
    );
    game.stand_at(0.5, 2.0);
    game.press(KeyCode::KeyW);
    let widest = widest_opening(&mut game, 1, 150);
    let place = game.position();
    assert!(place.z < -6.0, "inside: {place}");
    assert!((60.0..=90.5).contains(&widest), "{widest} degrees");
}
