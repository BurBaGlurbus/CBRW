//! Texts on the walls that a round writes anew all the time: clocks, score boards, and whose
//! turn it is. The screen in the dorm gets its content from here as well.

use super::{
    hud::{Every, countdown},
    is_online,
};
use crate::{
    AppMode,
    light::{LitMaterial, lit},
    ui::{
        caption::{Caption, Face},
        writing::{Writing, WritingSystems},
    },
    world::dorm::board::{Board, NO_COUNTDOWN},
};
use bevy::{
    light::{NotShadowCaster, NotShadowReceiver},
    prelude::*,
};
use fps_controller::{
    net::{
        client::News,
        facts::ButtonState,
        packet::{HostPacket, ModeState, PlayerId},
        round::{Effect, Round},
        tables::ModeKind,
    },
    online::{
        Online, OnlineNews,
        level::{OfMap, Parts},
        map::{MapFacts, Sign, SignKind},
    },
};
use std::cmp::Reverse;

/// So far in front of the walls the texts are, in metres. The coloured surface covers them.
const IN_FRONT: f32 = 0.02;
const COVERS: f32 = 0.03;
/// Seconds between two looks at the round.
const CLOCK: f32 = 1.0;
const TURN: f32 = 0.25;
const SCORES: f32 = 0.25;
const RANKING: f32 = 1.0;
const PLAYERS: f32 = 0.5;
/// Height of a line of Share Tech Mono, in font sizes.
const LINE: f32 = 1.127;
/// Longer names are cut off.
const LONGEST_NAME: usize = 14;
/// Those who would be out if the round ended now.
const IN_DANGER: Color = Color::srgb(1.0, 0.345, 0.345);
/// `ButtonTimer.green` and `ButtonTimer.red`.
const HARMLESS: Color = Color::srgb(0.0, 1.0, 0.086);
const DEADLY: Color = Color::srgb(0.840, 0.139, 0.0);

/// A text of one line.
#[derive(Component)]
struct Line {
    kind: SignKind,
    looks: Every,
}

/// `HatScoreboard` or `KingScoreboard`: one line for each player, those with most points first.
#[derive(Component)]
struct ScoreBoard {
    mode: ModeKind,
    looks: Every,
    rankings: Every,
    /// The size of a line in metres, and the additional room between letters and lines.
    font_size: f32,
    spacing: Vec2,
    /// Only so many lines have room.
    most: usize,
    /// Everybody who had a score at the first look, and the name.
    table: Vec<(PlayerId, String)>,
    /// The entities with the texts.
    lines: Vec<Entity>,
}

/// The surface that covers the texts while everybody sees what a button did.
#[derive(Component)]
struct TurnColor;

/// "mm:ss", without what is left of a second.
fn clock(seconds: f32) -> String {
    let seconds = seconds.max(0.0) as u32;
    format!("{:02}:{:02}", seconds / 60 % 60, seconds % 60)
}

/// Where a sign stands in the world. The origin is the edge that its text keeps to.
fn place(sign: &Sign, in_front: f32) -> Transform {
    let edge = (sign.anchor * sign.size).extend(in_front);
    Transform::from_translation(sign.center + sign.rotation * edge).with_rotation(sign.rotation)
}

/// Hangs the signs of the map that has just come into the world.
fn hang(
    mut commands: Commands,
    facts: Res<MapFacts>,
    parts: Res<Parts>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<LitMaterial>>,
) {
    for sign in &facts.signs {
        let mut entity = commands.spawn((OfMap, Visibility::default()));
        let in_front = match sign.kind {
            SignKind::TurnColor => COVERS,
            _ => IN_FRONT,
        };
        let mut transform = place(sign, in_front);
        match sign.kind {
            // The dorm shows it together with the players.
            SignKind::Countdown => {}
            SignKind::HatScores | SignKind::KingScores => {
                let line = sign.font_size * (LINE + sign.spacing.y);
                let rest = sign.size.y - LINE * sign.font_size;
                entity.insert(ScoreBoard {
                    mode: match sign.kind {
                        SignKind::HatScores => ModeKind::HatKing,
                        _ => ModeKind::KingOfTheHill,
                    },
                    looks: Every::after(SCORES),
                    rankings: Every::after(RANKING),
                    font_size: sign.font_size,
                    spacing: sign.spacing,
                    most: 1 + (rest / line).max(0.0) as usize,
                    table: Vec::new(),
                    lines: Vec::new(),
                });
            }
            SignKind::TurnColor => {
                let paint = lit(StandardMaterial {
                    base_color: HARMLESS,
                    unlit: true,
                    ..default()
                });
                entity.insert((
                    TurnColor,
                    Mesh3d(meshes.add(Rectangle::from_size(sign.size))),
                    MeshMaterial3d(materials.add(paint)),
                    NotShadowCaster,
                    NotShadowReceiver,
                    Visibility::Hidden,
                ));
            }
            _ => {
                let [red, green, blue, alpha] = sign.color;
                let is_name = matches!(sign.kind, SignKind::TurnNow | SignKind::TurnNext);
                // Nobody has a turn before the round.
                let text = if is_name { "" } else { &sign.text };
                let caption =
                    Caption::new(text, sign.font_size, Color::srgba(red, green, blue, alpha))
                        .face(Face::Digits)
                        .spaced(sign.spacing);
                entity.insert((
                    Line {
                        kind: sign.kind,
                        looks: Every::after(match sign.kind {
                            SignKind::RoundTime | SignKind::FreezeTime => CLOCK,
                            _ => TURN,
                        }),
                    },
                    Writing {
                        anchor: sign.anchor,
                        ..Writing::new(if is_name {
                            caption.cut(sign.size.x)
                        } else {
                            caption
                        })
                    },
                ));
            }
        }
        // Signs of a part come and go together with it.
        let part = sign
            .part
            .and_then(|part| Some((parts.entity(part)?, parts.pose(part)?)));
        if let Some((_, pose)) = part {
            transform = Transform::from_matrix(pose.to_matrix().inverse() * transform.to_matrix());
        }
        entity.insert(transform);
        if let Some((part, _)) = part {
            entity.insert(ChildOf(part));
        }
    }
}

