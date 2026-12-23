//! Boxes that tell the player what to do (`Alerts`), and the lines at the end of a round
//! (`RewardUI`).

use super::{Hud, approach, from_middle};
use crate::{
    lobby::{
        is_online,
        kit::{Group, WINDOW, black, column, placed, rgb, sized},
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
        packet::{HostPacket, ModeState},
        round::{Effect, Round},
        tables::ModeKind,
    },
    online::{Online, OnlineNews},
};

/// `MoveAlert`: a box comes from the right, stays, and leaves again.
const COMES_FROM: f32 = 350.0;
const STAYS: f32 = 6.0;
const LEAVES: f32 = 1.0;
/// `RewardUI`: seconds until the lines fade, and for how long they do.
const LINES_STAY: f32 = 5.0;
const LINES_FADE: f32 = 0.5;
/// The heading comes from below the line and the text from above it.
const HEADING_RISES: f32 = 55.0;
const TEXT_DROPS: f32 = 100.0;

#[derive(Component)]
struct Container;

#[derive(Component)]
struct Alert {
    away: f32,
    age: f32,
}

#[derive(Component)]
struct RoundOver {
    age: f32,
    line: Entity,
    heading: Entity,
    text: Entity,
    /// How much of the line is there.
    length: f32,
    /// How much of the way the texts still have to go.
    way: f32,
}

pub fn spawn(hud: &mut ChildSpawnerCommands) {
    let place = Node {
        left: auto(),
        right: unit(15.0),
        top: percent(50),
        margin: UiRect::top(unit(-182.2)),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexEnd,
        ..placed(0.0, 0.0, 514.4, 364.5)
    };
    hud.spawn((Container, Pickable::IGNORE, place));
}

/// `Alerts.NewAlert` `0xADC620`.
fn spawn_alert(commands: &mut Commands, container: Entity, lines: &[&str]) {
    let lines: Vec<String> = lines.iter().map(|line| format!("• {line}")).collect();
    let header = Node {
        justify_content: JustifyContent::Center,
        ..sized(300.0, 45.0)
    };
    let mark = Caption::new("!", 42.0, rgb(0x83DCFF)).face(Face::Black);
    let message = Node {
        padding: UiRect::left(unit(15.0)),
        ..sized(300.0, 105.0)
    };
    let text = Caption::new(lines.join("\n"), 22.5, Color::WHITE);
    let alert = Alert {
        away: COMES_FROM,
        age: 0.0,
    };
    commands.spawn((
        ChildOf(container),
        alert,
        Pickable::IGNORE,
        UiTransform::from_xy(unit(COMES_FROM), px(0)),
        column(300.0, 150.0, 0.0),
        BackgroundColor(WINDOW),
        children![
            (
                Pickable::IGNORE,
                header,
                BackgroundColor(black(0.298)),
                children![mark],
            ),
            (
                Pickable::IGNORE,
                message,
                children![text.shadowed().within(275.0, 85.0, 16.0)],
            ),
        ],
    ));
}

/// What the host's alerts mean in the different modes (`GameMode*.GameModeAlert`).
fn host_alert(kind: ModeKind, number: i32) -> Option<&'static [&'static str]> {
    Some(match (kind, number) {
        (ModeKind::Tag, 0) => &[
            "Run away from tagged players!",
            "If you are tagged, you get the tag-stick",
            "Tag others with it to avoid elimination",
        ],
        (ModeKind::Tag, _) => &["You are tagged!", "Tag someone else to avoid elimination!"],
        (ModeKind::HideAndSeek, 0) => &[
            "You are a hider!",
            "Run away and hide from the seekers",
            "Or not. It's up to you tbh",
        ],
        (ModeKind::HideAndSeek, _) => &[
            "You are a seeker!",
            "Eliminate another player or you lose!",
            "You must wait 5 seconds at the start.",
        ],
        (ModeKind::BombTag, 0) => &[
            "Run away from tagged players!",
            "If you are tagged, you get the bomb",
            "Give it away to avoid elimination!",
        ],
        (ModeKind::BombTag, _) => &["You have the bomb!", "Give it away to avoid elimination!"],
        (ModeKind::KingOfTheHill, _) => &[
            "Control the center point to gain points!",
            "Don't get knocked off",
        ],
        (ModeKind::HatKing, _) => &[
            "Gain points by holding on to a hat",
            "Hit someone to take their hat",
        ],
        _ => return None,
    })
}

/// What every game says by itself when a round begins (`GameMode*.OnFreezeOver`).
fn start_alert(kind: ModeKind) -> Option<&'static [&'static str]> {
    Some(match kind {
        ModeKind::RedLightGreenLight => &[
            "You must make it to the other side",
            "You can only move during green light",
            "If you move during red light, you are eliminated",
        ],
        ModeKind::SteppingStones => &[
            "You must make it to the other side",
            "If you fall, you are eliminated",
        ],
        ModeKind::SnowBrawl => &[
            "Get snowballs from the piles!",
            "Throw them at other players",
            "Don't get hit - Isai",
        ],
        _ => return None,
    })
}

