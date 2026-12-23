//! The panel of the waiting room (`StatusUI`), and those that some of the modes have
//! (`KingOfTheHillUI`, `HatUI`, `TileDriveUI`, `RaceUI`, `TopRightStatusUi`).

use super::{Every, approach, from_right};
use crate::{
    lobby::{
        is_online,
        kit::{WINDOW, black, rgb, shown, sized},
    },
    ui::{
        caption::{Caption, Face, Side},
        menu::unit,
    },
};
use bevy::{ecs::hierarchy::ChildSpawnerCommands, picking::Pickable, prelude::*};
use fps_controller::{
    net::{packet::ModeState, round::Round, tables::ModeKind},
    online::{Online, map::MapFacts},
};

/// A new panel comes from so far to the right (`MoveAlert`).
const COMES_FROM: f32 = 350.0;
/// The teams of Tile Drive. The map has their colours.
const TEAMS: [&str; 4] = ["Red", "Blue", "Green", "Pink"];

#[derive(Component)]
struct LobbyPanel;

#[derive(Component, Clone, Copy)]
enum LobbyLine {
    Players,
    Countdown,
    Status,
    Own,
}

/// The coloured box of the mode that is played now.
#[derive(Component)]
struct ModePanel {
    away: f32,
    looks: Every,
}

#[derive(Component)]
struct Header;

/// The large number or the lines below the header.
#[derive(Component)]
struct Value {
    text: String,
    /// It jumps up when the score changes.
    scale: f32,
}

/// The smaller line below a text.
#[derive(Component)]
struct Hint;

pub fn spawn(hud: &mut ChildSpawnerCommands) {
    spawn_lobby_panel(hud);
    // It stands 20 units below the row with the clock.
    let place = Node {
        display: Display::None,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Stretch,
        ..from_right(20.0, 88.1, 175.0, 61.4)
    };
    let panel = ModePanel {
        away: COMES_FROM,
        looks: Every::at_once(0.25),
    };
    hud.spawn((
        panel,
        Pickable::IGNORE,
        UiTransform::from_xy(unit(COMES_FROM), px(0)),
        place,
        BackgroundColor(WINDOW),
    ));
}

fn spawn_lobby_panel(hud: &mut ChildSpawnerCommands) {
    let place = Node {
        flex_direction: FlexDirection::Column,
        row_gap: unit(5.0),
        ..from_right(20.0, 20.0, 300.0, 170.0)
    };
    let panel = (
        LobbyPanel,
        Pickable::IGNORE,
        Visibility::Hidden,
        place,
        BackgroundColor(WINDOW),
    );
    hud.spawn(panel).with_children(|panel| {
        for (line, height, letters, darkness) in [
            (LobbyLine::Players, 50.0, 34.0, 0.298),
            (LobbyLine::Countdown, 35.0, 34.0, 0.0),
            (LobbyLine::Status, 35.0, 24.0, 0.0),
            (LobbyLine::Own, 35.0, 24.0, 0.298),
        ] {
            let row = Node {
                justify_content: JustifyContent::Center,
                ..sized(300.0, height)
            };
            let text = Caption::new("", letters, Color::WHITE);
            panel.spawn((
                Pickable::IGNORE,
                row,
                BackgroundColor(black(darkness)),
                children![(line, text)],
            ));
        }
    });
}

/// The countdown of the waiting room.
pub fn countdown(round: &Round) -> String {
    let (_, players) = round.ready_count();
    match round.seconds_left() {
        _ if players < 2 => "Waiting..".into(),
        Some(seconds) => format!("{:.0}", seconds.ceil()),
        None => "...".into(),
    }
}

/// What the lines of the waiting room say (`StatusUI.SetReadyStatus` `0x9AD5B0`).
fn lobby_text(round: &Round, line: LobbyLine) -> (String, Color) {
    let (ready, players) = round.ready_count();
    let limit = round.rules().max_players;
    let text = match line {
        LobbyLine::Players => format!("Players: {players}/{limit}"),
        LobbyLine::Countdown => countdown(round),
        LobbyLine::Status if players < 2 => {
            let missing = 2 - players;
            let plural = if missing == 1 { "" } else { "s" };
            format!("Need {missing} more player{plural}")
        }
        LobbyLine::Status => {
            let starts = round.seconds_left().is_some() && (ready >= players || players == limit);
            let word = if starts { "Starting soon" } else { "Ready:" };
            format!("{word} ({ready}/{players})")
        }
        LobbyLine::Own => {
            return if round.own().is_some_and(|own| own.ready) {
                ("Ready".into(), Color::srgb(0.0, 1.0, 0.0))
            } else {
                ("Not Ready".into(), Color::srgb(1.0, 0.0, 0.0))
            };
        }
    };
    (text, Color::WHITE)
}

