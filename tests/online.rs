//! The network layer connected to the real controller and physics: this player's body and
//! camera, the bodies of the others, and what players do to each other.

mod common;

use avian3d::prelude::*;
use bevy::prelude::*;
use common::*;
use fps_controller::controller::*;
use fps_controller::net::convert::vector;
use fps_controller::net::host::HostSettings;
use fps_controller::net::items::{BAT, PISTOL, REVOLVER, SNOWBALL};
use fps_controller::net::packet::{CHANNEL_FROM_HOST, HostPacket, ModeState, PlayerId};
use fps_controller::net::round::FULL_HEALTH;
use fps_controller::net::tables::ModeKind;
use fps_controller::net::transport::Incoming;
use fps_controller::online::MapCue;
use fps_controller::online::Online;
use fps_controller::online::aim::{Bones, HURT_BOXES};
use fps_controller::online::combat::{CombatCue, Snowball};
use fps_controller::online::others::OtherPlayerModel;
use fps_controller::online::things::DroppedItem;
use fps_controller::online::view::View;
use fps_controller::voice::microphone::Pieces;
use fps_controller::voice::speech::{FRAME as SAMPLES, Packer, RATE};

#[test]
fn a_player_falls_into_the_lobby_and_everybody_sees_the_walk() {
    let mut game = Game::practice(&[FRIEND]);
    assert!(!game.present(), "nobody has a body before the host says so");
    game.run_until("this player's arrival", 5.0, Game::present);
    // The host's first own body appears 1.5 m above the ground, a little in the floor.
    let start = game.position();
    assert!((1.4..=2.0).contains(&start.y), "{start}");
    game.wait_for_everybody();
    game.run(1.5);
    let landed = game.position();
    assert!((landed.y - STANDING).abs() < 0.05, "{landed}");
    assert!(game.get::<Transform>().translation.distance(landed) < 0.05);

    // The first look goes towards the middle of the map.
    let to_middle = -landed.with_y(0.0).normalize();
    game.press(KeyCode::KeyW);
    game.run(2.0);
    game.release(KeyCode::KeyW);
    game.run(1.0);
    let walked = game.position();
    let way = (walked - landed).with_y(0.0);
    assert!(way.length() > 8.0, "{landed} -> {walked}");
    assert!(way.angle_between(to_middle) < 0.02, "{landed} -> {walked}");
    let seen = game.bots[0]
        .round()
        .player(ME)
        .expect("a body")
        .body
        .clone();
    assert!(vector(seen.position).distance(walked) < 0.05);
}

#[test]
fn other_players_have_solid_bodies() {
    let mut game = Game::practice(&[FRIEND, STRANGER]);
    game.wait_for_everybody();
    game.run(2.0);
    let friend = game.other(FRIEND).expect("a body for the friend");
    assert!(game.other(ME).is_none(), "the own body is the controller's");

    // The friend stands still, then walks through the place where this player stands.
    let own = game.position();
    let start = vector(own) + Vec3::X * 4.0;
    game.bots[0].go_to(start);
    game.run(1.0);
    let body = game.app.world().get::<Transform>(friend).expect("a place");
    assert!(body.translation.distance(vector(start)) < 0.05);
    for step in 0..100 {
        game.bots[0].go_to(start - Vec3::X * 0.06 * step as f32);
        game.frame();
    }
    game.run(0.5);
    let pushed = game.position();
    assert!(
        pushed.x < own.x - 2.0,
        "the friend walked through: {own} -> {pushed}"
    );
    let friend_place = game.app.world().get::<Transform>(friend).unwrap();
    let gap = friend_place.translation.xz().distance(pushed.xz());
    assert!(gap > 1.1, "two bodies of 0.6 m do not overlap: {gap}");

    // Whoever leaves takes the body along.
    game.lobby.leave(STRANGER);
    game.bots.pop();
    game.run(0.1);
    assert!(game.other(STRANGER).is_none());
    assert!(game.other(FRIEND).is_some());
}

#[test]
fn a_punch_throws_this_player_away() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.run(1.5);
    let own = vector(game.position());
    game.bots[0].go_to(own + Vec3::X * 2.0);
    game.run(0.5);
    let before = game.position();
    let punched = game.bots[0].act(|client, link| client.punch(link, Some(ME), Vec3::NEG_X));
    assert!(punched);
    game.run(0.05);
    let velocity = game.get::<LinearVelocity>().0;
    assert!(velocity.x < -7.0, "a punch adds 10 m/s: {velocity}");
    game.run(1.0);
    assert!(game.position().x < before.x - 1.5);
}

