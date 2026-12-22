//! What the maps and the modes do to a player: parts that move, break, burn and fall, in an
//! online game without a window.

mod common;

use avian3d::prelude::*;
use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use common::*;
use fps_controller::controller::{FpsCamera, FpsController, FpsLook};
use fps_controller::net::convert::vector;
use fps_controller::net::host::World as _;
use fps_controller::net::items::SNOWBALL;
use fps_controller::net::packet::{HostPacket, ModeState, PlayerId};
use fps_controller::net::round::{Effect, FULL_HEALTH};
use fps_controller::net::tables::ModeKind;
use fps_controller::online::combat::{CombatCue, Crab};
use fps_controller::online::level::{Away, Parts, Piece};
use fps_controller::online::map::MapWorld;
use fps_controller::online::modes::crab::{Boss, CrabCue, CrabSound};
use fps_controller::online::modes::crab_attacks::{FireBall, Mark, Ring};
use fps_controller::online::modes::tiles::Tile;
use fps_controller::online::view::View;
use fps_controller::online::{MapCue, OnlineNews};
use fps_controller::shake::ShakePreset;
use serde_json::{Value, json};

const UPRIGHT: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// A map with one part more.
fn with_part(map: Value, part: Value, colliders: Value, zones: Value) -> Value {
    with(
        map,
        json!({
            "parts": [part],
            "colliders": colliders,
            "network": { "zones": zones },
        }),
    )
}

/// The same as `block`, but it belongs to a part.
fn block_of(part: usize, middle: [f32; 3], size: [f32; 3]) -> Value {
    with(block(middle, size), json!({ "part": part }))
}

/// The entity that shows a part of the map.
fn piece(game: &Game, part: usize) -> Entity {
    let parts = game.app.world().resource::<Parts>();
    parts.entity(part).expect("a part of the map")
}

fn is_away(game: &Game, part: usize) -> bool {
    game.app.world().get::<Away>(piece(game, part)).is_some()
}

fn place(game: &Game, entity: Entity) -> Vec3 {
    let world = game.app.world();
    world.get::<Transform>(entity).expect("a place").translation
}

/// Puts this player somewhere without waiting. Whoever stands still less than a metre above
/// a floor stays there, so the player arrives with a little speed.
fn put(game: &mut Game, place: Vec3) {
    game.set(Position(place));
    game.set(LinearVelocity(Vec3::NEG_Y * 2.0));
}

/// The host tells this player's computer something about the mode.
fn hear(game: &mut Game, packet: HostPacket) {
    let news = OnlineNews(fps_controller::net::client::News::Round(Effect::Mode(
        packet,
    )));
    game.app.world_mut().write_message(news);
}

#[test]
fn a_block_carries_and_pushes_players() {
    let slide = json!({
        "kind": "slide",
        "position": [0.0, 2.0, 0.0],
        "rotation": UPRIGHT,
        "offset": [20.0, 0.0, 0.0],
        "speed": 0.1,
        "phase": 0.0,
    });
    let map = with_part(
        flat_map(),
        slide,
        json!([block_of(0, [0.0, 0.0, 0.0], [4.0, 4.0, 4.0])]),
        json!([]),
    );
    let mut game = Game::practice_on(map, &[FRIEND]);
    game.wait_for_everybody();
    let block = piece(&game, 0);
    let before = place(&game, block);
    game.run(1.0);
    let after = place(&game, block);
    assert!((after.x - before.x - 2.0).abs() < 0.05, "{before} {after}");
    // In its way.
    put(&mut game, Vec3::new(after.x + 3.5, STANDING, 0.0));
    game.run(2.0);
    let gap = game.position().x - place(&game, block).x;
    assert!((2.5..=2.8).contains(&gap), "it pushes: {gap}");
}

#[test]
fn a_hammer_throws_players_away() {
    let turn = json!({
        "kind": "turn",
        "position": [0.0, 1.5, 0.0],
        "rotation": UPRIGHT,
        "axis": [0.0, 1.0, 0.0],
        "speed": 90.0,
        "phase": 0.0,
    });
    let boom = with(
        block_of(0, [0.0, 0.0, 0.0], [12.0, 1.0, 1.0]),
        json!({ "bounce": {
            "rest": 0.5,
            "push": 20.0,
            "lift": 10.0,
            "damage": 5,
            "direction": [0.0, 0.0, 1.0],
            "middle": null,
            "stops_fall": false,
        }}),
    );
    let map = with_part(flat_map(), turn, json!([boom]), json!([]));
    let mut game = Game::practice_on(map, &[FRIEND]);
    game.wait_for_everybody();
    put(&mut game, Vec3::new(20.0, STANDING, 0.0));
    // Unity's rotation around y is clockwise from above, so the arm at +x moves to -z in
    // Unity, which is +z here.
    game.run(0.1);
    let arm = |game: &Game| {
        let turned = game.app.world().get::<Transform>(piece(game, 0)).unwrap();
        turned.rotation * Vec3::X
    };
    let first = arm(&game);
    game.run(0.1);
    let second = arm(&game);
    let turned = first.angle_between(second).to_degrees();
    assert!((turned - 9.0).abs() < 0.5, "{turned}");
    assert!(first.cross(second).y < 0.0, "{first} {second}");

    let ahead = Quat::from_rotation_y(-0.5) * second * 4.0;
    put(&mut game, ahead.with_y(STANDING));
    game.forget_cues();
    game.run_until("a hit", 2.0, |game| !game.map_cues().is_empty());
    game.frame();
    let velocity = game.get::<LinearVelocity>().0;
    assert!(
        velocity.y > 8.0 && velocity.xz().length() > 15.0,
        "{velocity}"
    );
}

