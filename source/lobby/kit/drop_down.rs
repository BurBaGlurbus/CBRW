//! The list that opens below a button (`TMP_Dropdown`). There is one at most.

use super::{Group, button_colors, everywhere, placed, quiet_colors, rgb, shown, sized};
use crate::{
    lobby::{WindowInput, art::Picture},
    ui::{
        caption::Caption,
        hover::{PLAIN, Shades},
        menu::unit,
    },
};
use bevy::{
    ecs::system::SystemParam,
    picking::{Pickable, events::PointerClick},
    prelude::*,
};

/// `m_AlphaFadeSpeed`.
const SECONDS: f32 = 0.15;
const ROW: f32 = 20.0;
/// White above the first row and below the last one.
const EDGE: f32 = 4.0;
const GROUND: Color = rgb(0xF5F5F5);
/// Of the names: their colour and size, where they begin, their height, and what is free behind.
const INK: Color = rgb(0x323232);
const LETTERS: f32 = 14.0;
const NAME: [f32; 2] = [20.0, 2.0];
const NAME_HEIGHT: f32 = 17.0;
const BEHIND: f32 = 10.0;

/// The button makes no sound when it is pressed.
#[derive(Component)]
pub struct Silent;

/// Where a list opens, measured in the window that it belongs to.
pub struct ListPlace {
    pub window: Entity,
    /// Of what lies behind the list and closes it. The list lies one layer higher.
    pub layer: i32,
    pub corner: [f32; 2],
    pub width: f32,
}

/// What differs from one window to the other.
pub struct ListStyle {
    /// The rectangle that the mark of the chosen row fills, and its colour.
    pub tick: [f32; 4],
    pub ink: Color,
    pub makes_sounds: bool,
}

/// A row: what it does, its name, and whether it is the chosen one.
pub type ListRow<A> = (A, String, bool);

/// `is_going` when the player has chosen a row.
#[derive(Component, Default)]
struct List {
    is_going: bool,
}

/// Lies behind a list. A click on it closes the list.
#[derive(Component)]
struct Blocker;

/// All rows are to be seen at once: no list here is so long that it would have to scroll.
pub fn open_list<A: Component>(
    commands: &mut Commands,
    place: ListPlace,
    style: &ListStyle,
    rows: Vec<ListRow<A>>,
) {
    let ListPlace {
        window,
        layer,
        corner: [left, top],
        width,
    } = place;
    commands.spawn((Blocker, GlobalZIndex(layer), everywhere(), ChildOf(window)));
    let height = ROW * rows.len() as f32 + 2.0 * EDGE;
    let list = (
        List::default(),
        Group(0.0),
        GlobalZIndex(layer + 1),
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::vertical(unit(EDGE)),
            ..placed(left, top, width, height)
        },
        BackgroundColor(Color::WHITE),
        ChildOf(window),
    );
    commands.spawn(list).with_children(|list| {
        for (action, name, is_chosen) in rows {
            let shades = Shades::new(GROUND, PLAIN);
            let mut row = list.spawn((action, sized(width, ROW)));
            if style.makes_sounds {
                row.insert(button_colors(shades));
            } else {
                row.insert((Silent, quiet_colors(shades)));
            }
            let room = width - NAME[0] - BEHIND;
            let [left, top, across, down] = style.tick;
            row.insert(children![
                (
                    Picture("tick"),
                    placed(left, top, across, down),
                    ImageNode {
                        color: style.ink,
                        ..default()
                    },
                    Pickable::IGNORE,
                    shown(is_chosen),
                ),
                (
                    Pickable::IGNORE,
                    placed(NAME[0], NAME[1], room, NAME_HEIGHT),
                    children![Caption::new(name, LETTERS, INK)],
                ),
            ]);
        }
    });
}

/// Closes what is open.
#[derive(SystemParam)]
pub struct OpenLists<'w, 's> {
    commands: Commands<'w, 's>,
    blockers: Query<'w, 's, Entity, With<Blocker>>,
    lists: Query<'w, 's, &'static mut List>,
}

impl OpenLists<'_, '_> {
    pub fn dismiss(&mut self) {
        for blocker in &self.blockers {
            self.commands.entity(blocker).despawn();
        }
        for mut list in &mut self.lists {
            list.is_going = true;
        }
    }
}

/// A click beside a list only closes it.
fn close_lists(mut clicks: MessageReader<PointerClick>, mut open: OpenLists) {
    if clicks
        .read()
        .any(|click| open.blockers.contains(click.entity))
    {
        open.dismiss();
    }
}

fn fade_lists(
    mut commands: Commands,
    time: Res<Time>,
    mut lists: Query<(Entity, &List, &mut Group)>,
) {
    for (entity, list, mut group) in &mut lists {
        let goal = if list.is_going { 0.0 } else { 1.0 };
        let next = group.fade(goal, time.delta_secs(), SECONDS);
        group.set_if_neq(next);
        if list.is_going && next.0 == 0.0 {
            commands.entity(entity).despawn();
        }
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(PreUpdate, close_lists.in_set(WindowInput::Windows))
        .add_systems(Update, fade_lists);
}
