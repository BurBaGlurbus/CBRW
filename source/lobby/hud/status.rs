//! The crosshair, health, the own microphone, the clock, the player counters and the coloured
//! edges of the screen.

use super::{Every, approach, from_middle, from_right};
use crate::{
    lobby::{
        art::Picture,
        is_online,
        kit::{black, covering, glass, placed, rgb, shown, sized, white},
    },
    ui::{
        caption::{Caption, Face},
        menu::unit,
    },
};
use bevy::{ecs::hierarchy::ChildSpawnerCommands, picking::Pickable, prelude::*};
use fps_controller::{
    net::{
        client::News,
        round::{Effect, FULL_HEALTH, Round},
        tables::ModeKind,
    },
    online::{Online, OnlineNews},
};
use std::f32::consts::TAU;

const RED_EDGES: Color = rgb(0x730000);
const HEALTH: Color = rgb(0x40FF00);
const RING: f32 = 85.0;
/// `HollowCircle`: the ring is 51 of the 500 pixels wide.
const RING_WIDTH: f32 = RING * 51.0 / 500.0;
/// Width and height of the places for the ring and the microphone.
const CORNER: f32 = 100.0;

/// The edges of the screen are red after a hit and as long as little health is left
/// (`VignetteController` `0xCD97A0`).
#[derive(Component)]
struct Pain {
    strength: f32,
    /// Seconds since the last hit.
    since: f32,
}

/// The golden edges of a player with a hat.
#[derive(Component)]
struct HatGlow;

/// Grows while an item is taken in the hand. The original calls it `ReloadUI`.
#[derive(Component)]
struct ReadyBar;

#[derive(Component)]
struct ReadyShare;

/// `CircleRatioUI`: the value on the screen follows the real one.
#[derive(Component)]
struct Health(f32);

#[derive(Component)]
struct HealthNumber;

/// `MicIcon`: the place of the microphone, which a lobby without voice chat does not have.
#[derive(Component)]
struct MicrophonePlace(Every);

/// Shows that somebody hears this player right now.
#[derive(Component)]
struct Microphone;

#[derive(Component)]
struct Clock {
    turns: Every,
    shown: Option<i32>,
}

/// The number of players of one side, under a face.
#[derive(Component, Clone, Copy, PartialEq)]
enum Side {
    Bad,
    Good,
}

#[derive(Component)]
struct SideNumber(Side);

pub fn spawn(hud: &mut ChildSpawnerCommands) {
    let edges = |color| {
        (
            Picture("vignette"),
            Pickable::IGNORE,
            covering(),
            tint(color),
        )
    };
    let calm = Pain {
        strength: 0.0,
        since: 0.0,
    };
    hud.spawn((calm, edges(glass(RED_EDGES, 0.0))));
    let gold = glass(rgb(0xFFE82A), 0.263);
    hud.spawn((HatGlow, edges(gold), Visibility::Hidden));
    spawn_crosshair(hud);
    spawn_corner(hud);
    spawn_counters(hud);
}

fn tint(color: Color) -> ImageNode {
    ImageNode { color, ..default() }
}

fn spawn_crosshair(hud: &mut ChildSpawnerCommands) {
    for [left, top, width, height] in [
        [-2.0, -16.0, 4.0, 10.0],
        [-2.0, 6.0, 4.0, 10.0],
        [-16.0, -2.0, 10.0, 4.0],
        [6.0, -2.0, 10.0, 4.0],
    ] {
        let place = from_middle(left, top, width, height);
        hud.spawn((Pickable::IGNORE, place, BackgroundColor(Color::WHITE)));
    }
    hud.spawn((
        ReadyBar,
        Pickable::IGNORE,
        Visibility::Hidden,
        from_middle(-22.5, 20.6, 45.0, 6.0),
        BackgroundColor(black(0.4)),
        children![(
            ReadyShare,
            Pickable::IGNORE,
            placed(0.0, 0.0, 0.0, 6.0),
            BackgroundColor(white(0.698)),
        )],
    ));
}

/// `BottomRight/Tab0`: the microphone, and to the right of it health, which never moves. The
/// original's row counts its places from the right (`m_ReverseArrangement`).
fn spawn_corner(hud: &mut ChildSpawnerCommands) {
    let row = Node {
        top: auto(),
        bottom: unit(20.0),
        justify_content: JustifyContent::FlexEnd,
        ..from_right(20.0, 0.0, 2.0 * CORNER, CORNER)
    };
    hud.spawn((Pickable::IGNORE, row)).with_children(|row| {
        // It is there at first, too, until the script looks for the first time.
        row.spawn((
            MicrophonePlace(Every::after(0.5)),
            Pickable::IGNORE,
            sized(CORNER, CORNER),
            children![(
                Microphone,
                Picture("microphone"),
                Pickable::IGNORE,
                sized(CORNER, CORNER),
            )],
        ));
        spawn_health(row);
    });
}