#[test]
fn a_deep_fall_hurts() {
    let mut game = Game::play(ModeKind::Tag, &[FRIEND, STRANGER]);
    let ground = game.position();
    game.set(Position(ground + Vec3::Y * 20.0));
    let mut speed = 0.0_f32;
    for _ in 0..500 {
        let velocity = game.get::<LinearVelocity>().0;
        speed = speed.max(-velocity.y);
        game.frame();
    }
    let lost = FULL_HEALTH - game.round().health();
    let expected = (speed - 30.0).powf(1.3) as i32;
    assert!((35.0..=60.0).contains(&speed), "{speed}");
    assert!(
        (expected - 1..=expected).contains(&lost),
        "{speed} m/s cost {lost}, not {expected}"
    );
}

#[test]
fn a_dead_player_comes_back_in_practice() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.run(1.5);
    game.set(FpsLook {
        yaw: 30.0,
        pitch: -10.0,
    });
    let place = Vec3::new(300.0, -30.0, 0.0);
    game.set(Position(place));
    game.run_until("the death", 2.0, |game| !game.present());
    assert!(matches!(game.view(), View::Dying(_)));
    assert!(!game.round().is_alive());
    game.run(1.0);
    let dead = game.position();
    game.run(0.5);
    assert_eq!(game.position(), dead, "the dead do not fall on");
    game.run_until("the return", 2.0, Game::present);
    assert_eq!(*game.view(), View::Eyes);
    let own = game.own();
    let look = game.app.world().get::<FpsLook>(own).expect("a view");
    assert_eq!((look.yaw, look.pitch), (30.0, -10.0));
    game.run(1.5);
    assert!((game.position().y - STANDING).abs() < 0.05);
    assert_eq!(game.round().health(), FULL_HEALTH);
}

#[test]
fn a_round_begins_with_a_picture_and_a_freeze() {
    let mut game = Game::new(ModeKind::Tag, &[FRIEND, STRANGER]);
    game.start_round();
    assert!(matches!(game.view(), View::Overview { watch: false, .. }));
    game.frame();
    game.frame();
    assert_eq!(game.camera().translation.y, 90.0);
    game.run(2.0);
    let start = game.position();
    game.press(KeyCode::KeyW);
    game.run(1.0);
    let waiting = game.position();
    assert!(waiting.distance(start) < 0.01, "frozen players do not walk");

    game.run_until("the end of the picture", 12.0, |game| {
        *game.view() == View::Eyes
    });
    assert_eq!(game.round().phase(), ModeState::Freeze);
    game.run_until("the round", 5.0, |game| {
        game.round().phase() == ModeState::Playing
    });
    game.run(0.5);
    assert!(game.position().distance(waiting) > 1.0);
}

#[test]
fn a_late_player_sees_the_map_until_they_have_seen_enough() {
    let mut game = Game::play(ModeKind::Tag, &[FRIEND, STRANGER]);
    let late = View::Overview {
        watch: true,
        camera: None,
    };
    game.app.insert_resource(late.clone());
    game.run(3.0);
    assert!(matches!(game.view(), View::Overview { .. }));
    game.app.world_mut().resource_mut::<View>().skip_overview();
    game.frame();
    assert!(game.view().watched().is_some());

    game.app.insert_resource(late);
    let left = game.round().seconds_left().expect("a clock");
    game.run(f64::from(left) - 2.2);
    assert!(matches!(game.view(), View::Overview { .. }));
    game.run(0.4);
    assert!(game.view().watched().is_some());
}

