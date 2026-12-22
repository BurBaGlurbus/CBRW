//! The four items at the top of the screen (`InventoryUI`). They show for a moment whenever
//! something about them changes.

use super::approach;
use crate::{
    lobby::{
        art::{Art, Picture},
        is_online,
        kit::{Group, black, placed, shown, sized},
    },
    ui::{
        caption::{Caption, Face},
        menu::unit,
    },
};
use bevy::{ecs::hierarchy::ChildSpawnerCommands, picking::Pickable, prelude::*};
use fps_controller::{
    net::items::{ITEMS, SLOTS},
    online::Online,
};

/// Seconds for which the items stay after a change.
const STAYS: f32 = 2.5;
const FADE: f32 = 0.2;
const OTHER_SLOTS: f32 = 0.5;
/// The mark of a new choice comes from so far above.
const JUMP: f32 = 30.0;

const ICONS: [&str; ITEMS.len()] = [
    "item_0", "item_1", "item_2", "item_3", "item_4", "item_5", "item_6", "item_7", "item_8",
    "item_9", "item_10", "item_11", "item_12", "item_13",
];

#[derive(Component)]
struct Row {
    stays: f32,
    chosen: usize,
    items: [Option<i32>; SLOTS],
}

#[derive(Component, Clone, Copy)]
struct Slot(usize);

#[derive(Component)]
struct Icon(usize);

#[derive(Component)]
struct ItemName(usize);

/// The darker field behind the item in the hand.
#[derive(Component)]
struct Mark {
    slot: usize,
    height: f32,
}

pub fn spawn(hud: &mut ChildSpawnerCommands) {
    let row = Row {
        stays: STAYS,
        chosen: 0,
        items: [None; SLOTS],
    };
    let place = Node {
        left: percent(50),
        margin: UiRect::left(unit(-275.0)),
        column_gap: unit(20.0),
        justify_content: JustifyContent::Center,
        ..placed(0.0, 20.0, 550.0, 120.0)
    };
    hud.spawn((row, Group(0.0), Pickable::IGNORE, place))
        .with_children(|row| {
            for slot in 0..SLOTS {
                spawn_slot(row, slot);
            }
        });
}

fn spawn_slot(row: &mut ChildSpawnerCommands, slot: usize) {
    let place = Node {
        position_type: PositionType::Relative,
        ..sized(110.0, 110.0)
    };
    let text = |text: String, size| Caption::new(text, size, Color::WHITE).face(Face::Item);
    let middle = |left, top, width| Node {
        justify_content: JustifyContent::Center,
        ..placed(left, top, width, 30.0)
    };
    let own_strength = if slot == 0 { 1.0 } else { OTHER_SLOTS };
    row.spawn((Slot(slot), Group(own_strength), Pickable::IGNORE, place))
        .with_children(|place| {
            place.spawn((
                Mark { slot, height: 0.0 },
                Group(if slot == 0 { 1.0 } else { 0.0 }),
                Picture("fade_box"),
                Pickable::IGNORE,
                ImageNode {
                    color: black(0.502),
                    ..default()
                },
                UiTransform::default(),
                placed(-2.5, 0.1, 115.0, 115.0),
            ));
            place.spawn((
                Icon(slot),
                Picture(ICONS[0]),
                Pickable::IGNORE,
                Visibility::Hidden,
                placed(5.0, -1.4, 100.0, 100.0),
            ));
            let number = text((slot + 1).to_string(), 22.0);
            place.spawn((Pickable::IGNORE, middle(80.0, 0.0, 30.0), children![number]));
            let name = text(String::new(), 18.0).fitting(95.4, 14.0);
            place.spawn((
                Pickable::IGNORE,
                middle(7.3, 80.0, 95.4),
                children![(ItemName(slot), name)],
            ));
        });
}

/// Compares the slots with what the player carries.
fn follow(
    online: Res<Online>,
    art: Res<Art>,
    mut rows: Query<&mut Row>,
    mut slots: Query<(&Slot, &mut Group), Without<Mark>>,
    mut marks: Query<(&mut Mark, &mut Group), Without<Slot>>,
    mut icons: Query<(&Icon, &mut Picture, &mut Visibility)>,
    mut names: Query<(&ItemName, &mut Caption)>,
) {
    let hands = online.client().hands();
    let items = std::array::from_fn(|slot| hands.inventory().get(slot).map(|held| held.item));
    let chosen = hands.slot();
    for (Icon(slot), mut picture, mut visibility) in &mut icons {
        let icon = items[*slot].and_then(|item| ICONS.get(usize::try_from(item).ok()?));
        visibility.set_if_neq(shown(icon.is_some()));
        if let Some(icon) = icon {
            picture.set_if_neq(Picture(icon));
        }
    }
    for (ItemName(slot), mut caption) in &mut names {
        let name = items[*slot].and_then(|item| art.item_name(item));
        Caption::set(&mut caption, name.unwrap_or_default(), Color::WHITE);
    }
    for mut row in &mut rows {
        if row.items != items {
            row.items = items;
            row.stays = STAYS;
        }
        if row.chosen != chosen {
            row.chosen = chosen;
            row.stays = STAYS;
            for (slot, mut group) in &mut slots {
                group.0 = if slot.0 == chosen { 1.0 } else { OTHER_SLOTS };
            }
            for (mut mark, mut group) in &mut marks {
                group.0 = 0.0;
                mark.height = JUMP;
            }
        }
    }
}

fn animate(
    time: Res<Time<Real>>,
    mut rows: Query<(&mut Row, &mut Group), Without<Mark>>,
    mut marks: Query<(&mut Mark, &mut Group, &mut UiTransform)>,
) {
    let seconds = time.delta_secs();
    for (mut row, mut group) in &mut rows {
        let goal = if row.stays > 0.0 { 1.0 } else { 0.0 };
        row.stays -= seconds;
        let next = group.fade(goal, seconds, FADE);
        group.set_if_neq(next);
        for (mut mark, mut strength, mut place) in &mut marks {
            let goal = if mark.slot == row.chosen { 1.0 } else { 0.0 };
            let next = match goal {
                0.0 => Group(0.0),
                _ => strength.fade(goal, seconds, FADE),
            };
            strength.set_if_neq(next);
            if mark.height > 0.01 {
                mark.height = approach(mark.height, 0.0, 10.0, seconds);
                place.translation.y = unit(-mark.height);
            }
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, (follow, animate).chain().run_if(is_online));
}
