//! The chat (`Chatbox`): Enter opens it, Enter again sends the line, Escape closes it.

use super::{
    WindowInput,
    art::Art,
    field::{Field, Submitted, Typing, spawn_field},
    goods::{self, Span},
    is_online,
    kit::{GAP, Group, NeedsKeys, black, column, placed, rgb, sized, white},
    pause::Pause,
};
use crate::{
    AppMode,
    ui::caption::{Caption, Face},
    ui::menu::unit,
};
use bevy::prelude::*;
use fps_controller::{
    net::{
        client::{LONGEST_MESSAGE, News},
        packet::PlayerId,
        round::Effect,
    },
    online::{Online, OnlineNews},
    settings::GameSettings,
};
use std::collections::VecDeque;

const LAYER: i32 = 10;
/// Lines with this number come from the host itself.
const SERVER: PlayerId = 1;
const SERVER_COLOR: Color = rgb(0xFFAC00);
/// A line of this player that the host has sent back.
const RETURNED_COLOR: Color = rgb(0x94EBFF);
/// Seconds for which the window stays after a line, and after one about a crate.
const STAYS: f32 = 5.0;
const STAYS_LONGER: f32 = 9.0;
const FADE_IN: f32 = 0.2;
const FADE_OUT: f32 = 1.0;
/// `maxChars` and `purgeAmount`: when there are more letters, only the newest stay.
const MOST_LETTERS: usize = 800;
const KEPT_LETTERS: usize = 400;
const WIDTH: f32 = 430.0;

#[derive(Component)]
struct Window {
    /// The box with the lines.
    lines: Entity,
    field: Entity,
    /// The lines that it shows and how long they are.
    shown: VecDeque<(Entity, usize)>,
    is_typing: bool,
    /// Seconds until the window begins to fade.
    stays: f32,
}

impl Window {
    /// Shows a line (`Chatbox.AppendMessage` `0xEF49B0`).
    fn write(&mut self, commands: &mut Commands, name: &str, text: &str, color: Color) {
        let line = format!("{name}: {text}").replace('<', ">");
        self.append(commands, vec![(line, color)], STAYS);
    }

    /// The original only takes old lines away when somebody says something. Here that happens with
    /// every line, so that a changed host cannot fill the window without an end.
    fn append(&mut self, commands: &mut Commands, line: Vec<Span>, stays: f32) {
        let letters = line.iter().map(|(text, _)| text.chars().count()).sum();
        let caption = Caption::spans(line, 18.0).face(Face::Regular);
        let line = commands.spawn((ChildOf(self.lines), caption.wrapped(WIDTH)));
        self.shown.push_back((line.id(), letters));
        self.stays = stays;
        if self.letters() > MOST_LETTERS {
            while self.letters() > KEPT_LETTERS && self.shown.len() > 1 {
                if let Some((oldest, _)) = self.shown.pop_front() {
                    commands.entity(oldest).despawn();
                }
            }
        }
    }

    fn letters(&self) -> usize {
        self.shown.iter().map(|(_, letters)| letters).sum()
    }
}

fn open_window(
    mut commands: Commands,
    mode: Res<State<AppMode>>,
    art: Res<Art>,
    mut online: ResMut<Online>,
) {
    let words = art.chat_words().iter().cloned();
    online.act(|client, _| client.replace_words(words));
    let messages = Node {
        justify_content: JustifyContent::FlexEnd,
        overflow: Overflow::clip(),
        ..column(WIDTH, 170.0, 0.0)
    };
    let lines = commands.spawn(messages).id();
    let place = Node {
        top: auto(),
        bottom: unit(20.0),
        padding: UiRect::all(unit(GAP)),
        row_gap: unit(GAP),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        ..placed(20.0, 0.0, 450.0, 230.0)
    };
    let mut window = commands.spawn((
        DespawnOnExit(*mode.get()),
        GlobalZIndex(LAYER),
        Group(0.0),
        place,
        BackgroundColor(black(0.502)),
    ));
    window.add_child(lines);
    let mut field = Entity::PLACEHOLDER;
    window.with_children(|window| {
        let text = Field::new("", LONGEST_MESSAGE, 18.0, Color::WHITE);
        let place = Node {
            padding: UiRect::axes(unit(5.0), unit(2.0)),
            ..sized(WIDTH, 30.0)
        };
        field = spawn_field(window, (), text, place, white(0.502));
    });
    window.insert(Window {
        lines,
        field,
        shown: VecDeque::new(),
        is_typing: false,
        stays: 0.0,
    });
}