#[test]
fn the_dead_watch_the_living() {
    let mut game = Game::play(ModeKind::Tag, &[FRIEND, STRANGER]);
    game.set(Position(Vec3::new(300.0, -30.0, 0.0)));
    game.run_until("the death", 2.0, |game| !game.present());
    game.run(3.0);
    assert!(matches!(game.view(), View::Dying(_)));
    game.run(1.5);
    let watched = game.view().watched().expect("somebody lives");
    game.run(2.0);
    let entity = game.other(watched).expect("a body");
    let body = game
        .app
        .world()
        .get::<Transform>(entity)
        .unwrap()
        .translation;
    let camera = game.camera();
    let distance = camera.translation.distance(body);
    assert!((9.5..=10.1).contains(&distance), "{distance}");
    let towards = (body - camera.translation).normalize();
    assert!(camera.forward().dot(towards) > 0.999);

    // A click goes on to the next player, and a movement key lets the camera fly.
    game.click(MouseButton::Right);
    let next = game.view().watched().expect("somebody lives");
    assert_ne!(next, watched);
    game.run(1.0);
    let before = game.camera().translation;
    game.press(KeyCode::KeyW);
    game.run(1.0);
    game.release(KeyCode::KeyW);
    let after = game.camera().translation;
    assert!((14.0..=16.0).contains(&before.distance(after)));
    game.click(MouseButton::Left);
    game.frame();
    assert!(game.view().watched().is_some());
}

#[test]
fn a_lobby_that_ends_leaves_nothing_behind() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.run(0.5);
    game.app.world_mut().remove_resource::<Online>();
    game.app.update();
    game.app.update();
    assert!(game.other(FRIEND).is_none());
    assert_eq!(*game.view(), View::Eyes);
}

#[test]
fn whoever_the_host_sends_away_vanishes() {
    let mut game = Game::practice(&[FRIEND, STRANGER]);
    game.wait_for_everybody();
    game.run(0.5);
    let mut online = game.app.world_mut().resource_mut::<Online>();
    online.host().expect("the own lobby").kick(FRIEND);
    // The friend's game hears of it, but Steam still counts the friend.
    game.run(0.2);
    assert!(game.online().link().members().contains(&FRIEND));
    assert!(game.other(FRIEND).is_none());
    assert!(game.other(STRANGER).is_some());
}

#[test]
fn this_players_punch_pushes_whoever_is_in_front() {
    let mut game = Game::practice(&[FRIEND, STRANGER]);
    game.wait_for_everybody();
    // Packets have the opposite z. The two would push this player away on their way.
    game.bots[0].go_to(Vec3::new(0.3, STANDING, 2.5));
    game.bots[1].go_to(Vec3::new(0.0, STANDING, -2.0));
    game.run(1.0);
    game.stand_at(0.0, 0.0);
    game.click(MouseButton::Left);
    game.run(0.1);
    assert_eq!(game.cues(), [CombatCue::Punched]);
    let pushes = game.bots[0].pushes();
    assert_eq!(pushes.len(), 1);
    assert!(pushes[0].distance(Vec3::NEG_Z * 10.0) < 0.01, "{pushes:?}");
    assert!(game.bots[1].pushes().is_empty(), "behind the back");

    // The fist rests for 0.75 s, and a click in the meantime is lost.
    game.click(MouseButton::Left);
    game.run(1.0);
    assert_eq!(game.bots[0].pushes().len(), 1);
    // Nobody in reach.
    game.bots[0].go_to(Vec3::new(0.3, STANDING, 9.0));
    game.run(1.0);
    game.click(MouseButton::Left);
    game.run(0.2);
    assert_eq!(game.cues().len(), 2);
    assert_eq!(game.bots[0].pushes().len(), 1);
}

#[test]
fn a_bat_hits_after_a_moment_and_not_through_walls() {
    let mut game = Game::play(ModeKind::KingOfTheHill, &[FRIEND, STRANGER]);
    game.bots[0].go_to(Vec3::new(0.2, STANDING, 3.0));
    game.run(1.0);
    game.stand_at(0.0, 0.0);
    game.click(MouseButton::Left);
    game.run(0.1);
    let swing = CombatCue::Used {
        player: ME,
        item: BAT,
        aim: Vec3::NEG_Z,
    };
    assert_eq!(game.cues(), [swing]);
    assert!(game.bots[0].pushes().is_empty(), "the bat is on its way");
    game.run(0.2);
    let pushes = game.bots[0].pushes();
    assert_eq!(pushes.len(), 1);
    assert!((pushes[0].length() - 41.0).abs() < 0.01, "{pushes:?}");
    assert!(pushes[0].z < -40.0, "{pushes:?}");
    assert!(
        matches!(game.cues()[1], CombatCue::Hurt { damage: 0, .. }),
        "bats only push on the hill"
    );

    let wall = (
        Transform::from_xyz(0.0, 2.0, -1.5),
        RigidBody::Static,
        Collider::cuboid(8.0, 8.0, 0.2),
    );
    game.app.world_mut().spawn(wall);
    game.run(1.0);
    game.click(MouseButton::Left);
    game.run(0.5);
    assert_eq!(game.bots[0].pushes().len(), 1);
    assert!(matches!(
        game.cues().last(),
        Some(CombatCue::Struck { item: BAT, .. })
    ));
}

