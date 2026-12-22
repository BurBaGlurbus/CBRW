//! The health of the crab at the lower edge of the screen (`CrabFightCrabBossBar`). It comes
//! with the crab and stays when that is dead.

use super::{approach, from_middle};
use crate::{
    lobby::{
        is_online,
        kit::{placed, rgb},
    },
    ui::caption::Caption,
};
use bevy::{ecs::hierarchy::ChildSpawnerCommands, picking::Pickable, prelude::*};
use fps_controller::{
    net::round::FULL_HEALTH,
    online::{Online, modes::crab::Boss},
};

/// Everything grows out of the point so far below the middle of the screen.
const MIDDLE: f32 = 462.0;
const WIDTH: f32 = 855.0;
const HEIGHT: f32 = 140.0;
const TOP: f32 = MIDDLE - HEIGHT / 2.0;
/// The middle of the bar and of the name, below that of the screen.
const BAR_MIDDLE: f32 = 482.0;
const BAR_HEIGHT: f32 = 41.0;
const NAME_MIDDLE: f32 = 427.3;
const NAME_SIZE: f32 = 61.6;
/// `Update` `0xDE5080`.
const GROWTH: f32 = 5.0;
const CHANGE: f32 = 10.0;

/// How much of its size it has.
#[derive(Component)]
struct BossBar(f32);

/// How much of the bar is filled.
#[derive(Component)]
struct Filling(f32);

pub fn spawn(hud: &mut ChildSpawnerCommands) {
    let bar = placed(0.0, BAR_MIDDLE - BAR_HEIGHT / 2.0 - TOP, WIDTH, BAR_HEIGHT);
    let filling = Node {
        width: percent(100),
        ..placed(0.0, 0.0, WIDTH, BAR_HEIGHT)
    };
    let name = Node {
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..placed(0.0, 0.0, WIDTH, 2.0 * (NAME_MIDDLE - TOP))
    };
    let text = Caption::new("Tantan", NAME_SIZE, Color::WHITE).shadowed();
    hud.spawn((
        BossBar(0.0),
        Pickable::IGNORE,
        Visibility::Hidden,
        from_middle(-WIDTH / 2.0, TOP, WIDTH, HEIGHT),
        UiTransform::default(),
        children![
            (
                Pickable::IGNORE,
                bar,
                BackgroundColor(rgb(0xB70000)),
                children![(
                    Filling(1.0),
                    Pickable::IGNORE,
                    filling,
                    BackgroundColor(rgb(0x38FF00)),
                )],
            ),
            (Pickable::IGNORE, name, children![text]),
        ],
    ));
}

fn show(
    time: Res<Time>,
    (online, boss): (Res<Online>, Res<Boss>),
    mut bars: Query<(&mut BossBar, &mut UiTransform, &mut Visibility)>,
    mut fillings: Query<(&mut Filling, &mut Node)>,
) {
    let Some(round) = online.round() else { return };
    let seconds = time.delta_secs();
    for (mut bar, mut transform, mut visibility) in &mut bars {
        if bar.0 == 0.0 && !boss.is_there() || bar.0 == 1.0 {
            continue;
        }
        let size = approach(bar.0, 1.0, GROWTH, seconds);
        bar.0 = if size >= 0.99 { 1.0 } else { size };
        transform.scale = Vec2::splat(bar.0);
        visibility.set_if_neq(Visibility::Inherited);
    }
    let goal = round.facts().crab_health as f32 / FULL_HEALTH as f32;
    for (mut filling, mut node) in &mut fillings {
        if (filling.0 - goal).abs() > 1e-4 {
            filling.0 = approach(filling.0, goal, CHANGE, seconds);
            node.width = percent(100.0 * filling.0);
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, show.run_if(is_online));
}