/// The keys of the chat (`Chatbox.Update` `0xEF6690`, `SendMessage` `0xEF54A0`).
fn type_line(
    mut commands: Commands,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    (settings, pause): (Res<GameSettings>, Res<Pause>),
    (mut submitted, mut typing): (MessageReader<Submitted>, ResMut<Typing>),
    mut online: ResMut<Online>,
    mut fields: Query<&mut Field>,
    mut windows: Query<(Entity, &mut Window)>,
) {
    let Ok((entity, mut window)) = windows.single_mut() else {
        return submitted.clear();
    };
    let is_sent = submitted.read().any(|field| field.0 == window.field);
    if !window.is_typing {
        if keys.just_pressed(KeyCode::Enter) && settings.chat_enabled && *pause == Pause::Closed {
            window.is_typing = true;
            typing.0 = Some(window.field);
            commands.entity(entity).insert(NeedsKeys);
        }
        return;
    }
    let Ok(mut field) = fields.get_mut(window.field) else {
        return;
    };
    // A line that comes too early for the host waits in the field.
    let is_over = is_sent && (field.text.trim().is_empty() || online.client().can_say());
    let is_left = keys.clear_just_pressed(KeyCode::Escape) || typing.0 != Some(window.field);
    if !is_over && !is_left {
        return;
    }
    if is_over && let Some(line) = online.act(|client, link| client.say(link, &field.text)) {
        // Everybody sees their own lines at once, and in the colour of all others.
        let name = online.link().name(online.me());
        window.write(&mut commands, &name, &line, Color::WHITE);
    }
    field.text.clear();
    typing.0 = None;
    window.is_typing = false;
    window.stays = STAYS;
    commands.entity(entity).remove::<NeedsKeys>();
}

fn hear(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    mut online: ResMut<Online>,
    art: Res<Art>,
    mut windows: Query<&mut Window>,
) {
    let Ok(mut window) = windows.single_mut() else {
        // Nobody can read what is written meanwhile, as in the original.
        return news.clear();
    };
    let is_host = online.host().is_some();
    for OnlineNews(item) in news.read() {
        match item {
            News::Round(Effect::Said { player, name, text }) => {
                let (name, color) = match *player {
                    SERVER => ("Server", SERVER_COLOR),
                    player if player == online.me() => (name.as_str(), RETURNED_COLOR),
                    _ => (name.as_str(), Color::WHITE),
                };
                window.write(&mut commands, name, text, color);
            }
            // `Chatbox.ForceMessage` `0xEF5140`.
            News::Round(Effect::Unboxed { player, loot }) => {
                if let Some(good) = art.good(loot.item) {
                    let name = online.link().name(*player);
                    let line = goods::unboxed(&name, good, loot);
                    window.append(&mut commands, line, STAYS_LONGER);
                }
            }
            // `LobbyManager.OnPlayerJoinLeaveUpdate` `0xD11DD0`: only the host reads this.
            News::MemberJoined(player) | News::MemberLeft(player) if is_host => {
                let verb = match item {
                    News::MemberJoined(_) => "joined",
                    _ => "left",
                };
                let text = format!("{} {verb} the server", online.link().name(*player));
                window.write(&mut commands, "Server", &text, SERVER_COLOR);
            }
            _ => {}
        }
    }
}

fn fade(
    time: Res<Time<Real>>,
    settings: Res<GameSettings>,
    mut windows: Query<(&mut Window, &mut Group, &mut Node)>,
) {
    let seconds = time.delta_secs();
    for (mut window, mut group, mut node) in &mut windows {
        let is_open = window.is_typing || window.stays > 0.0;
        if !window.is_typing && window.stays > 0.0 {
            window.stays -= seconds;
        }
        let next = if is_open {
            group.fade(1.0, seconds, FADE_IN)
        } else {
            group.fade(0.0, seconds, FADE_OUT)
        };
        group.set_if_neq(next);
        let display = if settings.chat_enabled {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}

/// Opens the window as Enter does, with a text that waits to be sent.
pub fn draft(world: &mut World, text: &str) {
    let mut windows = world.query::<(Entity, &mut Window)>();
    let Ok((entity, mut window)) = windows.single_mut(world) else {
        return;
    };
    window.is_typing = true;
    let field = window.field;
    world.entity_mut(entity).insert(NeedsKeys);
    world.resource_mut::<Typing>().0 = Some(field);
    if let Some(mut field) = world.get_mut::<Field>(field) {
        field.text = text.into();
    }
}

pub fn install(app: &mut App) {
    app.add_systems(
        PreUpdate,
        type_line.in_set(WindowInput::Chat).run_if(is_online),
    )
    .add_systems(Update, (hear.run_if(is_online), fade).chain());
    for scene in [AppMode::Dorm, AppMode::Map, AppMode::WinScreen] {
        app.add_systems(OnEnter(scene), open_window.run_if(is_online));
    }
}