fn show_lobby(
    online: Res<Online>,
    mut panels: Query<&mut Visibility, With<LobbyPanel>>,
    mut lines: Query<(&LobbyLine, &mut Caption)>,
) {
    let round = online.round();
    let round = round.filter(|round| round.mode.kind == ModeKind::Waiting);
    for mut panel in &mut panels {
        panel.set_if_neq(shown(round.is_some()));
    }
    let Some(round) = round else { return };
    for (line, mut caption) in &mut lines {
        let (text, color) = lobby_text(round, *line);
        Caption::set(&mut caption, &text, color);
    }
}

/// What the panel of a mode shows.
struct Look {
    header: (String, Color),
    /// Font size of the header.
    letters: f32,
    header_shade: Color,
    lines: Vec<(String, Color)>,
    hint: Option<&'static str>,
    /// Nothing leaves the panel as it is.
    color: Option<Color>,
}

impl Look {
    fn new(header: &str, line: String, color: Color) -> Self {
        Self {
            header: (header.into(), Color::WHITE),
            letters: 18.0,
            header_shade: black(0.298),
            lines: vec![(line, Color::WHITE)],
            hint: None,
            color: Some(color),
        }
    }
}

/// The score of King Of The Hill and Hat King has this colour until the round begins, and for
/// everybody who does not take part.
const NO_SCORE: Color = Color::srgb(0.0, 0.5094, 0.0926);

/// Width, height, height of the header and font size of the content.
fn measures(kind: ModeKind) -> [f32; 4] {
    match kind {
        ModeKind::TileDrive => [175.0, 120.0, 26.6, 20.9],
        ModeKind::HideAndSeek => [153.0, 68.1, 22.0, 18.0],
        _ => [175.0, 61.4, 22.0, 24.0],
    }
}

fn look(round: &Round, map: Option<&MapFacts>) -> Option<Look> {
    let facts = round.facts();
    let me = round.me();
    let look = match round.mode.kind {
        ModeKind::KingOfTheHill | ModeKind::HatKing => {
            let living = round.players().filter(|(_, player)| player.alive);
            let living: Vec<_> = living.map(|(id, _)| id).collect();
            let score = facts.scores.get(&me);
            // After the end it stays as it was (`HatUI.AmBeingEliminated` `0x16FA8C0`,
            // `KingOfTheHillUI.AmBeingEliminated` `0x1195550`).
            let color = match (round.phase(), score) {
                (ModeState::Freeze, _) => Some(NO_SCORE),
                (ModeState::Playing, Some(_)) => {
                    let is_in_danger = round.is_alive() && facts.losers(&living).contains(&me);
                    Some(if is_in_danger {
                        Color::srgb(0.755, 0.0, 0.0)
                    } else {
                        Color::srgb(0.0, 0.689, 0.067)
                    })
                }
                (ModeState::Playing, None) => Some(NO_SCORE),
                _ => None,
            };
            let score = score.copied().unwrap_or(0);
            Look {
                color,
                ..Look::new("Score", score.to_string(), NO_SCORE)
            }
        }
        ModeKind::TileDrive => {
            let color = |team: usize| {
                let color = map.and_then(|map| map.team_colors.get(team));
                color.map_or(Color::WHITE, |&[red, green, blue]| {
                    Color::srgb(red, green, blue)
                })
            };
            let own = facts.teams.get(&me);
            let own = own.and_then(|&team| usize::try_from(team).ok());
            let name = own.and_then(|team| TEAMS.get(team));
            let lines = TEAMS.iter().enumerate().map(|(team, name)| {
                let owned = facts.tiles.values().filter(|&&owner| owner == team as i32);
                let end = if team + 1 < TEAMS.len() { "\n" } else { "" };
                (format!("{} - {name}{end}", owned.count()), color(team))
            });
            let header = format!("Team {}", name.unwrap_or(&""));
            Look {
                letters: 22.0,
                header_shade: own.map_or(rgb(0xFF4C39), color),
                lines: lines.collect(),
                ..Look::new(&header, String::new(), rgb(0x292929))
            }
        }
        ModeKind::Race => {
            let color = if round.safe().contains(&me) {
                Color::srgb(0.906, 0.698, 0.0)
            } else {
                Color::srgb(0.0, 0.651, 0.784)
            };
            let text = format!("{}/{}", round.safe().len(), round.places());
            Look::new("W's secured", text, color)
        }
        ModeKind::HideAndSeek if facts.marked.contains(&me) => {
            let kills = facts.kills.get(&me).copied().unwrap_or(0);
            let color = if kills > 0 {
                Color::srgb(0.0, 0.510, 0.094)
            } else {
                Color::srgb(0.737, 0.0, 0.039)
            };
            Look {
                header: ("!".into(), rgb(0x69C0FF)),
                letters: 20.8,
                hint: (kills == 0).then_some("(You need at least 1)"),
                ..Look::new("", format!("{kills} Eliminations"), color)
            }
        }
        _ => return None,
    };
    Some(look)
}

