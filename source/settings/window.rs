//! What the settings window looks like: #1232 of `level0`, over the main menu, and #1001 of
//! `level2`, in place of the pause menu, which are the same. All places are measured from the
//! upper left corner of the box around them, in units of the original's canvas.

use super::{
    kinds::{Amount, Choice, KeybindSlot, Kind, Switch},
    ui::{Action, SettingsTab},
};
use crate::{
    lobby::kit::{
        Chooser, GAP, ListPlace, ListStyle, Silent, Slider, WINDOW, black, button, chooser,
        close_button, column, glass, image, open_list, placed, rgb, ring_button, screen,
        scroll_view, shown, sized, slider, tab,
    },
    ui::{
        caption::{Caption, Side},
        hover::{ColorBlock, HoverBgTint, HoverChildImageTint, HoverSfx, Shades},
        menu::unit,
    },
};
use bevy::{
    ecs::hierarchy::ChildSpawnerCommands,
    picking::{Pickable, hover::Hovered},
    prelude::*,
};
use fps_controller::{
    settings::{GameSettings, RESOLUTIONS},
    voice::microphone,
};

/// Above the pause menu and the other windows.
const LAYER: i32 = 40;
/// Of what lies behind the open list of resolutions.
const LIST_LAYER: i32 = LAYER + 1;

const SIZE: [f32; 2] = [960.0, 800.0];
const TAB_WIDTH: f32 = 150.0;
const TAB_LETTERS: f32 = 32.0;
const CROSS: [f32; 4] = [910.0, 15.0, 35.0, 35.0];

/// A page with the column of its scroll bar.
const PAGE: [f32; 4] = [10.0, 100.0, 940.0, 690.0];
const PAGE_SHADE: f32 = 0.102;
const BAR_SHADE: f32 = 0.263;
/// The room around the rows, and beside what stands in a row.
const MARGIN: f32 = 15.0;
const ROW_WIDTH: f32 = 860.0;
const ROW_HEIGHT: f32 = 50.0;
const HIGH_ROW: f32 = 60.0;
const ROW_SHADE: f32 = 0.298;
/// The room above and below what stands in a row.
const EDGE: f32 = 5.0;

const LETTERS: f32 = 40.0;
/// The ground of a value, and the size of its letters.
const VALUE_SHADE: f32 = 0.502;
const VALUE_LETTERS: f32 = 36.0;
const SMALLEST_LETTERS: f32 = 18.0;

/// Where the pieces begin in a row, and their widths.
const RING: [f32; 2] = [795.0, 40.0];
const SLIDER: [f32; 2] = [500.0, 230.0];
const NUMBER: [f32; 2] = [755.0, 90.0];
const KEY: [f32; 2] = [545.0, 300.0];
const RESOLUTION: [f32; 2] = [435.0, 300.0];
const APPLY: [f32; 2] = [745.0, 100.0];
const DEVICE: [f32; 2] = [545.0, 300.0];
const RESET: [f32; 4] = [683.08, 5.35, 151.92, 39.3];

/// The bar of a slider; that of the music is a little darker.
const TRACK_SHADE: f32 = 0.58;
const MUSIC_TRACK_SHADE: f32 = 0.651;

const RESET_NAME: Color = rgb(0xFF2828);
const RESET_BUTTON: Color = rgb(0xFF0007);

/// The `Button` "Apply" colours its word.
const APPLY_WORD: ColorBlock = [0xFFFFFF, 0x2E2E2E, 0x000000, 0xF5F5F5];
const APPLY_LETTERS: f32 = 32.0;

/// In the box of the resolution: its name with the size of the letters, and the arrow.
const RESOLUTION_NAME: [f32; 4] = [10.0, 7.0, 265.0, 37.0];
const RESOLUTION_LETTERS: f32 = 20.0;
const RESOLUTION_ARROW: [f32; 4] = [274.34, 14.91, 20.0, 20.0];
/// The tick here is one of Unity's own. It nearly has the shape of the other one, and this is
/// the rectangle that ours has to fill to look like it.
const TICK: [f32; 4] = [5.57, 6.24, 9.71, 8.31];
const TICK_INK: Color = rgb(0x353535);

/// Small words beside the name of a row.
struct Hint {
    text: &'static str,
    place: [f32; 4],
    letters: f32,
    /// More room from one line to the next, in font sizes.
    gap: f32,
}

