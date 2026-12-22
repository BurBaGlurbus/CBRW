//! What lies around: dropped items, flying snowballs, and the white line around whatever the
//! interaction key would use now (`DetectItems.AddHighlight` `0xBDD460`).

use super::{
    ItemModel,
    models::Workshop,
    outline::{Lines, Step, closed},
};
use crate::lobby::is_online;
use bevy::prelude::*;
use fps_controller::online::{
    combat::Snowball,
    things::{DroppedItem, Reach, Target, Usable},
};

/// Something that has got its meshes.
#[derive(Component)]
struct Shown;

type NotShown<T> = (With<T>, Without<Shown>);

fn show(
    mut commands: Commands,
    workshop: Res<Workshop>,
    items: Query<(Entity, &DroppedItem), Without<Shown>>,
    snowballs: Query<Entity, NotShown<Snowball>>,
) {
    let Some(models) = workshop.models() else {
        return;
    };
    for (entity, thing) in &items {
        let number = usize::try_from(thing.item).ok();
        if let Some(item) = number.and_then(|number| models.items.get(number)) {
            for mesh in models.hang(&item.parts, &mut commands, entity) {
                commands
                    .entity(mesh)
                    .insert(Usable(Target::Object(thing.object)));
            }
        }
        let marks = (Shown, ItemModel(thing.item));
        commands.entity(entity).try_insert(marks);
    }
    for entity in &snowballs {
        models.hang(&models.things.snowball, &mut commands, entity);
        commands.entity(entity).try_insert(Shown);
    }
}

/// The white line, and what it is around.
#[derive(Default)]
struct Highlight {
    target: Option<Target>,
    meshes: Vec<Entity>,
}

fn highlight(
    mut commands: Commands,
    reach: Option<Res<Reach>>,
    lines: Res<Lines>,
    mut meshes: ResMut<Assets<Mesh>>,
    usable: Query<(Entity, &Usable, &Mesh3d)>,
    mut highlight: Local<Highlight>,
) {
    let target = reach.and_then(|reach| reach.target);
    if target == highlight.target && (target.is_none() || !highlight.meshes.is_empty()) {
        return;
    }
    highlight.target = target;
    for mesh in highlight.meshes.drain(..) {
        commands.entity(mesh).try_despawn();
    }
    let Some(target) = target else {
        return;
    };
    for (entity, _, Mesh3d(mesh)) in usable.iter().filter(|(_, usable, _)| usable.0 == target) {
        let closed = meshes.get(mesh).and_then(closed);
        let closed = closed.map_or_else(|| mesh.clone(), |closed| meshes.add(closed));
        for (step, look) in lines.thing.looks() {
            let shape = if step == Step::Draw { &closed } else { mesh };
            let drawn = commands.spawn((Mesh3d(shape.clone()), look, ChildOf(entity)));
            highlight.meshes.push(drawn.id());
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, (show.run_if(is_online), highlight));
}
