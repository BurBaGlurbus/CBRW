//! The question for a new key (`KeyListenerOverlay` #43 of `level0`). The original draws its
//! usual question window at 0.77 of its size; the numbers here are those that one sees.

use super::kinds::KeybindSlot;
use crate::{
    lobby::kit::{WINDOW, black, close_button, placed, screen, sized},
    ui::caption::{Caption, Face},
};
use bevy::{picking::Pickable, prelude::*};
use fps_controller::settings::InputBind;

/// Above the window with the settings and its list.
const LAYER: i32 = 43;
const DARKNESS: f32 = 0.502;
const SIZE: [f32; 2] = [539.0, 154.0];
/// Its close button is 35 wide, drawn smaller like everything else.
const CROSS: [f32; 2] = [500.5, 11.55];
const SHRUNK: f32 = 0.77;
const FIELD: [f32; 4] = [7.7, 46.2, 523.6, 100.1];
const FIELD_SHADE: f32 = 0.2;
/// The letters of the title and of the question, and those of the line below them.
const LETTERS: f32 = 27.72;
const SMALL_LETTERS: f32 = 16.63;
/// Where the texts are, each with the height of its line. One line is empty between the last two.
const TITLE: [f32; 4] = [15.4, 7.7, 300.0, 32.48];
const QUESTION: [f32; 4] = [19.25, 54.03, 500.5, 32.48];
const WAY_BACK: [f32; 4] = [19.25, 119.0, 500.5, 19.49];

/// There is one while a key is awaited.
#[derive(Component)]
pub(super) struct KeyQuestion;

/// The red cross. The press on it is taken for the new key, as in the original.
#[derive(Component)]
struct Cross;

pub(super) fn spawn(commands: &mut Commands, slot: KeybindSlot) {
    let line = |[left, top, width, height]: [f32; 4], text| {
        (
            Pickable::IGNORE,
            placed(left, top, width, height),
            children![text],
        )
    };
    let question = format!("Press any key for \"{}\"", slot.short_name());
    let question = Caption::new(question, LETTERS, Color::WHITE).face(Face::Regular);
    let [_, _, room, _] = QUESTION;
    let way_back = Caption::new("...escape to go back", SMALL_LETTERS, Color::WHITE);
    let [width, height] = SIZE;
    let [field_left, field_top, field_width, field_height] = FIELD;
    let [cross_left, cross_top] = CROSS;
    // The cross of the other windows, with its upper left corner in place.
    let cross = placed(cross_left, cross_top, 35.0 * SHRUNK, 35.0 * SHRUNK);
    commands.spawn((
        KeyQuestion,
        screen(LAYER),
        BackgroundColor(black(DARKNESS)),
        children![(
            sized(width, height),
            BackgroundColor(WINDOW),
            children![
                (
                    placed(field_left, field_top, field_width, field_height),
                    BackgroundColor(black(FIELD_SHADE)),
                ),
                line(TITLE, Caption::new("Update Input", LETTERS, Color::WHITE)),
                line(QUESTION, question.fitting(room, SMALL_LETTERS)),
                line(WAY_BACK, way_back.face(Face::Italic)),
                (cross, children![close_button(Cross)]),
            ],
        )],
    ));
}

/// What the player answers.
pub(super) enum Answer {
    Nothing,
    Key(InputBind),
}

/// `KeyListener.Update` `0xD10950`: whatever is pressed first is the new key, but Escape only
/// closes the question. Nobody else hears of it.
pub(super) fn answer(
    keys: &mut ButtonInput<KeyCode>,
    mouse: &mut ButtonInput<MouseButton>,
) -> Option<Answer> {
    if keys.clear_just_pressed(KeyCode::Escape) {
        return Some(Answer::Nothing);
    }
    let key = keys.get_just_pressed().next().copied();
    if let Some(key) = key {
        keys.clear_just_pressed(key);
        return Some(Answer::Key(InputBind::Key(key)));
    }
    let button = mouse.get_just_pressed().next().copied()?;
    mouse.clear_just_pressed(button);
    Some(Answer::Key(InputBind::Mouse(button)))
}