#[test]
fn a_blow_is_lost_when_the_weapon_is_taken_anew() {
    let mut game = Game::play(ModeKind::KingOfTheHill, &[FRIEND, STRANGER]);
    game.bots[0].go_to(Vec3::new(0.0, STANDING, 3.0));
    game.run(1.0);
    game.stand_at(0.0, 0.0);
    game.click(MouseButton::Left);
    game.run(0.1);
    assert_eq!(game.cues().len(), 1, "the bat is on its way");
    game.tap(KeyCode::Digit3);
    game.run(0.3);
    assert_eq!(game.cues().len(), 1);
    assert!(game.bots[0].pushes().is_empty());
    game.click(MouseButton::Left);
    game.run(0.1);
    assert_eq!(game.cues().len(), 1, "it cannot be used yet");
    game.run(0.2);
    game.click(MouseButton::Left);
    game.run(0.3);
    assert_eq!(game.bots[0].pushes().len(), 1);
}

/// A weapon in the hand that the host of the tests never gives away.
fn arm(game: &mut Game, item: i32) {
    let weapon = Incoming {
        from: ME,
        channel: CHANNEL_FROM_HOST,
        bytes: HostPacket::ForceGiveItem { item, object: 900 }.encode(),
    };
    game.lobby.inject(ME, weapon);
    game.run(0.1);
    let held = game.online().client().hands().held();
    assert_eq!(held.map(|held| held.item), Some(item));
    game.run(0.6);
}

#[test]
fn an_empty_weapon_clicks_no_faster_than_it_shoots() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    arm(&mut game, PISTOL);
    let clicks = |game: &mut Game| {
        game.forget_cues();
        let start = game.now;
        for _ in 0..30 {
            game.click(MouseButton::Left);
            game.run(0.02);
        }
        // 400 shots in a minute.
        let most = ((game.now - start) / 0.15).ceil() as usize;
        let cues = game.cues().to_vec();
        assert!((most / 2..=most).contains(&cues.len()), "{most}: {cues:?}");
        cues
    };
    let is_shot = |cue: &&CombatCue| matches!(cue, CombatCue::Used { item: PISTOL, .. });
    let mut shots = 0;
    while shots < 12 {
        shots += clicks(&mut game).iter().filter(is_shot).count();
    }
    assert_eq!(shots, 12);
    let cues = clicks(&mut game);
    assert!(cues.iter().all(|cue| *cue == CombatCue::Empty), "{cues:?}");
}

#[test]
fn a_revolver_hits_beside_the_aim_and_throws_the_shooter_back() {
    let mut game = Game::practice(&[FRIEND, STRANGER]);
    game.wait_for_everybody();
    // The outermost part of a body is 0.7 m from its middle.
    game.bots[0].go_to(Vec3::new(1.1, STANDING, 10.0));
    game.bots[1].go_to(Vec3::new(-1.7, STANDING, 10.0));
    arm(&mut game, REVOLVER);
    game.stand_at(0.0, 0.0);
    game.run(0.5);
    game.stand_at(0.0, 0.0);
    game.forget_cues();
    game.click(MouseButton::Left);
    game.frame();
    let hits: Vec<Vec3> = game
        .cues()
        .iter()
        .filter_map(|cue| match cue {
            CombatCue::Hurt { place, .. } => Some(*place),
            _ => None,
        })
        .collect();
    assert_eq!(hits.len(), 1, "{:?}", game.cues());
    assert!(hits[0].x > 0.2 && hits[0].z < -9.0, "{hits:?}");
    assert!(matches!(game.map_cues(), [MapCue::Bounced { .. }]));
    let velocity = game.get::<LinearVelocity>().0;
    assert!((velocity.z - 8.0).abs() < 1.0, "{velocity}");
}