/// What a sign says now. `None` leaves it as it is.
fn line(kind: SignKind, round: &Round, name: impl Fn(PlayerId) -> String) -> Option<String> {
    let is_ahead = round.phase() == ModeState::Freeze;
    let turn = || round.facts().turn;
    // Neither of the names shows without the one of the current player.
    let is_there = |id| round.player(id).is_some();
    let text = match kind {
        SignKind::RoundTime => clock(round.round_seconds()),
        SignKind::FreezeTime if is_ahead => clock(round.seconds_left().unwrap_or(0.0)),
        SignKind::FreezeTime => clock(0.0),
        SignKind::TurnTime if is_ahead => return None,
        SignKind::TurnTime => clock(round.facts().turn_left.ceil()),
        SignKind::TurnNow => match turn() {
            Some((player, _)) if is_there(player) => format!("Now: {}", name(player)),
            _ => String::new(),
        },
        SignKind::TurnNext => match turn() {
            Some((player, next)) if is_there(player) => format!("Next: {}", name(next)),
            _ => String::new(),
        },
        _ => return None,
    };
    Some(text)
}

fn write_lines(
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut lines: Query<(&mut Line, &mut Writing)>,
) {
    let Some(round) = online.round() else { return };
    let name = |player| online.link().name(player);
    for (mut line_of, mut writing) in &mut lines {
        if line_of.looks.is_due(time.delta_secs())
            && let Some(text) = line(line_of.kind, round, name)
        {
            Writing::set_text(&mut writing, &text);
        }
    }
}

fn show_turn_color(
    mut news: MessageReader<OnlineNews>,
    mut covers: Query<(&mut Visibility, &MeshMaterial3d<LitMaterial>), With<TurnColor>>,
    mut materials: ResMut<Assets<LitMaterial>>,
) {
    for OnlineNews(item) in news.read() {
        let News::Round(Effect::Mode(HostPacket::ButtonState { state })) = item else {
            continue;
        };
        let color = match ButtonState::read(*state) {
            Some(ButtonState::Harmless) => Some(HARMLESS),
            Some(ButtonState::Deadly) => Some(DEADLY),
            Some(ButtonState::Choose) => None,
            // The buttons come up again behind the colour.
            Some(ButtonState::Reset) | None => continue,
        };
        for (mut visibility, material) in &mut covers {
            *visibility = match color {
                Some(_) => Visibility::Inherited,
                None => Visibility::Hidden,
            };
            if let (Some(color), Some(mut material)) = (color, materials.get_mut(&material.0)) {
                material.base.base_color = color;
            }
        }
    }
}

/// The line of a player (`HatScoreboard.SlowUpdate` `0x10DF170`).
fn score_line(score: i32, name: &str) -> String {
    let name: String = name.chars().take(LONGEST_NAME).collect();
    format!("{score} - {name}")
}

fn write_scores(
    mut commands: Commands,
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut boards: Query<(Entity, &mut ScoreBoard)>,
    mut texts: Query<&mut Writing>,
) {
    let round = online.round();
    let Some(round) = round.filter(|round| round.phase() != ModeState::Freeze) else {
        return;
    };
    let facts = round.facts();
    let score = |player: &PlayerId| facts.scores.get(player).copied().unwrap_or(0);
    let living = round.players().filter(|(_, player)| player.alive);
    let living: Vec<PlayerId> = living.map(|(id, _)| id).collect();
    for (entity, mut board) in &mut boards {
        if board.mode != round.mode.kind {
            continue;
        }
        let is_sorted = board.rankings.is_due(time.delta_secs());
        if is_sorted {
            board
                .table
                .sort_by_key(|(player, _)| Reverse(score(player)));
        }
        if !board.looks.is_due(time.delta_secs()) {
            continue;
        }
        if board.table.is_empty() {
            let players = facts.scores.keys();
            let names = players.map(|&player| (player, online.link().name(player)));
            board.table = names.collect();
        }
        let losers = facts.losers(&living);
        let ScoreBoard {
            font_size,
            spacing,
            most,
            ..
        } = *board;
        for number in 0..board.table.len().min(most) {
            let (player, name) = &board.table[number];
            let color = match losers.contains(player) {
                true => IN_DANGER,
                false => Color::WHITE,
            };
            let caption = Caption::new(score_line(score(player), name), font_size, color)
                .face(Face::Digits)
                .spaced(spacing)
                .strong(*player == round.me());
            let text = board.lines.get(number).copied();
            match text.and_then(|text| texts.get_mut(text).ok()) {
                Some(mut writing) => {
                    if writing.caption != caption {
                        writing.caption = caption;
                    }
                }
                None => {
                    let writing = Writing {
                        caption,
                        anchor: Vec2::new(-0.5, 0.5),
                        line: number,
                    };
                    let text = commands.spawn((writing, ChildOf(entity))).id();
                    board.lines.push(text);
                }
            }
        }
    }
}