const DELAY_HINT: Hint = Hint {
    text: "(Higher value = Higher framerate, but more sluggish mouse response)",
    place: [226.34, 5.0, 243.66, 40.0],
    letters: 15.0,
    gap: 0.0,
};
const DEVICE_HINT: Hint = Hint {
    text: "(If this is wrong, try changing your default input device in Windows)",
    place: [255.0, 5.0, 285.0, 50.0],
    letters: 18.0,
    gap: -0.174,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    Switch(Switch),
    Amount(Amount),
    Choice(Choice),
    Key(KeybindSlot),
    /// "Reset save file".
    Reset,
    Resolution,
    /// The name of the microphone that the system has chosen.
    InputDevice,
}

const GAMEPLAY: [Row; 9] = [
    Row::Switch(Switch::CameraShake),
    Row::Amount(Amount::Fov),
    Row::Amount(Amount::Sensitivity),
    Row::Amount(Amount::InputDelay),
    Row::Switch(Switch::InvertedHorizontal),
    Row::Switch(Switch::InvertedVertical),
    Row::Switch(Switch::ChatMessages),
    Row::Switch(Switch::StreamerMode),
    Row::Reset,
];
const CONTROLS: [Row; 13] = [
    Row::Key(KeybindSlot::Forward),
    Row::Key(KeybindSlot::Backward),
    Row::Key(KeybindSlot::Left),
    Row::Key(KeybindSlot::Right),
    Row::Key(KeybindSlot::Jump),
    Row::Key(KeybindSlot::Sprint),
    Row::Key(KeybindSlot::Crouch),
    Row::Switch(Switch::HoldToCrouch),
    Row::Key(KeybindSlot::Interact),
    Row::Key(KeybindSlot::Inventory),
    Row::Key(KeybindSlot::Drop),
    Row::Key(KeybindSlot::LeftClick),
    Row::Key(KeybindSlot::RightClick),
];
const GRAPHICS: [Row; 10] = [
    Row::Choice(Choice::ShadowQuality),
    Row::Choice(Choice::ShadowResolution),
    Row::Choice(Choice::ShadowDistance),
    Row::Choice(Choice::ShadowCascades),
    Row::Choice(Choice::TextureResolution),
    Row::Choice(Choice::AntiAliasing),
    Row::Switch(Switch::SoftParticles),
    Row::Choice(Choice::Bloom),
    Row::Switch(Switch::MotionBlur),
    Row::Switch(Switch::AmbientOcclusion),
];
const VIDEO: [Row; 5] = [
    Row::Resolution,
    Row::Switch(Switch::Fullscreen),
    Row::Choice(Choice::FullscreenMode),
    Row::Choice(Choice::VSync),
    Row::Amount(Amount::MaxFps),
];
const AUDIO: [Row; 6] = [
    Row::Amount(Amount::MasterVolume),
    Row::Amount(Amount::MusicVolume),
    Row::Choice(Choice::MicrophoneUsage),
    Row::Key(KeybindSlot::VoipKey),
    Row::InputDevice,
    Row::Switch(Switch::DeafenVoices),
];

pub(super) fn rows(tab: SettingsTab) -> &'static [Row] {
    match tab {
        SettingsTab::Gameplay => &GAMEPLAY,
        SettingsTab::Controls => &CONTROLS,
        SettingsTab::Graphics => &GRAPHICS,
        SettingsTab::Video => &VIDEO,
        SettingsTab::Audio => &AUDIO,
    }
}

impl Row {
    fn title(self) -> &'static str {
        match self {
            Self::Switch(switch) => switch.title(),
            Self::Amount(amount) => amount.title(),
            Self::Choice(choice) => choice.title(),
            Self::Key(slot) => slot.title(),
            Self::Reset => "Reset save file",
            Self::Resolution => "Resolution",
            Self::InputDevice => "Input Device",
        }
    }

    fn height(self) -> f32 {
        match self {
            Self::Resolution | Self::InputDevice => HIGH_ROW,
            _ => ROW_HEIGHT,
        }
    }

    fn hint(self) -> Option<Hint> {
        match self {
            Self::Amount(Amount::InputDelay) => Some(DELAY_HINT),
            Self::InputDevice => Some(DEVICE_HINT),
            _ => None,
        }
    }
}

/// The window itself, without the screen around it.
#[derive(Component)]
pub(super) struct SettingsWindow;

/// The rows of one tab. It stays while the window is open, so that it is where it was left.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Page(pub SettingsTab);

/// These show the value of a setting, or change it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Disc(pub Switch);
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Dragged(pub Amount);
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Chosen(pub Choice);

