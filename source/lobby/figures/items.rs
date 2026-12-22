//! What lies and flies around: dropped items, snowballs, the attacks of the crab, and the
//! white line around whatever the interaction key would use now (`DetectItems.AddHighlight`
//! `0xBDD460`).

use super::{
    Backstage, ItemModel,
    models::Workshop,
    outline::{Lines, closed},
};
use crate::lobby::is_online;
use bevy::{camera::visibility::NoFrustumCulling, light::NotShadowCaster, prelude::*};
use fps_controller::online::{
    combat::Snowball,
    modes::crab_attacks::{FireBall, Mark, Ring},
    things::{DroppedItem, Reach, Target, Usable},
};

/// Something that has got its meshes.
#[derive(Component)]
struct Shown;

type NotShown<T> = (With<T>, Without<Shown>);

fn show_items(
    mut commands: Commands,
    workshop: Res<Workshop>,
    items: Query<(Entity, &DroppedItem), Without<Shown>>,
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
}

fn show_attacks(
    mut commands: Commands,
    workshop: Res<Workshop>,
    snowballs: Query<Entity, NotShown<Snowball>>,
    fire_balls: Query<Entity, NotShown<FireBall>>,
    rings: Query<Entity, NotShown<Ring>>,
    marks: Query<Entity, NotShown<Mark>>,
) {
    let Some(models) = workshop.models() else {
        return;
    };
    let things = &models.things;
    let flying = snowballs.iter().map(|entity| (entity, &things.snowball));
    let burning = fire_balls.iter().map(|entity| (entity, &things.fire_ball));
    let growing = rings.iter().map(|entity| (entity, &things.ring));
    for (entity, parts) in flying.chain(burning).chain(growing) {
        models.hang(parts, &mut commands, entity);
        commands.entity(entity).try_insert(Shown);
    }
    for entity in &marks {
        for mesh in models.hang(&things.mark, &mut commands, entity) {
            commands.entity(mesh).insert(NotShadowCaster);
        }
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
        for look in lines.thing.looks() {
            let drawn = commands.spawn((Mesh3d(closed.clone()), look, ChildOf(entity)));
            highlight.meshes.push(drawn.id());
        }
    }
}

/// The three steps of the line get ready together. A thing would flash white if only the
/// second one was.
fn rehearse(
    mut commands: Commands,
    lines: Res<Lines>,
    mut meshes: ResMut<Assets<Mesh>>,
    stages: Query<Entity, Added<Backstage>>,
) {
    for stage in &stages {
        let Some(mesh) = closed(&Cuboid::default().mesh().build()) else {
            continue;
        };
        let mesh = Mesh3d(meshes.add(mesh));
        for look in lines.thing.looks() {
            commands.spawn((mesh.clone(), look, NoFrustumCulling, ChildOf(stage)));
        }
    }
}

pub fn install(app: &mut App) {
    let show = (show_items, show_attacks, rehearse).run_if(is_online);
    app.add_systems(Update, (show, highlight));
}
