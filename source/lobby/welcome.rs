//! The window of the first start (`MicPrompt` of `level0`). Others can hear the player from
//! then on, so they are asked before that when their microphone may be used.

use super::{
    Panel, WindowInput,
    art::Art,
    kit::{
        BLUE, Chooser, GAP, Presses, black, button, chooser, close_button, column, rgb, screen,
        sized,
    },
};
use crate::{
    AppMode,
    ui::{
        caption::{Caption, Face},
        fade::FadeState,
        menu::unit,
    },
};
use bevy::prelude::*;
use fps_controller::settings::{GameSettings, MIC_SETTING_LABELS};

const LAYER: i32 = 30;

#[derive(Component, Debug, Clone, Copy)]
enum Action {
    /// Goes through the ways to use the microphone.
    OtherUse(isize),
    Close,
}

/// `MenuUI.Start` `0x12A47D0`. The original asks only once, even if an invitation takes the
/// player away from the window. Here the question comes back until somebody has answered it, and
/// in an automatic run nobody could.
fn greet(settings: Res<GameSettings>, mut panel: ResMut<NextState<Panel>>) {
    if settings.first_start && !settings.is_automatic {
        panel.set(Panel::Microphone);
    }
}

fn open(mut commands: Commands, mut art: ResMut<Art>, settings: Res<GameSettings>) {
    art.ask_for_pictures();
    let title = Caption::new("Microphone Settings", 40.0, Color::WHITE);
    // Not the words of the original, which do not say what its three names stand for.
    let text = format!(
        "In lobbies with voice chat, players near you can hear you: never, while you hold {}, or \
         whenever you speak. You can change this later in the audio settings.",
        settings.keys.voip_key.label(),
    );
    let window = Node {
        padding: UiRect::all(unit(GAP)),
        ..column(800.0, 389.8, GAP)
    };
    let header = Node {
        justify_content: JustifyContent::SpaceBetween,
        padding: UiRect::horizontal(unit(GAP)),
        ..sized(780.0, 60.0)
    };
    let body = Node {
        padding: UiRect::axes(unit(30.0), unit(20.0)),
        ..column(780.0, 244.8, GAP)
    };
    let explanation = Node {
        align_items: AlignItems::FlexStart,
        ..sized(720.0, 137.3)
    };
    let row = Node {
        justify_content: JustifyContent::SpaceBetween,
        padding: UiRect::axes(unit(15.0), unit(5.0)),
        ..sized(720.0, 50.0)
    };
    let footer = Node {
        justify_content: JustifyContent::Center,
        ..sized(780.0, 45.0)
    };
    commands
        .spawn((DespawnOnExit(Panel::Microphone), screen(LAYER)))
        .with_children(|root| {
            root.spawn((window, BackgroundColor(rgb(0x3F3F54))))
                .with_children(|window| {
                    window.spawn((header, children![title, close_button(Action::Close)]));
                    window
                        .spawn((body, BackgroundColor(black(0.2))))
                        .with_children(|body| {
                            let text = Caption::new(text, 31.0, Color::WHITE);
                            let text = text.face(Face::Regular).wrapped(720.0);
                            body.spawn((explanation, children![text]));
                            body.spawn((row, BackgroundColor(black(0.298))))
                                .with_children(|row| {
                                    let label = "Microphone usage";
                                    row.spawn(Caption::new(label, 40.0, Color::WHITE));
                                    let uses = Chooser {
                                        names: &MIC_SETTING_LABELS,
                                        chosen: settings.mic_setting,
                                    };
                                    let arrows = [-1, 1].map(Action::OtherUse);
                                    chooser(row, uses, arrows, 330.2, 34.13);
                                });
                        });
                    let goal = button(Action::Close, "Continue", [157.2, 40.4], 29.35, BLUE);
                    window.spawn((footer, children![goal]));
                });
        });
}

fn act(
    // The sound of a press asks for the settings, too.
    mut input: ParamSet<(Presses<Action>, ResMut<GameSettings>)>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut choosers: Query<&mut Chooser>,
    mut panel: ResMut<NextState<Panel>>,
) {
    let mut actions = input.p0().read();
    if keys.clear_just_pressed(KeyCode::Escape) {
        actions.push(Action::Close);
    }
    if actions.is_empty() {
        return;
    }
    let mut settings = input.p1();
    for action in actions {
        match action {
            Action::OtherUse(step) => {
                for mut uses in &mut choosers {
                    uses.go(step);
                    settings.mic_setting = uses.chosen;
                }
                settings.save();
            }
            Action::Close => {
                settings.first_start = false;
                settings.save();
                panel.set(Panel::Closed);
            }
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(OnEnter(AppMode::Menu), greet)
        .add_systems(OnEnter(Panel::Microphone), open)
        .add_systems(
            PreUpdate,
            act.in_set(WindowInput::Windows)
                .run_if(in_state(Panel::Microphone))
                // An impatient player would answer before the question can be read.
                .run_if(|fade: Res<FadeState>| !fade.is_closed()),
        );
}