fn spawn_health(row: &mut ChildSpawnerCommands) {
    let place = Node {
        position_type: PositionType::Relative,
        justify_content: JustifyContent::Center,
        ..sized(CORNER, CORNER)
    };
    let ring = placed(7.5, 7.5, RING, RING);
    row.spawn((Pickable::IGNORE, place)).with_children(|place| {
        place.spawn((
            Picture("thin_ring"),
            Pickable::IGNORE,
            tint(rgb(0xAD0000)),
            ring.clone(),
        ));
        place.spawn((
            Health(FULL_HEALTH as f32),
            Pickable::IGNORE,
            Node {
                border: UiRect::all(unit(RING_WIDTH)),
                border_radius: BorderRadius::MAX,
                ..ring
            },
            health_ring(1.0),
        ));
        let number = Caption::new("", 32.0, Color::WHITE).face(Face::Item);
        place.spawn((HealthNumber, number));
    });
}

/// The ring fills from the top against the clock.
fn health_ring(share: f32) -> BorderGradient {
    let start = TAU * (1.0 - share.clamp(0.0, 1.0));
    let stop = |color, angle| AngularColorStop::new(color, angle);
    let empty = HEALTH.with_alpha(0.0);
    BorderGradient::from(ConicGradient::new(
        UiPosition::CENTER,
        vec![
            stop(empty, 0.0),
            stop(empty, start),
            stop(HEALTH, start),
            stop(HEALTH, TAU),
        ],
    ))
}

/// `TopRightStatusUi`: the clock, those to be afraid of, and the others.
fn spawn_counters(hud: &mut ChildSpawnerCommands) {
    let row = Node {
        column_gap: unit(10.0),
        justify_content: JustifyContent::FlexEnd,
        ..from_right(20.0, 9.0, 200.0, 50.0)
    };
    hud.spawn((Pickable::IGNORE, row)).with_children(|row| {
        let clock = Clock {
            turns: Every::after(1.0),
            shown: None,
        };
        let digits = Caption::new("", 32.0, Color::WHITE).face(Face::Digits);
        let place = Node {
            justify_content: JustifyContent::FlexEnd,
            // The digits stand 6.3 units below the middle.
            padding: UiRect::top(unit(12.6)),
            ..sized(50.0, 50.0)
        };
        row.spawn((Pickable::IGNORE, place, children![(clock, digits)]));
        for (side, face) in [(Side::Bad, "evil"), (Side::Good, "good")] {
            let number = Caption::new("", 26.0, Color::WHITE).shadowed();
            let below = Node {
                justify_content: JustifyContent::Center,
                ..placed(-25.0, 32.4, 100.0, 40.0)
            };
            row.spawn((
                side,
                Picture(face),
                Pickable::IGNORE,
                sized(50.0, 50.0),
                children![(
                    Pickable::IGNORE,
                    below,
                    children![(SideNumber(side), number)]
                )],
            ));
        }
    });
}

fn show_ready_bar(
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut bars: Query<&mut Visibility, With<ReadyBar>>,
    mut shares: Query<&mut Node, With<ReadyShare>>,
) {
    let hands = online.client().hands();
    let share = hands.taken_share(time.elapsed_secs_f64());
    let is_shown = hands.held().is_some() && share < 1.0;
    for mut bar in &mut bars {
        bar.set_if_neq(shown(is_shown));
    }
    for mut node in shares.iter_mut().filter(|_| is_shown) {
        node.width = unit(45.0 * share.max(0.0));
    }
}

/// Dead players see an empty ring, and players who never had a body a full one.
fn health(round: &Round) -> f32 {
    match round.own() {
        Some(own) if !own.alive => 0.0,
        _ => round.health().max(0) as f32,
    }
}

fn show_health(
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut rings: Query<(&mut Health, &mut BorderGradient)>,
    mut numbers: Query<&mut Caption, With<HealthNumber>>,
) {
    let Some(goal) = online.round().map(health) else {
        return;
    };
    for (mut health, mut ring) in &mut rings {
        let next = approach(health.0, goal, 10.0, time.delta_secs());
        for mut number in &mut numbers {
            let text = next.round_ties_even().to_string();
            Caption::set(&mut number, &text, Color::WHITE);
        }
        if (next - health.0).abs() > 0.001 {
            *ring = health_ring(next / FULL_HEALTH as f32);
            health.0 = next;
        }
    }
}