/// The boxes hang on the bones of the figure, wherever its motion takes them.
#[test]
fn a_shot_hits_a_body_where_it_is_seen() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    // Too far beside the aim for a body that stands still.
    let beside = Vec3::new(1.5, STANDING, 10.0);
    game.bots[0].go_to(beside);
    arm(&mut game, PISTOL);
    let shoot = |game: &mut Game| {
        // The recoil of the last shot is over by then.
        game.run(2.0);
        game.stand_at(0.0, 0.0);
        game.forget_cues();
        game.click(MouseButton::Left);
        game.frame();
        game.cues().iter().find_map(|cue| match cue {
            CombatCue::Hurt { damage, place, .. } => Some((*damage, *place)),
            _ => None,
        })
    };
    assert_eq!(shoot(&mut game), None);

    game.run(2.0);
    game.stand_at(0.0, 0.0);
    game.frame();
    let eyes = game.camera();
    let ahead = eyes.translation + eyes.forward() * 10.0;
    let world = game.app.world_mut();
    let mut models = world.query::<(Entity, &OtherPlayerModel)>();
    let model = models.iter(world).find(|(_, model)| model.0 == FRIEND);
    let model = model.unwrap().0;
    let aim_at = |game: &mut Game, name: &str| {
        let hurt_box = HURT_BOXES.iter().find(|hurt_box| hurt_box.bone == name);
        let world = game.app.world_mut();
        let mut bone = |place| world.spawn(Transform::from_translation(place)).id();
        let near = bone(ahead - hurt_box.unwrap().center);
        let far = bone(vector(beside));
        let bones = Bones::find(|bone| Some(if bone == name { near } else { far }));
        world.entity_mut(model).insert(bones.unwrap());
        shoot(game).unwrap_or_else(|| panic!("{name} is in the way"))
    };
    let (chest, place) = aim_at(&mut game, "Upper Chest");
    assert!(place.distance(ahead) < 1.0, "{place}, {ahead}");
    let (head, _) = aim_at(&mut game, "Head");
    let (leg, _) = aim_at(&mut game, "Leg.L");
    assert_eq!((head, leg), (2 * chest, chest * 3 / 4));
}

#[test]
fn a_friends_bat_is_heard_at_whatever_it_meets() {
    let mut game = Game::play(ModeKind::KingOfTheHill, &[FRIEND, STRANGER]);
    game.bots[0].go_to(Vec3::new(0.0, STANDING, 3.0));
    game.bots[1].go_to(Vec3::new(3.0, STANDING, 3.0));
    game.run(1.0);
    game.stand_at(0.0, 0.0);
    let swing = |game: &mut Game, aim: Vec3| {
        game.forget_cues();
        game.bots[0].act(|client, link| client.use_item(link, aim).expect("a bat"));
        game.run(0.1);
        game.cues().to_vec()
    };
    let cues = swing(&mut game, Vec3::X);
    let used = |aim| CombatCue::Used {
        player: FRIEND,
        item: BAT,
        aim,
    };
    assert_eq!(cues[0], used(Vec3::X));
    let &[
        _,
        CombatCue::Struck {
            player: FRIEND,
            item: BAT,
            place,
            normal,
            wall: None,
        },
    ] = &cues[..]
    else {
        panic!("somebody is in the way: {cues:?}");
    };
    // Packets have the opposite z.
    let stranger = Vec3::new(3.0, STANDING, -3.0);
    let gap = stranger.xz().distance(place.xz());
    assert!(gap < 0.6 && place.x < 3.0 && normal.x < 0.0, "{place}");

    // This player is as near. What the friend's own computer says about that is another matter.
    game.run(1.0);
    assert_eq!(swing(&mut game, Vec3::NEG_Z), [used(Vec3::Z)]);
    assert_eq!(game.round().health(), FULL_HEALTH);

    game.run(1.0);
    let down = swing(&mut game, Vec3::NEG_Y);
    assert!(
        matches!(down[1], CombatCue::Struck { wall: Some(_), .. }),
        "{down:?}"
    );
    game.run(1.0);
    assert_eq!(swing(&mut game, Vec3::Z).len(), 1, "there is nothing");
}