/// A text that follows a setting.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Value {
    Amount(Amount),
    Key(KeybindSlot),
    Resolution,
}

impl Value {
    pub fn text(self, settings: &GameSettings) -> String {
        match self {
            Self::Amount(amount) => amount.read(settings).to_string(),
            Self::Key(slot) => slot.read(settings).label(),
            Self::Resolution => settings.resolution_label(),
        }
    }
}

/// The original darkens nothing behind the window: over the main menu one sees the crab, and in
/// a game the dark ground of the pause menu stays.
pub(super) fn spawn(commands: &mut Commands, open: SettingsTab) {
    let [width, height] = SIZE;
    let window = (
        SettingsWindow,
        sized(width, height),
        BackgroundColor(WINDOW),
    );
    commands.spawn(screen(LAYER)).with_children(|screen| {
        screen.spawn(window).with_children(|window| {
            let tabs = SettingsTab::ALL;
            let width = TAB_WIDTH * tabs.len() as f32;
            window
                .spawn(placed(GAP, GAP, width, 80.0))
                .with_children(|header| {
                    for page in tabs {
                        let action = Action::Show(page);
                        let is_open = page == open;
                        header.spawn(tab(action, page.name(), TAB_WIDTH, TAB_LETTERS, is_open));
                    }
                });
            let [left, top, width, height] = CROSS;
            window.spawn((
                placed(left, top, width, height),
                children![close_button(Action::Close)],
            ));
        });
    });
}

pub(super) fn spawn_page(
    window: &mut ChildSpawnerCommands,
    tab: SettingsTab,
    settings: &GameSettings,
) {
    let [left, top, width, height] = PAGE;
    let content = Node {
        height: auto(),
        padding: UiRect::all(unit(MARGIN)),
        ..column(ROW_WIDTH + 2.0 * MARGIN, 0.0, GAP)
    };
    window
        .spawn((
            Page(tab),
            placed(left, top, width, height),
            BackgroundColor(black(PAGE_SHADE)),
        ))
        .with_children(|page| {
            let bar = black(BAR_SHADE);
            scroll_view(page, [width, height], bar, content, |list| {
                for &row in rows(tab) {
                    spawn_row(list, row, settings);
                }
            });
        });
}

/// A box in a row, with what stands beside it above and below.
fn in_row(row: Row, [left, width]: [f32; 2]) -> Node {
    placed(left, EDGE, width, row.height() - 2.0 * EDGE)
}

fn spawn_row(list: &mut ChildSpawnerCommands, row: Row, settings: &GameSettings) {
    let ground = BackgroundColor(black(ROW_SHADE));
    let place = sized(ROW_WIDTH, row.height());
    list.spawn((place, ground)).with_children(|line| {
        let color = if row == Row::Reset {
            RESET_NAME
        } else {
            Color::WHITE
        };
        line.spawn((
            Pickable::IGNORE,
            in_row(row, [MARGIN, SLIDER[0]]),
            children![Caption::new(row.title(), LETTERS, color)],
        ));
        if let Some(hint) = row.hint() {
            line.spawn(small_words(hint));
        }
        spawn_setting(line, row, settings);
    });
}

fn small_words(hint: Hint) -> impl Bundle {
    let [left, top, width, height] = hint.place;
    let text = Caption::new(hint.text, hint.letters, Color::WHITE);
    (
        Pickable::IGNORE,
        placed(left, top, width, height),
        children![text.wrapped(width).spaced(Vec2::new(0.0, hint.gap))],
    )
}

/// What the player changes.
fn spawn_setting(line: &mut ChildSpawnerCommands, row: Row, settings: &GameSettings) {
    match row {
        Row::Switch(switch) => {
            let ring = ring_button(Action::Toggle(switch), Disc(switch), switch.read(settings));
            line.spawn((in_row(row, RING), children![ring]));
        }
        Row::Amount(amount) => spawn_amount(line, row, amount, settings),
        Row::Choice(choice) => {
            let [left, width, letters] = place_of(choice);
            let values = Chooser {
                names: choice.names(),
                chosen: choice.read(settings),
            };
            let arrows = [-1, 1].map(|step| Action::Step(choice, step));
            line.spawn(in_row(row, [left, width]))
                .with_children(|place| {
                    chooser(place, values, arrows, width, letters).insert(Chosen(choice));
                });
        }
        Row::Key(slot) => spawn_key(line, row, slot, settings),
        Row::Reset => {
            let [left, top, width, height] = RESET;
            let size = [width, height];
            line.spawn((
                placed(left, top, width, height),
                children![button(
                    Action::ResetSave,
                    "Reset",
                    size,
                    LETTERS,
                    RESET_BUTTON
                )],
            ));
        }
        Row::Resolution => spawn_resolution(line, row, settings),
        Row::InputDevice => spawn_device(line, row),
    }
}