/// Everybody who has had a body in the dorm (`ReadyDisplay.SlowUpdate` `0x14EB2D0`), and the
/// countdown of the panel (`WaitingCountdown.Update` `0x1228460`).
fn fill_board(
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut looks: Local<Option<Every>>,
    mut board: ResMut<Board>,
) {
    let Some(round) = online.round() else {
        *looks = None;
        return;
    };
    let mut next = board.clone();
    next.countdown = match round.mode.kind {
        ModeKind::Waiting => countdown(round),
        _ => NO_COUNTDOWN.into(),
    };
    let looks = looks.get_or_insert(Every::after(PLAYERS));
    if looks.is_due(time.delta_secs()) {
        next.players = round
            .players()
            .map(|(id, player)| (online.link().name(id), player.ready))
            .collect();
    }
    board.set_if_neq(next);
}

pub fn install(app: &mut App) {
    app.add_systems(
        PostUpdate,
        (
            hang.run_if(resource_exists_and_changed::<MapFacts>),
            ApplyDeferred,
            (write_lines, write_scores, show_turn_color),
        )
            .chain()
            .before(WritingSystems)
            .run_if(is_online),
    )
    .add_systems(
        Update,
        fill_board
            .run_if(is_online)
            .run_if(in_state(AppMode::Dorm))
            .run_if(resource_exists::<Board>),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::import::maps_dir;

    #[test]
    fn clocks_cut_seconds_off() {
        assert_eq!(clock(119.99), "01:59");
        assert_eq!(clock(120.0), "02:00");
        assert_eq!(clock(-0.4), "00:00");
    }

    #[test]
    fn long_names_are_cut_on_score_boards() {
        assert_eq!(score_line(7, "Ferris"), "7 - Ferris");
        assert_eq!(score_line(0, "ABCDEFGHIJKLMNOPQ"), "0 - ABCDEFGHIJKLMN");
    }

    /// In the files these fields look away from the hall, unlike the texts that they cover.
    #[test]
    #[ignore = "reads the original's files"]
    fn the_colour_of_a_button_covers_both_clocks_of_the_stage() {
        #[derive(serde::Deserialize)]
        struct Scene {
            network: MapFacts,
        }
        let scene = std::fs::read(maps_dir().join("level43/scene.json")).expect("the map");
        let scene: Scene = serde_json::from_slice(&scene).expect("its signs");
        let all = |kind| {
            let signs = scene.network.signs.iter();
            signs.filter(move |sign| sign.kind == kind)
        };
        assert_eq!(all(SignKind::TurnColor).count(), 2);
        for (cover, clock) in all(SignKind::TurnColor).zip(all(SignKind::TurnTime)) {
            let (cover, clock) = (place(cover, COVERS), place(clock, IN_FRONT));
            let to_reader = clock.rotation * Vec3::Z;
            assert!((cover.rotation * Vec3::Z).dot(to_reader) > 0.999);
            let ahead = (cover.translation - clock.translation).dot(to_reader);
            assert!((ahead - (COVERS - IN_FRONT)).abs() < 1e-3, "{ahead}");
        }
    }

    #[test]
    fn a_text_keeps_to_the_edge_of_its_sign() {
        let sign = Sign {
            kind: SignKind::HatScores,
            center: Vec3::new(10.0, 5.0, 0.0),
            // It is read from the side of negative x.
            rotation: Quat::from_rotation_y(-90.0_f32.to_radians()),
            size: Vec2::new(8.0, 4.0),
            font_size: 1.0,
            anchor: Vec2::new(-0.5, 0.5),
            spacing: Vec2::ZERO,
            color: [1.0; 4],
            text: String::new(),
            part: None,
        };
        let corner = place(&sign, 0.0).translation;
        assert!(
            (corner - Vec3::new(10.0, 7.0, -4.0)).length() < 1e-5,
            "{corner}"
        );
        let front = place(&sign, 1.0).translation - corner;
        assert!((front - Vec3::NEG_X).length() < 1e-5, "{front}");
    }
}