#[test]
fn dropped_items_fall_and_can_be_picked_up_again() {
    let mut game = Game::play(ModeKind::KingOfTheHill, &[FRIEND, STRANGER]);
    game.stand_at(0.0, 0.0);
    game.run(0.6);
    game.tap(KeyCode::KeyQ);
    game.run(1.5);
    assert_eq!(game.count::<DroppedItem>(), 1);
    assert!(game.online().client().hands().held().is_none());
    let world = game.app.world_mut();
    let (item, place) = world
        .query::<(&DroppedItem, &Transform)>()
        .single(world)
        .unwrap();
    assert_eq!(item.item, BAT);
    let rest = place.translation;
    assert!(rest.y < 0.5, "{rest}");

    game.forget_cues();
    game.tap(KeyCode::KeyE);
    game.run(0.2);
    assert_eq!(game.count::<DroppedItem>(), 0);
    let is_heard = |cue: &CombatCue| match cue {
        CombatCue::PickedUp { place } => place.distance(rest) < 0.1,
        _ => false,
    };
    assert!(game.cues().iter().any(is_heard), "{:?}", game.cues());
    let hands = game.online().client().hands();
    assert!(hands.inventory().holds_kind(BAT));
    // Its place in the inventory is still the chosen one.
    assert!(hands.held().is_some());
}

#[test]
fn a_snowball_comes_from_a_pile_and_flies_in_a_curve() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.stand_at(0.0, -26.0);
    game.tap(KeyCode::KeyE);
    game.run(0.7);
    let held = game.online().client().hands().held();
    assert_eq!(held.map(|held| held.item), Some(SNOWBALL));

    // 40 m away the ball is 4 m lower than its first direction.
    game.stand_at(0.0, 0.0);
    game.bots[0].go_to(Vec3::new(0.0, STANDING, 40.0));
    game.run(1.0);
    game.set(FpsLook {
        yaw: 0.0,
        pitch: 5.0,
    });
    game.click(MouseButton::Left);
    game.frame();
    game.frame();
    assert_eq!(game.count::<Snowball>(), 1);
    assert!(game.online().client().hands().held().is_none());
    game.run(1.0);
    assert_eq!(game.count::<Snowball>(), 0);
    let pushes = game.bots[0].pushes();
    assert_eq!(pushes.len(), 1, "{:?}", game.cues());
    assert!((pushes[0].length() - 10.0).abs() < 0.01, "{pushes:?}");
    assert!(pushes[0].z < -9.0, "{pushes:?}");
}

#[test]
fn a_friends_snowball_hits_this_player() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.stand_at(0.0, 0.0);
    game.bots[0].go_to(Vec3::new(0.0, STANDING, 27.0));
    game.run(1.0);
    game.bots[0].act(|client, link| client.interact(link, PILE));
    game.run(1.0);
    // The ball falls 1.8 m on its way of 27 m.
    let aim = vector(game.position() + Vec3::Y * 1.8);
    game.bots[0].act(|client, link| client.use_item(link, aim).expect("a snowball"));
    game.run(0.1);
    assert_eq!(game.count::<Snowball>(), 1);
    game.run(1.0);
    assert_eq!(game.count::<Snowball>(), 0);
    let burst = game.cues().iter().find_map(|cue| match cue {
        CombatCue::Burst { place } => Some(*place),
        _ => None,
    });
    let burst = burst.expect("a burst");
    let gap = burst.xz().distance(game.position().xz());
    assert!((0.85..=0.95).contains(&gap), "body and ball: {gap}");
}

/// It meets the whole body, which is wider than the head.
#[test]
fn a_friends_snowball_bursts_beside_the_head_of_somebody_else() {
    let mut game = Game::practice(&[FRIEND, STRANGER]);
    game.wait_for_everybody();
    game.stand_at(20.0, 20.0);
    let stranger = Vec3::new(0.7, STANDING, 17.0);
    game.bots[0].go_to(Vec3::new(0.0, STANDING, 27.0));
    game.bots[1].go_to(stranger);
    game.run(1.0);
    game.bots[0].act(|client, link| client.interact(link, PILE));
    game.run(1.0);
    // On these 10 m the ball falls a quarter of a metre.
    let aim = Vec3::new(0.0, STANDING + 1.7 + 0.25, 17.0);
    game.bots[0].act(|client, link| client.use_item(link, aim).expect("a snowball"));
    game.run(1.0);
    let burst = game.cues().iter().find_map(|cue| match cue {
        CombatCue::Burst { place } => Some(*place),
        _ => None,
    });
    // Packets have the opposite z.
    let burst = burst.expect("a burst") * Vec3::new(1.0, 1.0, -1.0);
    let gap = burst.xz().distance(stranger.xz());
    let height = burst.y - stranger.y;
    assert!((0.85..=0.95).contains(&gap), "body and ball: {burst}");
    assert!((1.5..1.9).contains(&height), "{burst}");
}