#[test]
fn jump_pads_and_trigger_bounces_work() {
    let map = with(
        flat_map(),
        json!({ "network": { "zones": [
            {
                "kind": "jump_pad",
                "push": 30.0,
                "part": null,
                "shape": volume([10.0, 0.5, 0.0], [4.0, 1.0, 4.0]),
            },
        ]}}),
    );
    let mut game = Game::practice_on(map, &[FRIEND]);
    game.wait_for_everybody();
    game.stand_at(0.0, 0.0);
    game.forget_cues();
    game.set(Position(Vec3::new(10.0, STANDING + 2.0, 0.0)));
    game.run_until("the jump", 1.0, |game| {
        game.get::<LinearVelocity>().0.y > 20.0
    });
    assert!(matches!(game.map_cues(), [MapCue::Bounced { .. }]));

    // Whoever flies through the walls to look at a map feels nothing.
    game.stand_at(0.0, 0.0);
    game.forget_cues();
    let own = game.own();
    let mut controller = game.app.world_mut().get_mut::<FpsController>(own).unwrap();
    controller.noclip = true;
    game.set(Position(Vec3::new(10.0, STANDING, 0.0)));
    game.run(0.5);
    assert_eq!(game.map_cues(), []);
}

#[test]
fn whoever_falls_into_the_water_splashes() {
    let surface = json!({
        "kind": "splash",
        "is_lava": false,
        "part": null,
        "shape": volume([0.0, -10.0, 0.0], [800.0, 0.4, 800.0]),
    });
    let map = with(flat_map(), json!({ "network": { "zones": [surface] } }));
    let mut game = Game::practice_on(map, &[FRIEND]);
    game.wait_for_everybody();
    // The floor ends at x = 200.
    let sink = |game: &mut Game, metres_per_second: f32| {
        game.bots[0].go_to(Vec3::new(203.0, 0.0, 0.0));
        game.run(1.0);
        game.forget_cues();
        let (step, mut depth) = (metres_per_second * FRAME as f32, 0.0);
        while depth < 12.0 {
            depth += step;
            game.bots[0].go_to(Vec3::new(203.0, -depth, 0.0));
            game.frame();
        }
        game.map_cues().to_vec()
    };
    game.stand_at(100.0, 0.0);
    assert_eq!(sink(&mut game, 8.0), [], "too far away to see it");
    game.stand_at(195.0, 0.0);
    assert_eq!(sink(&mut game, 1.5), [], "too slow");
    let cues = sink(&mut game, 8.0);
    let [
        MapCue::Splashed {
            place,
            is_lava: false,
        },
    ] = cues[..]
    else {
        panic!("one splash: {cues:?}");
    };
    // The soles are 1.9 m below the middle.
    assert!(
        (place - Vec3::new(203.0, -8.0, 0.0)).length() < 0.3,
        "{place}"
    );

    game.forget_cues();
    put(&mut game, Vec3::new(205.0, -3.0, 0.0));
    game.run(1.2);
    assert!(matches!(game.map_cues(), [MapCue::Splashed { .. }]));
}

fn stone(index: i32, x: f32) -> Value {
    json!({
        "kind": "pane",
        "position": [x, 10.0, 0.0],
        "rotation": UPRIGHT,
        "id": 20 + index,
        "index": index,
    })
}

fn stones() -> Value {
    let size = [6.0, 0.5, 6.0];
    let zone = |part| {
        json!({
            "kind": "pane",
            "part": part,
            "shape": volume([0.0, 0.0, 0.0], size),
        })
    };
    let map = with_part(
        flat_map(),
        stone(0, -4.0),
        json!([block_of(0, [0.0; 3], size)]),
        json!([zone(0)]),
    );
    let map = with_part(
        map,
        stone(1, 4.0),
        json!([block_of(1, [0.0; 3], size)]),
        json!([zone(1)]),
    );
    let object = |index: i32| json!({ "id": 20 + index, "kind": "stone", "position": [0, 10, 0] });
    with(
        map,
        json!({ "network": { "objects": [object(0), object(1)] } }),
    )
}

#[test]
fn one_of_two_stones_breaks() {
    let mut game = Game::play_on(stones(), ModeKind::SteppingStones, &[FRIEND, STRANGER]);
    let solid = game.round().facts().solid_stones.clone();
    assert_eq!(solid.len(), 1);
    let solid = usize::try_from(solid[0]).unwrap();
    let x = |stone: usize| if stone == 0 { -4.0 } else { 4.0 };
    put(&mut game, Vec3::new(x(solid), 13.0, 0.0));
    game.run(1.5);
    let height = game.position().y;
    assert!((height - 12.15).abs() < 0.05, "the solid stone: {height}");
    assert!(!is_away(&game, solid));

    put(&mut game, Vec3::new(x(1 - solid), 13.0, 0.0));
    game.run(1.5);
    let height = game.position().y;
    assert!((height - STANDING).abs() < 0.05, "the other one: {height}");
    assert!(is_away(&game, 1 - solid));
    assert!(matches!(game.map_cues(), [MapCue::StoneBroken { .. }]));
    let object = 20 + i32::try_from(1 - solid).unwrap();
    let heard = |news: &fps_controller::net::client::News| matches!(news, fps_controller::net::client::News::Round(Effect::Interacted { player: ME, object: broken }) if *broken == object);
    assert_eq!(
        game.bots[0].news.iter().filter(|news| heard(news)).count(),
        1,
        "everybody hears of it once"
    );
}

