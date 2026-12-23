//! The screen above the doors (`ReadyDisplay` and `WaitingCountdown`): a countdown, and a box
//! with the name of every player, green for those who pressed the ready button.

use super::DormEntity;
use crate::{
    light::{LitMaterial, lit},
    lobby::art::Art,
    ui::{
        caption::{Caption, Face, Side},
        writing::Writing,
    },
};
use bevy::{
    light::{NotShadowCaster, NotShadowReceiver},
    prelude::*,
};

/// Metres per unit of its canvas.
const UNIT: f32 = 0.20089;
/// The boxes are 19 by 5 units large and 1 unit apart. There are up to five in a row.
const BOX: Vec2 = Vec2::new(19.0 * UNIT, 5.0 * UNIT);
const STEP: Vec2 = Vec2::new(20.0 * UNIT, 6.0 * UNIT);
const COLUMNS: usize = 5;
/// The middle of all boxes, and the countdown, both a little in front of the screen.
const BOXES: Vec3 = Vec3::new(0.0, 5.0, -30.28);
/// It stands in the middle of the upper 4.53 units of the canvas and of 3.26 more, which are its lower
/// margin.
const COUNTDOWN: Vec3 = Vec3::new(0.0, 5.5 + (34.0 - (4.53 + 3.26) / 2.0) * UNIT, -30.28);
const COUNTDOWN_SIZE: f32 = 6.0 * UNIT;
/// The black sheet that all of it lies on (the `RawImage` of the canvas). It covers the screen
/// itself, whose right side is a little farther away than its left one.
const SHEET: Vec2 = Vec2::new(117.0 * UNIT, 68.0 * UNIT);
const SHEET_PLACE: Vec3 = Vec3::new(0.0, 5.5, -30.2916);
const SHEET_TURN: f32 = 0.0009;
const READY: Color = Color::srgb(0.322, 1.0, 0.0);
const NOT_READY: Color = Color::srgb(1.0, 0.488, 0.429);
/// What the countdown says while nothing is counted.
pub const NO_COUNTDOWN: &str = "...";

/// What the screen shows.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct Board {
    pub countdown: String,
    /// The names of the players and whether they are ready.
    pub players: Vec<(String, bool)>,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            countdown: NO_COUNTDOWN.into(),
            players: Vec::new(),
        }
    }
}

impl Board {
    /// Without a lobby the only player has no name, so the box says what it means.
    pub fn alone(is_ready: bool) -> Self {
        let word = if is_ready { "READY" } else { "UNREADY" };
        Self {
            players: vec![(word.into(), is_ready)],
            ..default()
        }
    }
}

#[derive(Resource)]
pub(super) struct Looks {
    sheet: Handle<Mesh>,
    ready: Handle<LitMaterial>,
    not_ready: Handle<LitMaterial>,
}

#[derive(Component)]
pub(super) struct Countdown;

/// The box of one player: its place in the list, and the entity with the name.
#[derive(Component)]
pub(super) struct PlayerBox {
    number: usize,
    name: Entity,
}

/// Where a box is (`GridLayoutGroup` in the middle of the screen): the rows are filled from the
/// top left, and the last one is not centred.
fn place(number: usize, count: usize) -> Vec3 {
    let columns = count.clamp(1, COLUMNS);
    let rows = count.div_ceil(COLUMNS);
    let column = (number % COLUMNS) as f32 - 0.5 * (columns - 1) as f32;
    let row = (number / COLUMNS) as f32 - 0.5 * (rows - 1) as f32;
    BOXES + Vec3::new(column * STEP.x, -row * STEP.y, 0.0)
}

fn name(text: &str) -> Caption {
    Caption::new(text, 18.0 * UNIT, Color::BLACK)
        .side(Side::Middle)
        .within(17.0 * UNIT, 5.0 * UNIT, 2.0 * UNIT)
}