/// Two seconds of a loud tone, one piece for every 40 ms.
fn tone() -> Vec<Vec<u8>> {
    let mut packer = Packer::default();
    let samples = (0..2 * RATE).map(|number| (number as f32 * 0.05).sin() * 0.5);
    let samples: Vec<f32> = samples.collect();
    let (pieces, _) = samples.as_chunks::<SAMPLES>();
    let packed = pieces.iter().map(|piece| packer.pack(piece).unwrap());
    packed.collect()
}

/// This player and the first bot say a tone at the same time, as long as they want to.
fn talk(game: &mut Game, wants_to: bool) {
    for sound in tone() {
        for frame in 0..4 {
            let eyes = game.camera().translation;
            let now = game.now;
            let is_ready = frame == 3;
            let sounds = is_ready.then(|| sound.clone()).into_iter().collect();
            let mut online = game.app.world_mut().resource_mut::<Online>();
            online.speak(
                wants_to.then_some(eyes),
                &Pieces {
                    sounds,
                    ..Pieces::default()
                },
            );
            let bot = &mut game.bots[0];
            if wants_to {
                bot.talk.address(now, &[ME]);
            } else {
                bot.talk.address(now, &[]);
            }
            if is_ready && bot.talk.is_speaking() {
                bot.talk.speak(&mut bot.link, &sound);
            }
            game.frame();
        }
    }
}

/// How loud a player sounds now, before distance and direction count.
fn loudness(game: &Game, player: PlayerId) -> f32 {
    let mut speakers = game.online().voice().speakers();
    let speaker = speakers.find(|(other, _)| *other == player);
    speaker.map_or(0.0, |(_, speaker)| {
        let samples = speaker.stream().take(RATE / 5);
        samples.fold(0.0, |loudest, sample| loudest.max(sample.abs()))
    })
}

#[test]
fn voices_are_heard_nearby_and_come_from_their_players() {
    let mut game = Game::practice(&[FRIEND, STRANGER]);
    game.wait_for_everybody();
    game.run(2.0);
    let own = game.position();
    let near = own + Vec3::X * 10.0;
    game.bots[0].go_to(vector(near));
    game.bots[1].go_to(vector(own + Vec3::X * 100.0));
    game.run(1.0);
    talk(&mut game, true);
    assert!(game.bots[0].heard.len() >= 48);
    assert!(game.bots[1].heard.is_empty(), "too far away");
    let voice = game.online().voice();
    assert!(voice.is_on_air() && voice.is_sounding(FRIEND));
    assert!(!voice.is_sounding(STRANGER));
    let place = game.online().voice_place(FRIEND).expect("a place");
    assert!(place.distance(near) < 0.05, "{place}");
    // Half as loud while this player speaks.
    let loud = loudness(&game, FRIEND);
    assert!((0.3..0.8).contains(&loud), "{loud}");

    talk(&mut game, false);
    assert!(!game.online().voice().is_on_air());
    let last = game.bots[0].heard.last().unwrap();
    assert!(last.is_last && last.count < 60, "{}", last.count);
    // It ends with its last piece, and would do so without one after a while.
    assert!(!game.online().voice().is_sounding(FRIEND));
    let mut online = game.app.world_mut().resource_mut::<Online>();
    online.voice_mut().mute(FRIEND, true);
    talk(&mut game, true);
    assert!(game.online().voice().is_sounding(FRIEND));
    assert_eq!(loudness(&game, FRIEND), 0.0);
}

#[test]
fn whoever_wants_to_hear_nobody_is_not_heard() {
    let mut game = Game::practice(&[FRIEND]);
    game.wait_for_everybody();
    game.run(2.0);
    let mut online = game.app.world_mut().resource_mut::<Online>();
    online.voice_mut().set_deaf(true);
    talk(&mut game, true);
    assert!(game.bots[0].heard.is_empty());
    assert_eq!(loudness(&game, FRIEND), 0.0);
}

#[test]
fn a_lobby_without_voice_chat_is_silent() {
    let settings = HostSettings {
        proximity_chat: false,
        ..default()
    };
    let mut game = Game::start(flat_map(), &[FRIEND], |link| {
        Online::open(0.0, link, &settings, false)
    });
    game.wait_for_everybody();
    game.run(2.0);
    talk(&mut game, true);
    assert!(game.bots[0].heard.is_empty());
    assert!(!game.online().voice().is_sounding(FRIEND));
}