#[test]
fn a_friend_breaks_a_stone_as_well() {
    let mut game = Game::play_on(stones(), ModeKind::SteppingStones, &[FRIEND, STRANGER]);
    let solid = usize::try_from(game.round().facts().solid_stones[0]).unwrap();
    let broken = 1 - solid;
    let object = 20 + i32::try_from(broken).unwrap();
    game.bots[0].act(|client, link| client.interact(link, object));
    game.run(0.1);
    assert!(is_away(&game, broken));
    assert!(!is_away(&game, solid));
}

fn tile(index: i32) -> (Value, Value) {
    let x = 6.0 + 8.0 * index as f32;
    (
        json!({
            "kind": "tile",
            "position": [x, 0.25, 0.0],
            "rotation": UPRIGHT,
            "index": index,
            "inward": [0.0, -1.0, 0.0],
        }),
        json!({
            "kind": "tile",
            "index": index,
            "part": null,
            "shape": volume([x, 0.5, 0.0], [6.0, 1.0, 6.0]),
        }),
    )
}

#[test]
fn tiles_take_the_colour_of_whoever_steps_on_them() {
    let map = (0..3).fold(flat_map(), |map, index| {
        let (part, zone) = tile(index);
        with_part(map, part, json!([]), json!([zone]))
    });
    let mut game = Game::play_on(map, ModeKind::TileDrive, &[FRIEND, STRANGER]);
    let team = |game: &Game, player: PlayerId| {
        let team = game.round().facts().teams[&player];
        Some(usize::try_from(team).unwrap())
    };
    let color = |game: &Game, part| {
        game.app
            .world()
            .get::<Tile>(piece(game, part))
            .unwrap()
            .team
    };
    // Whoever has stood on a tile since before the round does not paint it.
    game.bots[0].go_to(Vec3::new(-10.0, STANDING, 8.0));
    game.bots[1].go_to(Vec3::new(-10.0, STANDING, -8.0));
    game.stand_at(-10.0, 0.0);
    assert_eq!(color(&game, 0), None);
    game.stand_at(6.0, 0.0);
    assert_eq!(color(&game, 0), team(&game, ME));
    assert_eq!(color(&game, 1), None);
    let depth = place(&game, piece(&game, 0)).y;
    assert!((depth - 0.1).abs() < 0.001, "it gives way: {depth}");
    game.bots[0].go_to(Vec3::new(22.0, STANDING, 0.0));
    game.run(0.6);
    assert_eq!(color(&game, 2), team(&game, FRIEND));
    game.stand_at(0.0, 0.0);
    let depth = place(&game, piece(&game, 0)).y;
    assert!((depth - 0.25).abs() < 0.001, "it comes back: {depth}");
}

#[test]
fn a_tile_without_a_number_takes_colours_as_well() {
    let (part, zone) = tile(-1);
    let map = with_part(flat_map(), part, json!([]), json!([zone]));
    let mut game = Game::play_on(map, ModeKind::TileDrive, &[FRIEND, STRANGER]);
    game.stand_at(10.0, 10.0);
    game.stand_at(-2.0, 0.0);
    let team = game.round().facts().teams[&ME];
    let tile = game.app.world().get::<Tile>(piece(&game, 0)).unwrap();
    assert_eq!(tile.team, usize::try_from(team).ok());
    // The host counts it as the first one, like the original.
    let own = vector(game.position());
    let world = game.app.world_mut();
    let numbers = world.run_system_once(move |world: MapWorld| world.tiles(own));
    assert_eq!(numbers.expect("the host can look"), [0]);
}

/// Half a turn: the front of the ladder looks along +z, away from the wall.
const TOWARDS_Z: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

#[test]
fn a_ladder_leads_up_a_wall() {
    // As the importer writes the ladders of the maps: 3 m of it are below its own place.
    let corners =
        [-3.0, 7.0].map(|y| [-1.0, 1.0].map(|x| [json!([x, y, -0.25]), json!([x, y, 0.0])]));
    let ladder = json!({
        "shape": "hull",
        "kind": "ladder",
        "sensor": true,
        "pos": [0.0, FLOOR + 3.0, -10.0],
        "rot": TOWARDS_Z,
        "points": corners.as_flattened().as_flattened(),
    });
    let wall = block([0.0, FLOOR + 5.0, -15.0], [20.0, 10.0, 10.0]);
    let map = with(flat_map(), json!({ "colliders": [wall, ladder] }));
    let mut game = Game::practice_on(map, &[]);
    game.wait_for_everybody();
    game.stand_at(0.0, -8.0);
    game.press(KeyCode::KeyW);
    game.run(1.0);
    let climbing = game.position();
    assert!(climbing.y > STANDING + 2.0, "it climbs: {climbing}");
    game.run_until("the way over the edge", 5.0, |game| {
        game.position().z < -11.0
    });
    game.release(KeyCode::KeyW);
    game.run(1.0);
    let end = game.position();
    assert!(
        (end.y - STANDING - 10.0).abs() < 0.1,
        "it stands there: {end}"
    );
}

