//! The window with the settings, over the main menu and in a game. What it looks like is in
//! `window.rs`, which settings there are in `kinds.rs`, and what they do in `config.rs` and in
//! the parts of the program that they are about.

use super::{
    kinds::{Choice, KeybindSlot, Kind, Switch},
    question::{self, Answer, KeyQuestion},
    window::{self, Dragged, Page, SettingsWindow},
};
use crate::lobby::{
    WindowInput,
    art::Art,
    kit::{Chooser, KitSystems, OpenLists, Presses, Slider, Tab, UiSound},
};
use bevy::prelude::*;
use fps_controller::settings::GameSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Gameplay,
    Controls,
    Graphics,
    Video,
    Audio,
}

impl SettingsTab {
    pub const ALL: [Self; 5] = [
        Self::Gameplay,
        Self::Controls,
        Self::Graphics,
        Self::Video,
        Self::Audio,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Gameplay => "Gameplay",
            Self::Controls => "Controls",
            Self::Graphics => "Graphics",
            Self::Video => "Video",
            Self::Audio => "Audio",
        }
    }
}

#[derive(Resource, Debug, Default)]
pub struct SettingsUiState {
    pub open: bool,
    pub tab: SettingsTab,
    /// The next key that is pressed is meant for this.
    pub listening_key: Option<KeybindSlot>,
}

/// The player has reset the save file, which holds more than the settings in the original.
#[derive(Message, Debug, Clone, Copy)]
pub struct SaveReset;

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Close,
    Show(SettingsTab),
    Toggle(Switch),
    /// Goes on by so many values.
    Step(Choice, isize),
    Listen(KeybindSlot),
    OpenResolutions,
    ChooseResolution(usize),
    ApplyResolution,
    ResetSave,
}

/// Shows the window when somebody has opened it, in `Update`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SettingsAppear;

pub fn install(app: &mut App) {
    let is_open = |state: Res<SettingsUiState>| state.open;
    super::preview::install(app);
    app.init_resource::<SettingsUiState>()
        .add_message::<SaveReset>()
        .add_systems(
            PreUpdate,
            (hear_keys, close_with_escape, pressed.pipe(act))
                .chain()
                .in_set(WindowInput::Windows)
                .run_if(is_open),
        )
        .add_systems(
            Update,
            (
                (show_window, show_page, show_question)
                    .chain()
                    .run_if(resource_changed::<SettingsUiState>)
                    .in_set(SettingsAppear),
                window::show_values.run_if(resource_changed::<GameSettings>),
            )
                .chain()
                .before(KitSystems::Show),
        )
        .add_systems(
            Update,
            take_amounts
                .pipe(rattle)
                .after(KitSystems::Move)
                .before(KitSystems::Show)
                .before(window::show_values)
                .run_if(is_open),
        );
}

pub fn open_settings(state: &mut SettingsUiState, tab: SettingsTab) {
    *state = SettingsUiState {
        open: true,
        tab,
        listening_key: None,
    };
}

pub fn close_settings(state: &mut SettingsUiState) {
    state.open = false;
    state.listening_key = None;
}

fn hear_keys(
    mut state: ResMut<SettingsUiState>,
    mut settings: ResMut<GameSettings>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
) {
    if let Some(slot) = state.listening_key
        && let Some(answer) = question::answer(&mut keys, &mut mouse)
    {
        state.listening_key = None;
        if let Answer::Key(bind) = answer {
            *slot.place(&mut settings) = bind;
            settings.save();
        }
    }
}

/// `EscapeUI.Update` `0x17FF470` presses the close button.
fn close_with_escape(mut state: ResMut<SettingsUiState>, mut keys: ResMut<ButtonInput<KeyCode>>) {
    if keys.clear_just_pressed(KeyCode::Escape) {
        close_settings(&mut state);
    }
}

fn pressed(mut presses: Presses<Action>) -> Vec<Action> {
    presses.read()
}