/// Where the arrows of a setting begin, how far it is from one end to the other, and the size of
/// the letters between them.
fn place_of(choice: Choice) -> [f32; 3] {
    match choice {
        Choice::FullscreenMode => [374.65, 470.35, LETTERS],
        Choice::VSync => [618.88, 226.12, LETTERS],
        // The only one whose letters follow the room: a line of them is as high as the arrows.
        Choice::MicrophoneUsage => [513.0, 332.0, 34.13],
        _ => [615.0, 230.0, LETTERS],
    }
}

fn spawn_amount(
    line: &mut ChildSpawnerCommands,
    row: Row,
    amount: Amount,
    settings: &GameSettings,
) {
    let [least, most] = amount.bounds().map(|bound| bound as f32);
    let values = Slider {
        value: amount.read(settings) as f32,
        least,
        most,
        step: 1.0,
    };
    let track = black(match amount {
        Amount::MusicVolume => MUSIC_TRACK_SHADE,
        _ => TRACK_SHADE,
    });
    line.spawn(in_row(row, SLIDER))
        .with_children(|place| slider(place, Dragged(amount), values, track));
    let number = Value::Amount(amount);
    line.spawn((
        Pickable::IGNORE,
        in_the_middle(in_row(row, NUMBER)),
        BackgroundColor(black(VALUE_SHADE)),
        children![(
            number,
            Caption::new(number.text(settings), VALUE_LETTERS, Color::WHITE),
        )],
    ));
}

fn in_the_middle(place: Node) -> Node {
    Node {
        justify_content: JustifyContent::Center,
        ..place
    }
}

fn spawn_key(
    line: &mut ChildSpawnerCommands,
    row: Row,
    slot: KeybindSlot,
    settings: &GameSettings,
) {
    let ground = black(VALUE_SHADE);
    let shades = Shades([
        ground,
        glass(rgb(0xB4B4B4), VALUE_SHADE),
        Color::BLACK,
        ground,
    ]);
    let key = Value::Key(slot);
    let name = Caption::new(key.text(settings), VALUE_LETTERS, Color::WHITE);
    line.spawn((
        Action::Listen(slot),
        in_the_middle(in_row(row, KEY)),
        BackgroundColor(ground),
        HoverBgTint::new(shades),
        HoverSfx::default(),
        Hovered::default(),
        children![(key, name.fitting(KEY[1], SMALLEST_LETTERS))],
    ));
}

fn spawn_resolution(line: &mut ChildSpawnerCommands, row: Row, settings: &GameSettings) {
    let [left, top, width, height] = RESOLUTION_NAME;
    let name = Caption::new(
        Value::Resolution.text(settings),
        RESOLUTION_LETTERS,
        Color::WHITE,
    );
    line.spawn((
        Action::OpenResolutions,
        Silent,
        in_row(row, RESOLUTION),
        BackgroundColor(black(VALUE_SHADE)),
        children![
            (
                Pickable::IGNORE,
                placed(left, top, width, height),
                children![(Value::Resolution, name.cut(width))],
            ),
            (image("drop_down", RESOLUTION_ARROW), Pickable::IGNORE),
        ],
    ));
    line.spawn((
        Action::ApplyResolution,
        in_the_middle(in_row(row, APPLY)),
        BackgroundColor(black(VALUE_SHADE)),
        HoverChildImageTint::new(Shades::new(Color::WHITE, APPLY_WORD)),
        HoverSfx::default(),
        Hovered::default(),
        children![Caption::new("Apply", APPLY_LETTERS, Color::WHITE)],
    ));
}

/// This program always listens to the microphone that is the usual one of the system.
fn spawn_device(line: &mut ChildSpawnerCommands, row: Row) {
    let [_, width] = DEVICE;
    let name = microphone::name().unwrap_or_else(|| "None".into());
    let height = row.height() - 2.0 * EDGE;
    let name = Caption::new(name, VALUE_LETTERS, Color::WHITE).side(Side::Middle);
    line.spawn((
        Pickable::IGNORE,
        in_the_middle(in_row(row, DEVICE)),
        BackgroundColor(black(VALUE_SHADE)),
        children![name.within(width, height, SMALLEST_LETTERS)],
    ));
}