fn alert_of(effect: &Effect, round: &Round) -> Option<&'static [&'static str]> {
    let kind = round.mode.kind;
    match effect {
        Effect::Phase(ModeState::Playing) => start_alert(kind),
        Effect::Mode(HostPacket::GameModeAlert { alert }) => host_alert(kind, *alert),
        Effect::Mode(HostPacket::ButtonNextPlayer { player, .. }) if *player == round.me() => {
            Some(&[
                "It's your turn!'",
                "Press one of the buttons",
                "Pray to RNGesus",
            ])
        }
        _ => None,
    }
}

fn hear(
    mut commands: Commands,
    online: Res<Online>,
    mut news: MessageReader<OnlineNews>,
    huds: Query<Entity, With<Hud>>,
    containers: Query<Entity, With<Container>>,
) {
    let (Some(round), Ok(hud), Ok(container)) =
        (online.round(), huds.single(), containers.single())
    else {
        return news.clear();
    };
    for OnlineNews(item) in news.read() {
        let News::Round(effect) = item else { continue };
        if let Some(lines) = alert_of(effect, round) {
            spawn_alert(&mut commands, container, lines);
        }
        if matches!(effect, Effect::Phase(ModeState::Ended)) {
            spawn_round_over(&mut commands, hud, round.alive());
        }
    }
}

fn move_alerts(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut alerts: Query<(Entity, &mut Alert, &mut UiTransform)>,
) {
    let seconds = time.delta_secs();
    for (entity, mut alert, mut place) in &mut alerts {
        alert.age += seconds;
        if alert.age >= STAYS + LEAVES {
            commands.entity(entity).despawn();
            continue;
        }
        let goal = if alert.age < STAYS { 0.0 } else { COMES_FROM };
        alert.away = approach(alert.away, goal, 10.0, seconds);
        place.translation.x = unit(alert.away);
    }
}

/// `RewardUI.NewReward` `0x1087D40`, with the words of `GameMode.EndRound` `0x105C450`.
fn spawn_round_over(commands: &mut Commands, hud: Entity, alive: usize) {
    let (result, color) = match alive {
        0 => ("0 players left. Nobody won.".into(), Color::WHITE),
        _ => (format!("{alive} players left"), Color::srgb(1.0, 0.0, 0.0)),
    };
    let heading = Caption::new("Round Over", 46.0, Color::WHITE).shadowed();
    let result = Caption::new(result, 36.0, color).shadowed();
    let root = (
        ChildOf(hud),
        Group(1.0),
        Pickable::IGNORE,
        from_middle(0.0, 0.0, 0.0, 0.0),
    );
    let root = commands.spawn(root).id();
    let line = commands
        .spawn((
            ChildOf(root),
            Pickable::IGNORE,
            UiTransform::from_scale(Vec2::new(0.0, 1.0)),
            placed(-154.7, -213.0, 309.4, 6.1),
            BackgroundColor(Color::WHITE),
        ))
        .id();
    // The texts only show on their side of the line.
    let mut spawn_text = |window: Node, place: Node, text: Caption| {
        let window = Node {
            overflow: Overflow::clip(),
            ..window
        };
        let window = commands.spawn((ChildOf(root), Pickable::IGNORE, window));
        let window = window.id();
        let place = Node {
            justify_content: JustifyContent::Center,
            ..place
        };
        let parts = (ChildOf(window), Pickable::IGNORE, UiTransform::default());
        commands.spawn((parts, place, children![text])).id()
    };
    let heading = spawn_text(
        placed(-175.0, -337.7, 350.0, 125.0),
        placed(0.0, 29.9, 350.0, 124.0),
        heading,
    );
    let from_the_top = Node {
        align_items: AlignItems::FlexStart,
        ..placed(0.0, 0.8, 500.0, 124.0)
    };
    let text = spawn_text(placed(-250.0, -201.4, 500.0, 125.0), from_the_top, result);
    commands.entity(root).insert(RoundOver {
        age: 0.0,
        line,
        heading,
        text,
        length: 0.0,
        way: 1.0,
    });
}

fn move_round_over(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut panels: Query<(Entity, &mut RoundOver, &mut Group)>,
    mut places: Query<&mut UiTransform>,
) {
    let seconds = time.delta_secs();
    for (entity, mut panel, mut group) in &mut panels {
        panel.length = approach(panel.length, 1.0, 10.0, seconds);
        if panel.length > 0.95 {
            panel.way = approach(panel.way, 0.0, 10.0, seconds);
        }
        panel.age += seconds;
        if panel.age > LINES_STAY {
            group.0 -= seconds / LINES_FADE;
            if group.0 <= 0.0 {
                commands.entity(entity).despawn();
                continue;
            }
        }
        if let Ok(mut line) = places.get_mut(panel.line) {
            line.scale.x = panel.length;
        }
        for (part, distance) in [(panel.heading, HEADING_RISES), (panel.text, -TEXT_DROPS)] {
            if let Ok(mut place) = places.get_mut(part) {
                place.translation.y = unit(distance * panel.way);
            }
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(
        Update,
        (hear.run_if(is_online), move_alerts, move_round_over).chain(),
    );
}