/// `MicIcon.SlowUpdate` `0x1711DA0`. It does not show that the key is held, only that
/// somebody is near enough to hear it.
fn show_microphone(
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut places: Query<(&mut MicrophonePlace, &mut Node)>,
    mut icons: Query<&mut Visibility, With<Microphone>>,
) {
    let own = online.round().and_then(Round::own);
    let is_heard = own.is_some_and(|own| own.alive) && online.voice().is_on_air();
    for (mut place, mut node) in &mut places {
        if !place.0.is_due(time.delta_secs()) {
            continue;
        }
        if !online.client().rules().proximity_chat {
            node.display = Display::None;
        }
        for mut icon in &mut icons {
            icon.set_if_neq(shown(is_heard));
        }
    }
}

fn show_pain(
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut news: MessageReader<OnlineNews>,
    mut edges: Query<(&mut Pain, &mut ImageNode)>,
) {
    let hits = news
        .read()
        .filter(|item| matches!(item.0, News::Round(Effect::Hurt { .. })))
        .count();
    let share = online.round().map_or(1.0, health) / FULL_HEALTH as f32;
    let seconds = time.delta_secs();
    for (mut pain, mut edge) in &mut edges {
        if hits > 0 {
            pain.strength += 0.4 * hits as f32;
            pain.since = 0.0;
        }
        pain.since += seconds;
        let lasting = if share < 0.5 { 1.0 - 2.0 * share } else { 0.0 };
        let goal = lasting * (1.0 - 0.1 * pain.since).max(0.0);
        pain.strength = approach(pain.strength, goal, 5.0, seconds);
        let color = match pain.strength.min(1.0) {
            ..0.01 => glass(RED_EDGES, 0.0),
            strength => glass(RED_EDGES, strength),
        };
        if edge.color != color {
            edge.color = color;
        }
    }
}

fn show_hat_glow(online: Res<Online>, mut glows: Query<&mut Visibility, With<HatGlow>>) {
    let has_hat = online.round().is_some_and(|round| {
        round.mode.kind == ModeKind::HatKing && round.facts().marked.contains(&round.me())
    });
    for mut glow in &mut glows {
        glow.set_if_neq(shown(has_hat));
    }
}

fn turn_clock(
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut clocks: Query<(&mut Clock, &mut Caption)>,
) {
    let Some(round) = online.round() else { return };
    for (mut clock, mut caption) in &mut clocks {
        if !clock.turns.is_due(time.delta_secs()) {
            continue;
        }
        // Neither the lobby's countdown nor practicing has a clock.
        let seconds = match round.mode.kind {
            ModeKind::Waiting | ModeKind::Practice => 0.0,
            _ => round.seconds_left().unwrap_or(0.0),
        };
        let seconds = seconds.ceil() as i32;
        if clock.shown != Some(seconds) {
            clock.shown = Some(seconds);
            Caption::set(&mut caption, &seconds.to_string(), Color::WHITE);
        }
    }
}

/// How many living players are bad and good (`GameMode.GetGoodBadPlayers`).
fn sides(round: &Round) -> [Option<usize>; 2] {
    let is_marked = |id| round.facts().marked.contains(&id);
    let living = round.players().filter(|(_, player)| player.alive);
    let marked = living.filter(|(id, _)| is_marked(*id)).count();
    match round.mode.kind {
        ModeKind::Waiting => [None, None],
        ModeKind::Tag | ModeKind::HideAndSeek => [Some(marked), Some(round.alive() - marked)],
        _ => [None, Some(round.alive())],
    }
}

fn count_sides(
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut every: Local<Option<Every>>,
    mut icons: Query<(&Side, &mut Node)>,
    mut numbers: Query<(&SideNumber, &mut Caption)>,
    added: Query<(), Added<Side>>,
) {
    let every = every.get_or_insert(Every::at_once(1.0));
    let is_due = every.is_due(time.delta_secs());
    let Some(round) = online.round().filter(|_| is_due || !added.is_empty()) else {
        return;
    };
    let [bad, good] = sides(round);
    let count = |side| match side {
        Side::Bad => bad,
        Side::Good => good,
    };
    for (side, mut node) in &mut icons {
        node.display = match count(*side) {
            Some(_) => Display::Flex,
            None => Display::None,
        };
    }
    for (SideNumber(side), mut caption) in &mut numbers {
        let text = count(*side).map_or(String::new(), |count| count.to_string());
        Caption::set(&mut caption, &text, Color::WHITE);
    }
}

pub fn install(app: &mut App) {
    app.add_systems(
        Update,
        (
            show_ready_bar,
            show_health,
            show_microphone,
            show_pain,
            show_hat_glow,
            turn_clock,
            count_sides,
        )
            .run_if(is_online),
    );
}