fn act(
    In(actions): In<Vec<Action>>,
    mut commands: Commands,
    mut state: ResMut<SettingsUiState>,
    mut settings: ResMut<GameSettings>,
    mut resets: MessageWriter<SaveReset>,
    mut lists: OpenLists,
    windows: Query<Entity, With<SettingsWindow>>,
) {
    for action in actions {
        match action {
            Action::Close => close_settings(&mut state),
            Action::Show(tab) => state.tab = tab,
            Action::Listen(slot) => state.listening_key = Some(slot),
            Action::OpenResolutions => {
                for window in &windows {
                    window::open_resolutions(&mut commands, window, settings.resolution_idx);
                }
            }
            Action::ResetSave => {
                settings.reset_to_defaults();
                resets.write(SaveReset);
            }
            Action::Toggle(switch) => {
                let place = switch.place(&mut settings);
                *place = !*place;
                keep(&mut settings);
            }
            Action::Step(choice, step) => {
                let place = choice.place(&mut settings);
                let mut chooser = Chooser {
                    names: choice.names(),
                    chosen: *place,
                };
                chooser.go(step);
                *place = chooser.chosen;
                keep(&mut settings);
            }
            Action::ChooseResolution(number) => {
                lists.dismiss();
                settings.resolution_idx = number;
                keep(&mut settings);
            }
            Action::ApplyResolution => {
                settings.pending_resolution_apply = true;
                keep(&mut settings);
            }
        }
    }
}

fn keep(settings: &mut GameSettings) {
    settings.clamp_all();
    settings.save();
}

/// The slider that the player drags sets its value at once. It is saved when the mouse button is
/// released. Returns whether there is another value.
fn take_amounts(
    mouse: Res<ButtonInput<MouseButton>>,
    sliders: Query<(&Dragged, &Slider), Changed<Slider>>,
    mut settings: ResMut<GameSettings>,
    mut is_unsaved: Local<bool>,
) -> bool {
    let mut has_moved = false;
    for (&Dragged(amount), slider) in &sliders {
        let [least, most] = amount.bounds();
        let value = (slider.value.round() as i32).clamp(least, most);
        if value != amount.read(&settings) {
            *amount.place(&mut settings) = value;
            has_moved = true;
        }
    }
    *is_unsaved |= has_moved;
    if *is_unsaved && !mouse.pressed(MouseButton::Left) {
        *is_unsaved = false;
        settings.save();
    }
    has_moved
}

fn rattle(In(has_moved): In<bool>, mut sound: UiSound) {
    if has_moved {
        sound.scroll();
    }
}

fn show_window(
    mut commands: Commands,
    state: Res<SettingsUiState>,
    mut art: ResMut<Art>,
    windows: Query<(Entity, &ChildOf), With<SettingsWindow>>,
) {
    let is_there = !windows.is_empty();
    if state.open && !is_there {
        art.ask_for_pictures();
        window::spawn(&mut commands, state.tab);
    } else if !state.open {
        for (_, screen) in &windows {
            commands.entity(screen.parent()).despawn();
        }
    }
}

