//! Fields for one line of text (`TMP_InputField`). One of them at a time takes the keys.

use super::WindowInput;
use crate::ui::{
    caption::{Caption, Face},
    menu::unit,
};
use bevy::{
    clipboard::Clipboard,
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    },
    picking::{Pickable, events::PointerPress, hover::Hovered},
    prelude::*,
    ui::OverflowClipMargin,
};

/// `m_CaretBlinkRate`: times per second.
const BLINKS: f32 = 0.85;

/// The field that takes the keys.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct Typing(pub Option<Entity>);

/// The player has pressed Enter in this field.
#[derive(Message, Debug)]
pub struct Submitted(pub Entity);

#[derive(Component, Debug, Clone)]
pub struct Field {
    pub text: String,
    /// `m_CharacterLimit`.
    longest: usize,
    /// Shows while the field is empty.
    placeholder: &'static str,
    letters: f32,
    color: Color,
}

impl Field {
    pub fn new(text: impl Into<String>, longest: usize, letters: f32, color: Color) -> Self {
        Self {
            text: text.into(),
            longest,
            placeholder: "Enter text...",
            letters,
            color,
        }
    }

    pub fn placeholder(self, placeholder: &'static str) -> Self {
        Self {
            placeholder,
            ..self
        }
    }

    fn insert(&mut self, text: &str) {
        let free = self.longest.saturating_sub(self.text.chars().count());
        let letters = text.chars().filter(|letter| !letter.is_control());
        self.text.extend(letters.take(free));
    }

    /// All placeholders of the original are half as strong as the text and lean to the right.
    fn caption(&self) -> Caption {
        let faint = self.color.with_alpha(0.5 * self.color.alpha());
        let (text, color, face) = match &*self.text {
            "" => (self.placeholder, faint, Face::Italic),
            text => (text, self.color, Face::Regular),
        };
        Caption::new(text, self.letters, color).face(face)
    }
}

#[derive(Component)]
struct Line {
    field: Entity,
}

/// Blinks behind the last letter.
#[derive(Component)]
struct Caret {
    field: Entity,
}

/// Puts a field into a box that has its size and its place.
pub fn spawn_field(
    parent: &mut bevy::ecs::hierarchy::ChildSpawnerCommands,
    bundle: impl Bundle,
    field: Field,
    place: Node,
    background: Color,
) -> Entity {
    let caption = field.caption();
    let caret_height = field.letters;
    let caret_color = field.color;
    let mut entity = parent.spawn((
        bundle,
        field,
        Hovered::default(),
        BackgroundColor(background),
        // A text that is too long hangs out on the left side.
        Node {
            overflow: Overflow::clip(),
            overflow_clip_margin: OverflowClipMargin::content_box(),
            justify_content: JustifyContent::FlexEnd,
            align_items: AlignItems::Center,
            ..place
        },
    ));
    let id = entity.id();
    entity.with_child((
        Pickable::IGNORE,
        Node {
            min_width: percent(100),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            ..default()
        },
        children![
            (Line { field: id }, caption),
            (
                Caret { field: id },
                Pickable::IGNORE,
                Visibility::Hidden,
                BackgroundColor(caret_color),
                Node {
                    width: unit(2.0),
                    height: unit(caret_height),
                    flex_shrink: 0.0,
                    ..default()
                },
            ),
        ],
    ));
    id
}

fn choose_field(
    mut presses: MessageReader<PointerPress>,
    fields: Query<(), With<Field>>,
    parents: Query<&ChildOf>,
    mut typing: ResMut<Typing>,
) {
    let mut chosen = None;
    let mut is_pressed = false;
    for press in presses.read() {
        is_pressed = true;
        let ancestors = parents.iter_ancestors(press.entity);
        let mut entities = std::iter::once(press.entity).chain(ancestors);
        chosen = chosen.or_else(|| entities.find(|entity| fields.contains(*entity)));
    }
    if is_pressed && typing.0 != chosen {
        typing.0 = chosen;
    }
}

fn type_text(
    mut input: MessageReader<KeyboardInput>,
    keys: Res<ButtonInput<KeyCode>>,
    mut clipboard: ResMut<Clipboard>,
    mut typing: ResMut<Typing>,
    mut fields: Query<&mut Field>,
    mut submitted: MessageWriter<Submitted>,
) {
    let Some(entity) = typing.0 else {
        return input.clear();
    };
    let Ok(mut field) = fields.get_mut(entity) else {
        typing.0 = None;
        return input.clear();
    };
    // Some keyboards write letters with both keys.
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let control = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) && !alt;
    let pressed = |key: &&KeyboardInput| key.state == ButtonState::Pressed;
    for key in input.read().filter(pressed) {
        match (&key.logical_key, key.key_code) {
            (Key::Enter, _) => {
                submitted.write(Submitted(entity));
            }
            (Key::Backspace, _) if control => field.text.clear(),
            (Key::Backspace, _) => {
                field.text.pop();
            }
            (_, KeyCode::KeyV) if control => {
                if let Some(Ok(text)) = clipboard.fetch_text().poll_result() {
                    field.insert(text.trim());
                }
            }
            (_, KeyCode::KeyC) if control => {
                let _ = clipboard.set_text(field.text.clone());
            }
            _ if control => {}
            _ => field.insert(key.text.as_deref().unwrap_or_default()),
        }
    }
}

fn show_text(fields: Query<&Field, Changed<Field>>, mut lines: Query<(&Line, &mut Caption)>) {
    for (line, mut caption) in &mut lines {
        if let Ok(field) = fields.get(line.field) {
            caption.set_if_neq(field.caption());
        }
    }
}

fn blink(time: Res<Time<Real>>, typing: Res<Typing>, mut carets: Query<(&Caret, &mut Visibility)>) {
    let is_on = (time.elapsed_secs_wrapped() * BLINKS).fract() < 0.5;
    for (caret, mut visibility) in &mut carets {
        let shown = super::kit::shown(is_on && typing.0 == Some(caret.field));
        visibility.set_if_neq(shown);
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<Typing>()
        .add_message::<Submitted>()
        .add_systems(Update, (show_text, blink).chain())
        .add_systems(
            PreUpdate,
            (choose_field, type_text)
                .chain()
                .in_set(WindowInput::Fields),
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_takes_only_letters_and_only_so_many() {
        let mut field = Field::new("ab", 5, 20.0, Color::WHITE);
        field.insert("c\r\nd");
        assert_eq!(field.text, "abcd");
        field.insert("éfg");
        assert_eq!(field.text, "abcdé");
    }
}