/// The list below the box of the resolution. That page does not scroll, so the place of the list
/// in the window is always the same.
pub(super) fn open_resolutions(commands: &mut Commands, window: Entity, chosen: usize) {
    let [page_left, page_top, ..] = PAGE;
    let [left, width] = RESOLUTION;
    let below = EDGE + HIGH_ROW - 2.0 * EDGE;
    let place = ListPlace {
        window,
        layer: LIST_LAYER,
        corner: [page_left + MARGIN + left, page_top + MARGIN + below],
        width,
    };
    let style = ListStyle {
        tick: TICK,
        ink: TICK_INK,
        makes_sounds: false,
    };
    let rows = RESOLUTIONS.iter().enumerate();
    let rows = rows.map(|(number, _)| {
        let resolution = GameSettings {
            resolution_idx: number,
            ..default()
        };
        let action = Action::ChooseResolution(number);
        (action, resolution.resolution_label(), number == chosen)
    });
    open_list(commands, place, &style, rows.collect());
}

/// Everything shows what the settings say now.
pub(super) fn show_values(
    settings: Res<GameSettings>,
    mut discs: Query<(&Disc, &mut Visibility)>,
    mut sliders: Query<(&Dragged, &mut Slider)>,
    mut choosers: Query<(&Chosen, &mut Chooser)>,
    mut texts: Query<(&Value, &mut Caption)>,
) {
    for (disc, mut visibility) in &mut discs {
        visibility.set_if_neq(shown(disc.0.read(&settings)));
    }
    for (dragged, mut slider) in &mut sliders {
        let value = dragged.0.read(&settings) as f32;
        slider.set_if_neq(Slider { value, ..*slider });
    }
    for (chosen, mut chooser) in &mut choosers {
        let chosen = chosen.0.read(&settings);
        chooser.set_if_neq(Chooser { chosen, ..*chooser });
    }
    for (value, mut caption) in &mut texts {
        Caption::set(&mut caption, &value.text(&settings), Color::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        lobby::{art::Art, kit},
        settings::ui::{self, SettingsUiState, open_settings},
        sound::UiSfxCooldown,
        ui::{hover, measure::Stage},
    };
    use fps_controller::settings::InputBind;
    use std::fmt::Debug;

    /// Where the first row of `level0` #1232 begins, and what is free between two rows.
    const FIRST: [f32; 2] = [505.0, 255.0];
    const BETWEEN: f32 = 10.0;

    fn stage() -> Stage {
        Stage::new(|app| {
            // The settings of this computer stay as they are.
            app.insert_resource(GameSettings {
                is_automatic: true,
                ..default()
            })
            .insert_resource(Art::with_goods([]))
            .init_resource::<UiSfxCooldown>();
            hover::install(app);
            kit::install(app);
            ui::install(app);
        })
    }

    fn show(stage: &mut Stage, tab: SettingsTab) {
        let mut state = stage.world().resource_mut::<SettingsUiState>();
        if state.open {
            state.tab = tab;
        } else {
            open_settings(&mut state, tab);
        }
        stage.run();
    }

    #[test]
    fn the_window_stands_where_the_original_puts_it() {
        let mut stage = stage();
        show(&mut stage, SettingsTab::Gameplay);
        let world = stage.world();
        let mut windows = world.query_filtered::<Entity, With<SettingsWindow>>();
        let window = windows.single(world).unwrap();
        stage.assert_place(window, [480.0, 140.0, 960.0, 800.0], "the window");
        for (number, tab) in SettingsTab::ALL.into_iter().enumerate() {
            let button = stage.find(&Action::Show(tab));
            let left = 490.0 + 150.0 * number as f32;
            stage.assert_place(button, [left, 150.0, 150.0, 80.0], tab.name());
        }
        let cross = stage.find(&Action::Close);
        stage.assert_place(cross, [1390.0, 155.0, 35.0, 35.0], "the cross");
        let page = stage.find(&Page(SettingsTab::Gameplay));
        stage.assert_place(page, [490.0, 240.0, 940.0, 690.0], "the page");
    }

    #[test]
    fn every_setting_stands_where_the_original_puts_it() {
        let mut stage = stage();
        for tab in SettingsTab::ALL {
            show(&mut stage, tab);
            let [left, mut top] = FIRST;
            for &row in rows(tab) {
                let name = stage.find_text(row.title());
                let ground = stage.below(stage.below(name));
                let place = [left, top, 860.0, row.height()];
                stage.assert_place(ground, place, row.title());
                let [name_left, name_top, _, name_height] = stage.place(name);
                assert!((name_left - 520.0).abs() < 0.3, "{row:?} at {name_left}");
                let middle = name_top + 0.5 * name_height - top;
                assert!((middle - 0.5 * row.height()).abs() < 0.3, "{row:?}");
                for (piece, place) in pieces(&mut stage, row, top) {
                    stage.assert_place(piece, place, row.title());
                }
                top += row.height() + BETWEEN;
            }
        }
    }

    /// What the player presses or reads in a row that begins at `top`, and where that is.
    fn pieces(stage: &mut Stage, row: Row, top: f32) -> Vec<(Entity, [f32; 4])> {
        let line = |left, width| [left, top + 5.0, width, row.height() - 10.0];
        match row {
            Row::Switch(switch) => {
                let ring = stage.find(&Action::Toggle(switch));
                let disc = stage.find(&Disc(switch));
                let inside = [1310.0, top + 15.0, 20.0, 20.0];
                vec![(ring, line(1300.0, 40.0)), (disc, inside)]
            }
            Row::Amount(amount) => {
                let slider = stage.find(&Dragged(amount));
                let number = stage.find(&Value::Amount(amount));
                let [least, most] = amount.bounds().map(|bound| bound as f32);
                let value = amount.read(&GameSettings::default()) as f32;
                let share = (value - least) / (most - least);
                vec![
                    (slider, line(1005.0, 230.0)),
                    (stage.top(slider), line(1007.5 + 210.0 * share, 15.0)),
                    (stage.below(number), line(1260.0, 90.0)),
                ]
            }
            Row::Key(slot) => {
                let key = stage.find(&Action::Listen(slot));
                vec![(key, line(1050.0, 300.0))]
            }
            Row::Choice(choice) => {
                let left = match choice {
                    Choice::FullscreenMode => 879.65,
                    Choice::VSync => 1123.88,
                    Choice::MicrophoneUsage => 1018.0,
                    _ => 1120.0,
                };
                let arrows = [-1, 1].map(|step| stage.find(&Action::Step(choice, step)));
                let places = [left, 1310.0].map(|left| line(left, 40.0));
                arrows.into_iter().zip(places).collect()
            }
            Row::Reset => {
                let reset = stage.find(&Action::ResetSave);
                vec![(reset, [1188.08, 740.35, 151.92, 39.3])]
            }
            Row::Resolution => {
                let list = stage.find(&Action::OpenResolutions);
                let apply = stage.find(&Action::ApplyResolution);
                vec![(list, line(940.0, 300.0)), (apply, line(1250.0, 100.0))]
            }
            // Its words are those of the computer.
            Row::InputDevice => Vec::new(),
        }
    }

    #[test]
    fn every_row_changes_a_setting_of_its_own() {
        let rows: Vec<Row> = SettingsTab::ALL
            .iter()
            .flat_map(|&tab| rows(tab))
            .copied()
            .collect();
        let switches = rows.iter().filter_map(|row| match row {
            Row::Switch(switch) => Some(*switch),
            _ => None,
        });
        change_each(switches.collect(), |value| !value);
        let amounts = rows.iter().filter_map(|row| match row {
            Row::Amount(amount) => Some(*amount),
            _ => None,
        });
        change_each(amounts.collect(), |value| value + 1);
        let choices = rows.iter().filter_map(|row| match row {
            Row::Choice(choice) => Some(*choice),
            _ => None,
        });
        change_each(choices.collect(), |value| value + 1);
        let keys = rows.iter().filter_map(|row| match row {
            Row::Key(slot) => Some(*slot),
            _ => None,
        });
        change_each(keys.collect(), |_| InputBind::Key(KeyCode::F13));
    }

    /// Nothing but the setting itself has another value then.
    fn change_each<K: Kind + PartialEq + Debug>(all: Vec<K>, other: impl Fn(K::Value) -> K::Value) {
        let before = GameSettings::default();
        assert!(!all.is_empty());
        for &changed in &all {
            let mut settings = before.clone();
            let place = changed.place(&mut settings);
            *place = other(*place);
            for &kind in &all {
                let is_other = kind.read(&settings) != kind.read(&before);
                assert_eq!(is_other, kind == changed, "{changed:?} and {kind:?}");
            }
        }
    }
}