#[test]
fn some_parts_belong_to_one_mode_and_some_to_all_others() {
    let part = |kind: &str| {
        json!({
            "kind": kind,
            "position": [40.0, 0.0, 0.0],
            "rotation": UPRIGHT,
            // Tag.
            "mode": 4,
        })
    };
    let colliders = json!([
        block_of(0, [0.0; 3], [1.0; 3]),
        block_of(1, [0.0; 3], [1.0; 3])
    ]);
    let map = with_part(flat_map(), part("only_in"), colliders, json!([]));
    let map = with_part(map, part("not_in"), json!([]), json!([]));
    let mut game = Game::on(map, ModeKind::Tag, &[FRIEND, STRANGER]);
    game.wait_for_everybody();
    assert_eq!([0, 1].map(|part| is_away(&game, part)), [true, false]);
    game.start_round();
    game.run(0.1);
    assert_eq!([0, 1].map(|part| is_away(&game, part)), [false, true]);
}

fn lava_map() -> Value {
    let platform = json!({
        "kind": "platform",
        "position": [0.0, 10.0, 0.0],
        "rotation": UPRIGHT,
        "distance": 12.0,
    });
    let start = json!({
        "kind": "start_platform",
        "position": [0.0, 10.0, 0.0],
        "rotation": UPRIGHT,
    });
    let size = [8.0, 1.0, 8.0];
    let map = with_part(
        flat_map(),
        start,
        json!([block_of(0, [0.0; 3], size)]),
        json!([]),
    );
    with_part(
        map,
        platform,
        json!([block_of(1, [0.0; 3], size)]),
        json!([]),
    )
}

#[test]
fn platforms_stand_in_rings_and_sink() {
    let mut game = Game::on(lava_map(), ModeKind::FallingPlatforms, &[FRIEND, STRANGER]);
    game.start_round();
    let count = |game: &mut Game| {
        let world = game.app.world_mut();
        world.query::<&Piece>().iter(world).count()
    };
    // Four for each of the three players, and the one in the middle.
    assert_eq!(count(&mut game), 13);
    let mut places: Vec<Vec3> = {
        let world = game.app.world_mut();
        world
            .query_filtered::<&Transform, With<Piece>>()
            .iter(world)
            .map(|place| place.translation)
            .collect()
    };
    places.sort_by(|a, b| a.length().total_cmp(&b.length()));
    let rings: Vec<i32> = places
        .iter()
        .map(|place| (place.xz().length() / 12.0).round() as i32)
        .collect();
    assert_eq!(rings, [0, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2]);
    let own = game.position();
    assert!(own.y > 11.0, "everybody starts on a platform: {own}");
    game.run_until("the round", 15.0, |game| {
        game.round().phase() == ModeState::Playing
    });
    game.run(4.8);
    assert_eq!(count(&mut game), 11, "two have sunk");
    let broken = |cue: &&MapCue| matches!(cue, MapCue::PlatformBroken { .. });
    assert_eq!(game.map_cues().iter().filter(broken).count(), 2);
}

/// The blocks fall to a floor at -21, below the one of this map.
fn map_with_a_falling_block() -> Value {
    let part = json!({
        "kind": "falling_block",
        "position": [0.0, 0.0, 0.0],
        "rotation": UPRIGHT,
    });
    with_part(
        flat_map(),
        part,
        json!([block_of(0, [0.0, -0.5, 0.0], [16.0, 3.0, 16.0])]),
        json!([]),
    )
}

#[test]
fn a_landing_block_shakes_the_view_of_the_dead() {
    let map = map_with_a_falling_block();
    let mut game = Game::play_on(map, ModeKind::Tag, &[FRIEND, STRANGER]);
    put(&mut game, Vec3::new(300.0, -30.0, 0.0));
    game.run_until("the death", 2.0, |game| !game.present());
    game.run_until("the view of somebody else", 6.0, |game| {
        game.view().watched().is_some()
    });
    game.run(1.0);
    let shakes = |game: &mut Game| {
        let world = game.app.world_mut();
        let mut cameras = world.query::<&FpsCamera>();
        let camera = cameras.single(world).expect("one camera");
        let mut shakes = camera.shaker.instances.iter();
        shakes.any(|shake| shake.params == ShakePreset::MEDIUM)
    };
    let seed = HostPacket::BlockCrush {
        speed: 1.0,
        seed: 0,
    };
    hear(&mut game, seed);
    game.run(2.0);
    assert!(!shakes(&mut game));
    game.run_until("the shake", 2.0, shakes);
}

#[test]
fn a_block_kills_whoever_stands_below() {
    let map = map_with_a_falling_block();
    let mut game = Game::play_on(map, ModeKind::Tag, &[FRIEND, STRANGER]);
    // Seed 0 is the place at x 8 and Unity's z 24.
    put(&mut game, Vec3::new(8.0, STANDING, -24.0));
    let seed = HostPacket::BlockCrush {
        speed: 1.0,
        seed: 0,
    };
    hear(&mut game, seed);
    game.run(1.0);
    assert!(game.present());
    // It grows for 1.25 s, waits for 1 s and falls 66 m at 80 m/s.
    game.run_until("the block", 2.5, |game| !game.present());
    assert!(game.now > 0.0);
}