/// The parts of a panel come once, with the first look at the mode.
fn fill(panel: &mut ChildSpawnerCommands, kind: ModeKind) {
    let [width, height, header, letters] = measures(kind);
    let centered = |height| Node {
        justify_content: JustifyContent::Center,
        ..sized(width, height)
    };
    let title = Caption::new("", 18.0, Color::WHITE).face(Face::Black);
    panel.spawn((
        Pickable::IGNORE,
        centered(header),
        BackgroundColor(black(0.298)),
        children![(Header, title)],
    ));
    let is_text = kind == ModeKind::HideAndSeek;
    let content = Node {
        flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::Center,
        align_items: if is_text {
            AlignItems::FlexStart
        } else {
            AlignItems::Center
        },
        padding: UiRect::left(unit(if is_text { 15.0 } else { 0.0 })),
        ..sized(width, height - header)
    };
    let value = Value {
        text: String::new(),
        scale: 1.0,
    };
    let side = if is_text { Side::Left } else { Side::Middle };
    let text = Caption::new("", letters, Color::WHITE)
        .shadowed()
        .side(side);
    let hint = Caption::new("", 0.75 * letters, Color::WHITE).shadowed();
    panel
        .spawn((Pickable::IGNORE, content))
        .with_children(|content| {
            content.spawn((value, text, UiTransform::default()));
            if is_text {
                content.spawn((Hint, hint));
            }
        });
}

type PanelParts<'a> = (
    Entity,
    &'a mut ModePanel,
    &'a mut Node,
    &'a mut UiTransform,
    &'a mut BackgroundColor,
    Has<Children>,
);

#[allow(clippy::type_complexity)]
fn show_mode(
    mut commands: Commands,
    time: Res<Time<Real>>,
    online: Res<Online>,
    map: Option<Res<MapFacts>>,
    mut panels: Query<PanelParts>,
    mut parts: ParamSet<(
        Query<(&mut Caption, &ChildOf), With<Header>>,
        Query<(&mut Value, &mut Caption)>,
        Query<&mut Caption, With<Hint>>,
    )>,
    mut shades: Query<&mut BackgroundColor, Without<ModePanel>>,
) {
    let seconds = time.delta_secs();
    let Some(round) = online.round() else { return };
    let kind = round.mode.kind;
    for (entity, mut panel, mut node, mut place, mut color, is_filled) in &mut panels {
        let look = look(round, map.as_deref());
        let display = if look.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let Some(look) = look else { continue };
        if panel.away > 0.01 {
            panel.away = approach(panel.away, 0.0, 10.0, seconds);
            place.translation.x = unit(panel.away);
        }
        if !is_filled {
            let [width, height, ..] = measures(kind);
            (node.width, node.height) = (unit(width), unit(height));
            commands
                .entity(entity)
                .with_children(|panel| fill(panel, kind));
            continue;
        }
        if !panel.looks.is_due(seconds) {
            continue;
        }
        if let Some(shade) = look.color {
            color.set_if_neq(BackgroundColor(shade));
        }
        for (mut caption, parent) in &mut parts.p0() {
            let (text, tint) = &look.header;
            Caption::set(&mut caption, text, *tint);
            if caption.size != look.letters {
                caption.size = look.letters;
            }
            if let Ok(mut shade) = shades.get_mut(parent.parent()) {
                shade.set_if_neq(BackgroundColor(look.header_shade));
            }
        }
        for (mut value, mut caption) in &mut parts.p1() {
            let text: String = look.lines.iter().map(|(text, _)| text.as_str()).collect();
            if value.text != text {
                if !value.text.is_empty() && jumps(kind, &value.text, &text) {
                    // `HatUI` `0x1196390`: from the size of now, so a score that goes on
                    // rising gets as large as 1.85.
                    value.scale *= 1.5;
                }
                value.text = text;
            }
            if caption.spans != look.lines {
                caption.spans.clone_from(&look.lines);
            }
        }
        for mut caption in &mut parts.p2() {
            Caption::set(&mut caption, look.hint.unwrap_or_default(), Color::WHITE);
        }
    }
}

/// Whether a new score draws the eye. In Hat King only a higher one does.
fn jumps(kind: ModeKind, old: &str, new: &str) -> bool {
    let score = |text: &str| text.parse::<i32>().ok();
    match kind {
        ModeKind::KingOfTheHill => true,
        ModeKind::HatKing => score(new) > score(old),
        _ => false,
    }
}

/// A new score shrinks to its usual size.
fn shrink_scores(time: Res<Time<Real>>, mut values: Query<(&mut Value, &mut UiTransform)>) {
    for (mut value, mut place) in &mut values {
        if value.scale > 1.001 {
            value.scale = approach(value.scale, 1.0, 5.0, time.delta_secs());
            place.scale = Vec2::splat(value.scale);
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(
        Update,
        (show_lobby, (show_mode, shrink_scores).chain()).run_if(is_online),
    );
}