pub(super) fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<LitMaterial>>,
    art: Option<ResMut<Art>>,
) {
    // The countdown has thin letters, which come with the pictures of the lobby.
    if let Some(mut art) = art {
        art.ask_for_pictures();
    }
    let mut paint = |color| {
        materials.add(lit(StandardMaterial {
            base_color: color,
            unlit: true,
            ..default()
        }))
    };
    commands.insert_resource(Looks {
        sheet: meshes.add(Rectangle::from_size(BOX)),
        ready: paint(READY),
        not_ready: paint(NOT_READY),
    });
    commands.spawn((
        DormEntity,
        Mesh3d(meshes.add(Rectangle::from_size(SHEET))),
        MeshMaterial3d(paint(Color::BLACK)),
        NotShadowCaster,
        NotShadowReceiver,
        Transform::from_translation(SHEET_PLACE).with_rotation(Quat::from_rotation_y(SHEET_TURN)),
    ));
    let countdown = Caption::new(NO_COUNTDOWN, COUNTDOWN_SIZE, Color::WHITE).face(Face::Light);
    commands.spawn((
        DormEntity,
        Countdown,
        Writing::new(countdown),
        Transform::from_translation(COUNTDOWN),
    ));
}

/// Shows what has changed.
pub(super) fn show(
    mut commands: Commands,
    board: Res<Board>,
    looks: Res<Looks>,
    mut countdown: Single<&mut Writing, With<Countdown>>,
    mut boxes: Query<(
        Entity,
        &PlayerBox,
        &mut Transform,
        &mut MeshMaterial3d<LitMaterial>,
    )>,
    mut names: Query<&mut Writing, Without<Countdown>>,
) {
    Writing::set(&mut countdown, &board.countdown, Color::WHITE);
    let count = board.players.len();
    let look = |is_ready| match is_ready {
        true => looks.ready.clone(),
        false => looks.not_ready.clone(),
    };
    for (entity, player, mut transform, mut material) in &mut boxes {
        let Some((text, is_ready)) = board.players.get(player.number) else {
            commands.entity(entity).despawn();
            continue;
        };
        transform.translation = place(player.number, count);
        material.0 = look(*is_ready);
        if let Ok(mut name) = names.get_mut(player.name) {
            Writing::set(&mut name, text, Color::BLACK);
        }
    }
    let known = boxes.iter().count();
    for (number, (text, is_ready)) in board.players.iter().enumerate().skip(known) {
        let name = (
            Writing::new(name(text)),
            Transform::from_xyz(0.0, 0.0, 0.005),
        );
        let name = commands.spawn(name).id();
        commands
            .spawn((
                DormEntity,
                PlayerBox { number, name },
                Mesh3d(looks.sheet.clone()),
                MeshMaterial3d(look(*is_ready)),
                NotShadowCaster,
                NotShadowReceiver,
                Transform::from_translation(place(number, count)),
            ))
            .add_child(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_boxes_stand_in_rows_of_five() {
        let is_at = |number, count, column: f32, row: f32| {
            let there = BOXES + Vec3::new(column * STEP.x, -row * STEP.y, 0.0);
            place(number, count).distance(there) < 1e-4
        };
        assert!(is_at(0, 1, 0.0, 0.0));
        assert!(is_at(0, 2, -0.5, 0.0) && is_at(1, 2, 0.5, 0.0));
        // The sixth one begins a new row below the first one.
        assert!(is_at(0, 6, -2.0, -0.5) && is_at(5, 6, -2.0, 0.5));
        // Forty players fill eight rows, and there are 62 units below the countdown.
        let height = place(0, 40).y - place(39, 40).y + BOX.y;
        assert!(height < 62.0 * UNIT);
    }

    #[test]
    fn the_black_sheet_covers_the_screen_and_no_box() {
        // Two corners of the screen's glass, as the importer writes them.
        for corner in [
            Vec3::new(-11.74, -1.28, -30.29),
            Vec3::new(11.74, 12.28, -30.31),
        ] {
            let way = corner - SHEET_PLACE;
            let sheet = SHEET_PLACE.z + (Quat::from_rotation_y(SHEET_TURN) * Vec3::X * way.x).z;
            assert!(corner.z < sheet && sheet < BOXES.z, "{sheet}");
            assert!(way.x.abs() < SHEET.x / 2.0 && way.y.abs() < SHEET.y / 2.0);
        }
    }
}