#[test]
fn a_slab_spares_whoever_stands_in_a_hole() {
    for (x, dies) in [(20.0, false), (12.0, true)] {
        let mut game = Game::play(ModeKind::Tag, &[FRIEND, STRANGER]);
        // The holes of seed 0 are at 20 20, 28 28, 28 -28 and 4 4 in Unity's axes.
        put(&mut game, Vec3::new(x, STANDING, -20.0));
        hear(
            &mut game,
            HostPacket::FallingBlocks {
                holes: 4,
                speed: 1.0,
                seed: 0,
            },
        );
        // 17 m at 12 m/s, 2.4 s, and then at 80 m/s.
        game.run(3.7);
        assert!(game.present(), "the slab is still above");
        game.run(1.2);
        assert_eq!(game.present(), !dies, "at {x}");
    }
}

fn stage_map() -> Value {
    let button = |index: i32| {
        json!({
            "kind": "stage_button",
            "position": [-4.0 + 2.0 * index as f32, 1.2, -40.0],
            "rotation": UPRIGHT,
            "index": index,
        })
    };
    let stage = json!({
        "kind": "stage",
        "position": [0.0, 0.0, -40.0],
        "rotation": UPRIGHT,
    });
    let map = with_part(
        flat_map(),
        stage,
        json!([]),
        json!([{
            "kind": "stage",
            "push": [0.0, 15.0, 20.0],
            "part": 0,
            "shape": volume([0.0, 5.0, 0.0], [40.0, 10.0, 20.0]),
        }]),
    );
    (0..5).fold(map, |map, index| {
        let plate = json!([{
            "kind": "stage_button",
            "index": index,
            "part": index + 1,
            "shape": volume([-0.5, 0.65, 1.5], [0.6, 0.6, 0.33]),
        }]);
        with_part(map, button(index), json!([]), plate)
    })
}

#[test]
fn the_stage_is_only_open_for_whose_turn_it_is() {
    let mut game = Game::play_on(stage_map(), ModeKind::BustlingButtons, &[FRIEND, STRANGER]);
    game.run_until("the first turn", 5.0, |game| {
        game.round().facts().turn.is_some()
    });
    let turn = |game: &Game| game.round().facts().turn.unwrap().0;
    let pushed = |game: &mut Game| {
        put(game, Vec3::new(0.0, STANDING, -38.0));
        game.run(0.1);
        game.get::<LinearVelocity>().0.z > 10.0
    };
    // Everybody presses until it is this player's turn. A deadly button ends the others.
    for _ in 0..12 {
        let current = turn(&game);
        assert_eq!(is_away(&game, 0), current == ME);
        if current == ME {
            assert!(!pushed(&mut game), "this player may come in");
            break;
        }
        assert!(pushed(&mut game), "nobody else may");
        let button = (0..5)
            .find(|button| !game.round().facts().pressed.contains(button))
            .unwrap();
        for bot in &mut game.bots {
            if bot.id == current {
                bot.act(|client, link| client.press_button(link, button));
            }
        }
        let before = game.round().facts().turn;
        game.run_until("the next turn", 25.0, |game| {
            game.round().phase() != ModeState::Playing || game.round().facts().turn != before
        });
        if game.round().phase() != ModeState::Playing {
            return;
        }
    }
    let up = place(&game, piece(&game, 3));
    assert!(
        (up.y - 3.2).abs() < 0.01 || (up.y - 1.2).abs() < 0.01,
        "{up}"
    );
    // The button in the middle, or the one next to it.
    let button = [2, 1]
        .into_iter()
        .find(|button| !game.round().facts().pressed.contains(button));
    let Some(button) = button else {
        return;
    };
    let x = -4.0 + 2.0 * button as f32 - 0.5;
    game.stand_at(x, -37.0);
    game.tap(KeyCode::KeyE);
    game.run(0.1);
    assert!(game.round().facts().pressed.contains(&button));
    assert!(game.round().frozen(), "whoever presses has to wait");
}

#[test]
fn lava_burns_quietly() {
    let lava = json!({
        "kind": "pulsing_lava",
        "position": [0.0, -8.0, 0.0],
        "rotation": UPRIGHT,
        "height": 8.5,
        "low": 1.0,
        "high": 3.0,
        "move": 1.0,
    });
    let map = with_part(flat_map(), lava, json!([]), json!([]));
    let mut game = Game::play_on(map, ModeKind::Tag, &[FRIEND, STRANGER]);
    // Up from 2 to 5 s, and down again at 6 s.
    game.run(5.9);
    let health = game.round().health();
    assert!((28..=52).contains(&health), "about five times 12: {health}");
    let sirens: Vec<bool> = game
        .map_cues()
        .iter()
        .filter_map(|cue| match cue {
            MapCue::Siren { on } => Some(*on),
            _ => None,
        })
        .collect();
    assert_eq!(sirens.first(), Some(&true));
    let burns = game.map_cues().iter().filter(|cue| **cue == MapCue::Burnt);
    assert_eq!(burns.count() as i32, (FULL_HEALTH - health) / 12);
    assert_eq!(
        game.bots[0].round().player(ME).map(|me| me.alive),
        Some(true)
    );
}

