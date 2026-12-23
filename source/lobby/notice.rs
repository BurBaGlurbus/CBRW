//! Message boxes (`Prompt`), and the window that shows while the player waits for a lobby
//! (`ServerLoadingUI`). They lie above every other window.

use super::{
    WindowInput,
    journey::{Journey, Travel},
    kit::{
        BLUE, CLOSE, GAP, Presses, WAITING, WINDOW, black, button, close_button, column, rgb,
        screen, sized,
    },
    waiting::waiting_mark,
};
use crate::ui::{
    caption::{Caption, Face},
    menu::unit,
};
use bevy::prelude::*;

const LAYER_JOINING: i32 = 50;
const LAYER_PROMPT: i32 = 60;

#[derive(Debug, Clone)]
pub struct Prompt {
    pub title: String,
    pub text: String,
    /// The player can also say yes to something.
    pub ask: Option<Ask>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Into the lobby of a host with the unmodified game.
    JoinAnyway { lobby: u64 },
}

impl Prompt {
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            ask: None,
        }
    }
}

/// The message boxes that the player has not closed yet.
#[derive(Resource, Default)]
pub struct Notices(Vec<Prompt>);

impl Notices {
    pub fn show(&mut self, prompt: Prompt) {
        self.0.push(prompt);
    }

    pub fn tell(&mut self, title: impl Into<String>, text: impl Into<String>) {
        self.show(Prompt::new(title, text));
    }

    /// Closes the newest one.
    pub fn close(&mut self) -> Option<Prompt> {
        self.0.pop()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Component)]
struct PromptRoot;

#[derive(Component)]
struct JoiningRoot;

#[derive(Component, Debug, Clone, Copy)]
enum Action {
    Close,
    Agree,
    StopJoining,
}

/// Shows the newest message box.
fn show_prompt(
    mut commands: Commands,
    notices: Res<Notices>,
    shown: Query<Entity, With<PromptRoot>>,
) {
    for entity in &shown {
        commands.entity(entity).despawn();
    }
    let Some(prompt) = notices.0.last() else {
        return;
    };
    let header = sized(630.0, 60.0);
    let title = Caption::new(&prompt.title, 40.0, Color::WHITE).fitting(550.0, 20.0);
    let text = Caption::new(&prompt.text, 32.0, Color::WHITE)
        .face(Face::Regular)
        .wrapped(600.0);
    let footer = Node {
        justify_content: JustifyContent::Center,
        column_gap: unit(20.0),
        ..sized(630.0, 45.0)
    };
    let window = Node {
        // The original cuts long texts off.
        height: auto(),
        min_height: unit(355.6),
        padding: UiRect::all(unit(GAP)),
        ..column(650.0, 0.0, GAP)
    };
    let body = Node {
        min_height: unit(210.6),
        padding: UiRect::all(unit(15.0)),
        height: auto(),
        ..column(630.0, 0.0, 0.0)
    };
    commands
        .spawn((PromptRoot, screen(LAYER_PROMPT)))
        .with_children(|root| {
            root.spawn((window, BackgroundColor(rgb(0x3F3F54))))
                .with_children(|window| {
                    window.spawn((
                        Node {
                            justify_content: JustifyContent::SpaceBetween,
                            padding: UiRect::horizontal(unit(GAP)),
                            ..header
                        },
                        children![title, close_button(Action::Close)],
                    ));
                    window.spawn((body, BackgroundColor(black(0.2)), children![text]));
                    window.spawn(footer).with_children(|footer| {
                        let size = [157.2, 40.4];
                        if let Some(Ask::JoinAnyway { .. }) = prompt.ask {
                            let size = [200.0, 40.4];
                            footer.spawn(button(Action::Agree, "Join anyway", size, 29.35, CLOSE));
                            footer.spawn(button(Action::Close, "Cancel", size, 29.35, BLUE));
                        } else {
                            footer.spawn(button(Action::Close, "Continue", size, 29.35, BLUE));
                        }
                    });
                });
        });
}

fn show_joining(
    mut commands: Commands,
    journey: Res<Journey>,
    shown: Query<Entity, With<JoiningRoot>>,
) {
    if journey.is_joining() == !shown.is_empty() {
        return;
    }
    for entity in &shown {
        commands.entity(entity).despawn();
    }
    if !journey.is_joining() {
        return;
    }
    let text = Caption::new("Joining server, please wait..", 36.0, Color::WHITE);
    let title = Caption::new("Loading", 36.0, Color::WHITE);
    let window = Node {
        padding: UiRect::all(unit(GAP)),
        ..column(700.0, 200.0, GAP)
    };
    let body = Node {
        padding: UiRect::all(unit(15.0)),
        ..sized(680.0, 130.0)
    };
    let left = Node {
        column_gap: unit(60.0),
        ..sized(260.0, 40.0)
    };
    let header = Node {
        justify_content: JustifyContent::SpaceBetween,
        padding: UiRect::horizontal(unit(GAP)),
        ..sized(680.0, 40.0)
    };
    commands.spawn((
        JoiningRoot,
        screen(LAYER_JOINING),
        children![(
            window,
            BackgroundColor(WINDOW),
            children![
                (
                    header,
                    children![
                        (left, children![title, waiting_mark(40.0, WAITING)]),
                        close_button(Action::StopJoining),
                    ],
                ),
                (
                    body,
                    BackgroundColor(black(0.2)),
                    children![text.face(Face::Regular)],
                ),
            ],
        )],
    ));
}

fn answer(
    mut presses: Presses<Action>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    journey: Res<Journey>,
    mut notices: ResMut<Notices>,
    mut wishes: MessageWriter<Travel>,
) {
    let mut actions = presses.read();
    // `WindowAnim.Update` `0x17FF470`: Escape closes the window on top.
    if !notices.is_empty() && keys.clear_just_pressed(KeyCode::Escape) {
        actions.push(Action::Close);
    } else if journey.is_joining() && keys.clear_just_pressed(KeyCode::Escape) {
        actions.push(Action::StopJoining);
    }
    for action in actions {
        match action {
            Action::StopJoining => {
                wishes.write(Travel::Leave);
            }
            Action::Close => {
                notices.close();
            }
            Action::Agree => {
                let prompt = notices.close();
                if let Some(Ask::JoinAnyway { lobby }) = prompt.and_then(|prompt| prompt.ask) {
                    wishes.write(Travel::Join {
                        lobby,
                        agreed: true,
                    });
                }
            }
        }
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<Notices>()
        .add_systems(PreUpdate, answer.in_set(WindowInput::Notices))
        .add_systems(
            Update,
            (
                show_prompt.run_if(resource_changed::<Notices>),
                show_joining,
            ),
        );
}