/// The page of the open tab is filled when it is shown for the first time.
fn show_page(
    mut commands: Commands,
    state: Res<SettingsUiState>,
    settings: Res<GameSettings>,
    windows: Query<Entity, With<SettingsWindow>>,
    mut pages: Query<(&Page, &mut Node)>,
    mut tabs: Query<(&Action, &mut Tab)>,
) {
    if !state.open {
        return;
    }
    for (action, mut tab) in &mut tabs {
        if let Action::Show(page) = *action {
            let is_lit = page == state.tab;
            tab.set_if_neq(Tab { is_lit });
        }
    }
    let mut is_filled = false;
    for (page, mut node) in &mut pages {
        let is_shown = page.0 == state.tab;
        is_filled |= is_shown;
        let display = if is_shown {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if is_filled {
        return;
    }
    for window in &windows {
        commands
            .entity(window)
            .with_children(|window| window::spawn_page(window, state.tab, &settings));
    }
}

fn show_question(
    mut commands: Commands,
    state: Res<SettingsUiState>,
    questions: Query<Entity, With<KeyQuestion>>,
) {
    let asked = state.listening_key.filter(|_| state.open);
    match (asked, questions.iter().next()) {
        (Some(slot), None) => question::spawn(&mut commands, slot),
        (None, Some(question)) => commands.entity(question).despawn(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{settings::preview::click_on, sound::UiSfxCooldown};
    use bevy::{ecs::system::RunSystemOnce, picking::events::PointerClick};
    use fps_controller::settings::InputBind;

    /// The settings are open, and this hears the keys.
    fn listening() -> (World, Schedule) {
        let mut world = World::new();
        world.insert_resource(GameSettings {
            is_automatic: true,
            ..default()
        });
        world.insert_resource(SettingsUiState {
            open: true,
            listening_key: Some(KeybindSlot::Jump),
            ..default()
        });
        world.init_resource::<ButtonInput<KeyCode>>();
        world.init_resource::<ButtonInput<MouseButton>>();
        let mut schedule = Schedule::default();
        schedule.add_systems((hear_keys, close_with_escape).chain());
        (world, schedule)
    }

    /// Returns whether anybody else can still see the press.
    fn press<T: Copy + Eq + Send + Sync + std::hash::Hash + 'static>(
        world: &mut World,
        schedule: &mut Schedule,
        key: T,
    ) -> bool {
        world.resource_mut::<ButtonInput<T>>().press(key);
        schedule.run(world);
        let mut keys = world.resource_mut::<ButtonInput<T>>();
        let is_seen = keys.just_pressed(key);
        keys.reset_all();
        is_seen
    }

    #[test]
    fn the_first_key_is_the_new_one() {
        let (mut world, mut schedule) = listening();
        world.clear_trackers();
        schedule.run(&mut world);
        // Whoever follows the settings has nothing to do while nobody presses anything.
        assert!(!world.is_resource_changed::<GameSettings>());
        assert!(!press(&mut world, &mut schedule, KeyCode::KeyF));
        let jump = |world: &World| world.resource::<GameSettings>().keys.jump;
        assert_eq!(jump(&world), InputBind::Key(KeyCode::KeyF));
        // Nobody asks any more.
        assert!(press(&mut world, &mut schedule, KeyCode::KeyG));
        assert_eq!(jump(&world), InputBind::Key(KeyCode::KeyF));
        let mut state = world.resource_mut::<SettingsUiState>();
        state.listening_key = Some(KeybindSlot::Jump);
        assert!(!press(&mut world, &mut schedule, MouseButton::Right));
        assert_eq!(jump(&world), InputBind::Mouse(MouseButton::Right));
    }

    #[test]
    fn escape_closes_only_what_is_in_front() {
        let (mut world, mut schedule) = listening();
        let before = world.resource::<GameSettings>().clone();
        assert!(!press(&mut world, &mut schedule, KeyCode::Escape));
        let state = world.resource::<SettingsUiState>();
        assert!(state.open && state.listening_key.is_none());
        assert!(!press(&mut world, &mut schedule, KeyCode::Escape));
        assert!(!world.resource::<SettingsUiState>().open);
        assert_eq!(*world.resource::<GameSettings>(), before);
    }

    /// The settings are not all that the original keeps in its save.
    #[test]
    fn whoever_resets_the_save_file_tells_the_others() {
        let mut world = World::new();
        // The settings of this computer stay as they are.
        world.insert_resource(GameSettings {
            fov: 100,
            is_automatic: true,
            ..default()
        });
        world.insert_resource(SettingsUiState {
            open: true,
            ..default()
        });
        world.init_resource::<Time>();
        world.init_resource::<UiSfxCooldown>();
        world.init_resource::<Messages<PointerClick>>();
        world.init_resource::<Messages<SaveReset>>();
        let button = world.spawn(Action::ResetSave).id();
        world.write_message(click_on(button));
        world.run_system_once(pressed.pipe(act)).unwrap();
        assert_eq!(world.resource::<GameSettings>().fov, 85);
        assert_eq!(world.resource::<Messages<SaveReset>>().len(), 1);
    }
}