#[test]
fn the_statue_turns_away_when_the_round_begins() {
    let statue = json!({
        "kind": "statue",
        "position": [0.0, 0.0, -40.0],
        "rotation": UPRIGHT,
    });
    let map = with_part(flat_map(), statue, json!([]), json!([]));
    let mut game = Game::play_on(map, ModeKind::Tag, &[FRIEND, STRANGER]);
    let turns = |game: &Game| -> Vec<MapCue> { game.map_cues().to_vec() };
    assert_eq!(turns(&game), [MapCue::StatueTurns { red: false }]);
    let look = HostPacket::RedLight {
        red: true,
        seconds: 0.5,
    };
    hear(&mut game, look);
    game.run(0.1);
    assert_eq!(turns(&game)[1..], [MapCue::StatueTurns { red: true }]);
}

#[test]
fn whoever_stands_behind_a_player_is_hidden_from_the_statue() {
    let head = json!({ "network": { "statue": [0.0, 2.5, -40.0] } });
    let map = with(flat_map(), head);
    let mut game = Game::play_on(map, ModeKind::Tag, &[FRIEND, STRANGER]);
    game.bots[0].go_to(vector(Vec3::new(0.0, STANDING, 10.0)));
    game.bots[1].go_to(vector(Vec3::new(8.0, STANDING, 5.0)));
    game.run(2.0);
    let seen = |game: &mut Game, x: f32| {
        game.stand_at(x, 0.0);
        let own = vector(game.position());
        let bots = game.bots.iter().filter_map(|bot| Some((bot.id, bot.body?)));
        let mut players: Vec<(PlayerId, Vec3)> =
            bots.map(|(id, body)| (id, body.position)).collect();
        players.push((ME, own));
        let look = move |world: MapWorld| {
            players
                .iter()
                .map(|(player, at)| world.statue_sees(*player, *at))
                .collect::<Vec<bool>>()
        };
        let world = game.app.world_mut();
        world.run_system_once(look).expect("the statue can look")
    };
    assert_eq!(seen(&mut game, 0.0), [false, true, true]);
    assert_eq!(seen(&mut game, -8.0), [true, true, true]);
}

#[test]
fn a_boulder_rolls_through_players_and_throws_them() {
    let boulder = json!({
        "kind": "boulder",
        "position": [0.0, 0.0, 0.0],
        "rotation": UPRIGHT,
    });
    let zone = json!({
        "kind": "bounce",
        "rest": 0.1,
        "push": 50.0,
        "lift": 5.0,
        "damage": 5,
        "direction": [0.0, 0.0, 1.0],
        "middle": [0.0, 0.0, 0.0],
        "stops_fall": false,
        "part": 0,
        "shape": { "form": "ball", "center": [0.0, 0.0, 0.0], "radius": 4.1685 },
    });
    let map = with(
        with_part(flat_map(), boulder, json!([]), json!([zone])),
        json!({ "network": { "boulders": [[50.0, 30.0, 0.0]] } }),
    );
    let mut game = Game::play_on(map, ModeKind::Tag, &[FRIEND, STRANGER]);
    put(&mut game, Vec3::new(52.0, STANDING, 0.0));
    hear(&mut game, HostPacket::SpawnBoulder { spawner: 0 });
    hear(&mut game, HostPacket::SpawnBoulder { spawner: 7 });
    game.run_until("the hit", 2.0, |game| !game.map_cues().is_empty());
    game.frame();
    let velocity = game.get::<LinearVelocity>().0;
    assert!(velocity.x > 5.0, "{velocity}");
    let world = game.app.world_mut();
    let place = world
        .query_filtered::<&Transform, With<Piece>>()
        .single(world)
        .expect("one boulder")
        .translation;
    assert!(
        (3.5..=8.0).contains(&place.y),
        "it lies on the ground: {place}"
    );
    game.run(0.3);
    let cost = 100 - game.round().health();
    assert_eq!(cost % 5, 0);
    assert!(cost >= 5);
    game.run(10.0);
    let world = game.app.world_mut();
    assert_eq!(world.query::<&Piece>().iter(world).count(), 0);
}

#[test]
fn the_picture_of_the_map_flies() {
    let mut map = flat_map();
    map["network"]["overview"] = json!({
        "position": [50.0, 20.0, 0.0],
        "rotation": UPRIGHT,
        "field_of_view": 60.0,
        "orbit": { "center": [0.0, 0.0, 0.0], "speed": 10.0 },
    });
    let mut game = Game::on(map, ModeKind::Tag, &[FRIEND, STRANGER]);
    game.start_round();
    assert!(matches!(game.view(), View::Overview { .. }));
    let from = game.camera();
    game.run(1.0);
    let to = game.camera();
    let turned = from.translation.xz().angle_to(to.translation.xz());
    assert!((turned.abs().to_degrees() - 10.0).abs() < 0.3, "{turned}");
    assert!(to.forward().dot(-to.translation.normalize()) > 0.999);
    assert_eq!(vector(vector(to.translation)), to.translation);
}

/// The hips of the crab stand 1 m above the ground, 4 m high and 10 m wide.
fn crab_map() -> Value {
    let hips = json!({
        "name": "Hips",
        "position": [0.0, -0.5, 0.0],
        "rotation": UPRIGHT,
        "middle": [0.0, 0.0, 0.0],
        "size": [10.0, 4.0, 10.0],
        "bounce": {
            "rest": 0.5,
            "push": 20.0,
            "lift": 10.0,
            "damage": 10,
            "direction": [0.0, 0.0, 0.0],
            "middle": [0.0, 0.0, 0.0],
            "stops_fall": false,
        },
    });
    let crab = json!({
        "position": [0.0, FLOOR + 3.5, 0.0],
        "rotation": UPRIGHT,
        "ring": [0.0, FLOOR + 0.6, 0.0],
        "bones": [hips],
    });
    with(flat_map(), json!({ "network": { "crab": crab } }))
}

/// The crab has just appeared in the first round, and this player stands somewhere. The host
/// begins with its own attacks five seconds later.
fn crab_game(x: f32, z: f32) -> Game {
    let mut game = Game::play_on(crab_map(), ModeKind::CrabFight, &[FRIEND]);
    game.bots[0].go_to(Vec3::new(-150.0, STANDING, 0.0));
    game.stand_at(x, z);
    game.run_until("the crab", 3.0, |game| {
        game.crab_cues().contains(&CrabCue::Appears)
    });
    game
}

fn landings(game: &Game) -> Vec<Vec3> {
    let cues = game.crab_cues().iter();
    cues.filter_map(|cue| match cue {
        CrabCue::Lands { place } => Some(*place),
        _ => None,
    })
    .collect()
}

fn is_near(place: Vec3, expected: [f32; 3]) -> bool {
    place.distance(Vec3::from(expected)) < 0.02
}

#[test]
fn the_crab_throws_whoever_is_near_when_it_lands() {
    let mut game = Game::play_on(crab_map(), ModeKind::CrabFight, &[FRIEND]);
    game.stand_at(15.0, 0.0);
    // It comes 2.5 s after the start.
    game.run(2.1);
    assert_eq!(game.count::<Crab>(), 0);
    game.run(0.2);
    assert_eq!(game.crab_cues(), [CrabCue::Appears]);
    assert_eq!(game.count::<Crab>(), 1);
    // Four fifths of the full strength arrive at 15 m.
    game.run(1.3);
    assert_eq!(game.round().health(), FULL_HEALTH);
    game.run(0.2);
    assert!(is_near(landings(&game)[0], [0.0, 0.0, 0.0]));
    assert_eq!(game.round().health(), FULL_HEALTH - 27);
    let velocity = game.get::<LinearVelocity>().0;
    assert!(velocity.x > 20.0 && velocity.y > 10.0, "{velocity}");
}

#[test]
fn whoever_jumps_escapes_the_shock_wave() {
    let jump = HostPacket::CrabAnimation { animation: 0 };
    for jumps in [false, true] {
        let mut game = crab_game(40.0, 0.0);
        game.run(1.6);
        game.forget_cues();
        hear(&mut game, jump.clone());
        game.run(2.1);
        assert_eq!(game.crab_cues(), [CrabCue::Sounds(CrabSound::Jump)]);
        game.run(0.1);
        assert_eq!(landings(&game).len(), 1);
        assert_eq!(game.count::<Ring>(), 1);
        // It comes to 40 m within a second.
        game.run(0.7);
        assert_eq!(game.round().health(), FULL_HEALTH);
        if jumps {
            put(&mut game, Vec3::new(40.0, STANDING + 8.0, 0.0));
        }
        game.run(0.35);
        let velocity = game.get::<LinearVelocity>().0;
        let lost = FULL_HEALTH - game.round().health();
        assert_eq!(lost, if jumps { 0 } else { 35 }, "{velocity}");
        assert_eq!(velocity.x > 20.0, !jumps, "{velocity}");
        assert_eq!(game.map_cues().is_empty(), jumps);
        game.run(2.0);
        assert_eq!(game.count::<Ring>(), 0);
        assert_eq!(FULL_HEALTH - game.round().health(), lost);
    }
}

#[test]
fn a_fire_ball_falls_on_its_mark() {
    let mut game = crab_game(62.5, 0.0);
    game.run(1.6);
    game.forget_cues();
    let ball = HostPacket::CrabAttack {
        position: vector(Vec3::new(60.0, 45.0, 0.0)),
        attack: 0,
    };
    hear(&mut game, ball.clone());
    game.run(0.3);
    assert_eq!((game.count::<FireBall>(), game.count::<Mark>()), (1, 1));
    let world = game.app.world_mut();
    let mark = world.query_filtered::<&Transform, With<Mark>>();
    let mark = *{ mark }.single(world).expect("one mark");
    assert!(is_near(mark.translation, [60.0, FLOOR, 0.0]));
    assert!((5.5..7.0).contains(&mark.scale.x), "{}", mark.scale);
    game.run(0.3);
    assert_eq!((game.count::<FireBall>(), game.count::<Mark>()), (0, 0));
    let burst = game.crab_cues().iter().find_map(|cue| match cue {
        CrabCue::BallBursts { place, normal } => Some((*place, *normal)),
        _ => None,
    });
    let (place, normal) = burst.expect("a burst");
    assert!(is_near(place, [60.0, FLOOR + 1.75, 0.0]), "{place}");
    assert!(normal.y > 0.999, "{normal}");
    game.run(0.1);
    assert_eq!(game.round().health(), FULL_HEALTH - 45);
    assert!(game.get::<LinearVelocity>().y > 5.0);
    // The next one is too far away.
    put(&mut game, Vec3::new(66.0, STANDING, 0.0));
    hear(&mut game, ball);
    game.run(0.8);
    assert_eq!(game.count::<FireBall>(), 0);
    assert_eq!(game.round().health(), FULL_HEALTH - 45);
}

#[test]
fn spikes_come_out_of_their_mark() {
    let mut game = crab_game(60.0, -20.0);
    game.run(1.6);
    game.forget_cues();
    let spikes = HostPacket::CrabAttack {
        position: vector(Vec3::new(60.0, 3.0, -20.0)),
        attack: 1,
    };
    hear(&mut game, spikes);
    game.run(0.9);
    assert_eq!(game.count::<Mark>(), 1);
    assert_eq!(game.round().health(), FULL_HEALTH);
    game.run(0.2);
    assert_eq!(game.count::<Mark>(), 0);
    let [CrabCue::SpikesRise { place }] = game.crab_cues() else {
        panic!("{:?}", game.crab_cues());
    };
    assert!(is_near(*place, [60.0, FLOOR, -20.0]), "{place}");
    assert!(game.get::<LinearVelocity>().y > 40.0);
    game.run(0.1);
    assert_eq!(game.round().health(), FULL_HEALTH - 40);
}

/// The crab stands between the sky and the ground, and belongs to neither.
#[test]
fn nobody_is_safe_under_the_crab() {
    let mut game = crab_game(60.0, 0.0);
    game.run(1.6);
    game.forget_cues();
    let attack = |place: Vec3, attack| HostPacket::CrabAttack {
        position: vector(place),
        attack,
    };
    // A ball bursts on its back. Somebody beside it is far below, but gets all of it.
    put(&mut game, Vec3::new(8.0, STANDING, -0.6));
    let health = game.round().health();
    hear(&mut game, attack(Vec3::new(4.5, 45.0, 0.0), 0));
    game.run(0.2);
    let mark = |game: &mut Game| {
        let world = game.app.world_mut();
        let mut marks = world.query_filtered::<&Transform, With<Mark>>();
        marks.single(world).expect("one mark").translation
    };
    let place = mark(&mut game);
    assert!(is_near(place, [4.5, FLOOR, 0.0]), "{place}");
    game.run(0.5);
    let burst = game.crab_cues().iter().find_map(|cue| match cue {
        CrabCue::BallBursts { place, .. } => Some(*place),
        _ => None,
    });
    let burst = burst.expect("a burst");
    assert!(is_near(burst, [4.5, FLOOR + 5.0 + 1.75, 0.0]), "{burst}");
    assert_eq!(game.round().health(), health - 45);

    hear(&mut game, attack(Vec3::new(2.0, 3.0, 1.0), 1));
    game.run(0.5);
    let place = mark(&mut game);
    assert!(is_near(place, [2.0, FLOOR, 1.0]), "{place}");
}

#[test]
fn the_crab_turns_to_its_target_and_its_body_pushes() {
    let mut game = crab_game(80.0, 0.0);
    game.run(1.0);
    hear(&mut game, HostPacket::CrabTarget { player: ME });
    let place = |game: &Game| game.app.world().resource::<Boss>().place();
    let angle = |game: &Game| place(game).forward().angle_between(Vec3::X).to_degrees();
    game.run(0.1);
    let before = angle(&game);
    game.run(1.0);
    let turned = before - angle(&game);
    assert!((turned - 20.0).abs() < 1.0, "{turned}");
    let world = game.app.world_mut();
    let body = world.query_filtered::<&Transform, With<Crab>>();
    let body = *{ body }.single(world).expect("one bone");
    let gap = body.rotation.angle_between(place(&game).rotation);
    assert!(gap < 0.02, "{gap}");
    // Whoever runs into it flies back.
    let health = game.round().health();
    let ahead = place(&game).forward();
    put(&mut game, (ahead * 5.8).with_y(STANDING));
    game.set(LinearVelocity(ahead * -15.0));
    game.run(0.2);
    let away = game.get::<LinearVelocity>().0;
    assert!(away.dot(*ahead) > 10.0, "{away}");
    assert_eq!(game.round().health(), health - 10);
    // A dead one does not throw anybody any more.
    put(&mut game, (ahead * 20.0).with_y(STANDING));
    hear(&mut game, HostPacket::CrabAnimation { animation: 5 });
    game.run(1.0);
    put(&mut game, (ahead * 5.8).with_y(STANDING));
    game.set(LinearVelocity(ahead * -15.0));
    game.run(0.2);
    let away = game.get::<LinearVelocity>().0;
    assert!(away.dot(*ahead) < 1.0, "{away}");
    assert_eq!(game.round().health(), health - 10);
}

#[test]
fn snowballs_hurt_the_crab() {
    let mut game = crab_game(0.0, -26.0);
    // It lands far enough away to leave most of the health.
    game.run(1.5);
    put(&mut game, Vec3::new(0.0, STANDING, -26.0));
    game.set(FpsLook::default());
    game.run(0.3);
    game.tap(KeyCode::KeyE);
    game.run(0.7);
    let held = game.online().client().hands().held();
    assert_eq!(held.map(|held| held.item), Some(SNOWBALL));
    game.set(FpsLook {
        yaw: 180.0,
        pitch: 0.0,
    });
    game.run(0.1);
    game.forget_cues();
    game.click(MouseButton::Left);
    game.run(0.5);
    let hit = game.cues().iter().find_map(|cue| match cue {
        CombatCue::Hurt { item, damage, .. } => Some((*item, *damage)),
        _ => None,
    });
    assert_eq!(hit, Some((SNOWBALL, 1)), "{:?}", game.cues());
    // The host tells it once per second. Two players need more than sixteen balls.
    game.run(1.1);
    let health = game.round().facts().crab_health;
    assert_eq!(health, 100.0 - 6.0 / 2.0);
}
