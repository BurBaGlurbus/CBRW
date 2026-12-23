//! What the player sees of a map before the round: its picture while it is loaded (`level1`),
//! and the flight over it until the countdown is nearly over (`IntroUI`). Both have the name
//! of the map and the rules of the mode at their left side.

use super::{
    art::{Art, map_picture},
    journey::{Journey, Travel},
    kit::{BLUE, Presses, RED, black, button, centered, column, covering, rgb, sized, spawn_shade},
    waiting::waiting_mark,
};
use crate::{
    AppMode,
    ui::{
        caption::{Caption, Face, Side},
        menu::unit,
    },
};
use bevy::{camera::CompositingSpace, ecs::hierarchy::ChildSpawnerCommands, prelude::*};
use fps_controller::{
    net::tables::{net_map, net_mode},
    online::{Online, view::View},
};

const LAYER: i32 = 20;
/// Letters of the description.
const TEXT_WIDTH: f32 = 370.0;

const LINE: Color = rgb(0x3BC0FF);
const WAITING: Color = rgb(0x79F6FF);

/// `ZoomThumbnail.Update` `0x1090880`: the picture of the map comes closer to this size, by this
/// share of the rest in each second.
const LARGEST: f32 = 1.2;
const ZOOM: f32 = 0.12;

/// The loading screen, for this map and this mode.
#[derive(Component)]
struct LoadingScreen {
    map: i32,
    mode: i32,
}

/// The picture of the map behind everything.
#[derive(Component)]
struct Backdrop;

#[derive(Component)]
struct ProgressText;

#[derive(Component)]
struct ProgressBar;

#[derive(Component)]
struct Introduction;

#[derive(Component, Debug, Clone, Copy)]
enum Action {
    Leave,
    Continue,
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        DespawnOnExit(AppMode::Loading),
        Camera2d,
        Camera {
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        // The interface puts written colours into the picture (`crate::ui::canvas`). Cameras of the
        // world see to that themselves.
        CompositingSpace::Srgb,
        Msaa::Off,
    ));
}

/// The dark edges of the picture.
fn spawn_shades(root: &mut ChildSpawnerCommands) {
    spawn_shade(root, "long_fade_left", 0.769);
    spawn_shade(root, "vignette", 0.149);
}

/// The column with the names and the rules. `fill` adds what stands below them.
fn spawn_description(
    root: &mut ChildSpawnerCommands,
    art: &Art,
    [map, mode]: [i32; 2],
    fill: impl FnOnce(&mut ChildSpawnerCommands),
) {
    let place = Node {
        position_type: PositionType::Absolute,
        left: unit(50.0),
        top: unit(50.0),
        padding: UiRect::all(unit(40.0)),
        ..column(450.0, 980.0, 0.0)
    };
    let map_name = net_map(map).map_or("", |map| map.name);
    let text = art.mode(mode);
    let mode_name = match text {
        Some(text) => &text.name,
        None => net_mode(mode).map_or("", |mode| mode.name),
    };
    root.spawn((place, BackgroundColor(black(0.502))))
        .with_children(|place| {
            let name = Caption::new(map_name, 40.0, Color::WHITE).shadowed();
            place.spawn((
                sized(TEXT_WIDTH, 48.0),
                children![name.fitting(TEXT_WIDTH, 18.0)],
            ));
            let name = Caption::new(mode_name, 24.0, Color::WHITE).face(Face::Regular);
            place.spawn((
                sized(TEXT_WIDTH, 42.0),
                children![name.fitting(TEXT_WIDTH, 15.0)],
            ));
            place.spawn((sized(TEXT_WIDTH, 3.0), BackgroundColor(LINE)));
            let rules = text.map_or("", |text| &text.description);
            place.spawn((
                Node {
                    flex_grow: 1.0,
                    padding: UiRect::top(unit(20.0)),
                    ..default()
                },
                children![
                    Caption::new(rules, 22.0, Color::WHITE)
                        .face(Face::Regular)
                        .wrapped(TEXT_WIDTH)
                ],
            ));
            fill(place);
        });
}

fn show_loading(
    mut commands: Commands,
    journey: Res<Journey>,
    art: Res<Art>,
    mut images: ResMut<Assets<Image>>,
    screens: Query<(Entity, &LoadingScreen)>,
) {
    let Some(trip) = journey.trip() else { return };
    let same = |screen: &LoadingScreen| screen.map == trip.map && screen.mode == trip.mode;
    if !art.is_changed() && screens.iter().any(|(_, screen)| same(screen)) {
        return;
    }
    for (entity, _) in &screens {
        commands.entity(entity).despawn();
    }
    let mut root = commands.spawn((
        DespawnOnExit(AppMode::Loading),
        LoadingScreen {
            map: trip.map,
            mode: trip.mode,
        },
        super::kit::NeedsPointer,
        GlobalZIndex(LAYER),
        covering(),
        BackgroundColor(rgb(0x14141C)),
    ));
    root.with_children(|root| {
        if let Some(picture) = map_picture(trip.map) {
            let picture = ImageNode {
                image: images.add(picture),
                image_mode: NodeImageMode::Stretch,
                ..default()
            };
            root.spawn((Backdrop, picture, covering()));
        }
        spawn_shades(root);
        spawn_description(root, &art, [trip.map, trip.mode], |place| {
            place.spawn((
                centered(TEXT_WIDTH, 200.0),
                children![waiting_mark(100.0, WAITING)],
            ));
            let text = Caption::new(trip.text(), 36.0, Color::WHITE);
            let text = text.side(Side::Middle).shadowed().fitting(TEXT_WIDTH, 20.0);
            place.spawn((
                Node {
                    align_items: AlignItems::FlexEnd,
                    ..centered(TEXT_WIDTH, 100.0)
                },
                children![(ProgressText, text)],
            ));
        });
        root.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(0),
                bottom: px(0),
                width: percent(100),
                height: unit(20.0),
                ..default()
            },
            BackgroundColor(black(0.502)),
            children![(
                ProgressBar,
                Node {
                    width: percent(0),
                    height: percent(100),
                    ..default()
                },
                BackgroundColor(Color::WHITE),
            )],
        ));
        root.spawn((
            Node {
                position_type: PositionType::Absolute,
                right: unit(20.0),
                top: unit(20.0),
                ..default()
            },
            children![button(Action::Leave, "Leave", [95.0, 40.0], 34.0, RED)],
        ));
    });
}

fn show_progress(
    journey: Res<Journey>,
    mut texts: Query<&mut Caption, With<ProgressText>>,
    mut bars: Query<&mut Node, With<ProgressBar>>,
) {
    let Some(trip) = journey.trip() else { return };
    for mut text in &mut texts {
        Caption::set(&mut text, &trip.text(), Color::WHITE);
    }
    let width = percent(100.0 * trip.share());
    for mut bar in &mut bars {
        if bar.width != width {
            bar.width = width;
        }
    }
}

fn zoom(time: Res<Time>, mut backdrops: Query<&mut UiTransform, With<Backdrop>>) {
    for mut backdrop in &mut backdrops {
        let share = (ZOOM * time.delta_secs()).min(1.0);
        backdrop.scale = backdrop.scale.lerp(Vec2::splat(LARGEST), share);
    }
}

/// `IntroUI.Start` `0x128F160`. The flight itself is part of `online::view`.
fn show_introduction(
    mut commands: Commands,
    view: Res<View>,
    online: Option<Res<Online>>,
    art: Res<Art>,
    shown_now: Query<Entity, With<Introduction>>,
) {
    let session = online.as_ref().map(|online| online.client().session());
    let map = session.and_then(|session| session.map());
    let is_wanted = matches!(*view, View::Overview { .. });
    let (true, Some((map, mode))) = (is_wanted, map) else {
        for entity in &shown_now {
            commands.entity(entity).despawn();
        }
        return;
    };
    if !shown_now.is_empty() {
        return;
    }
    commands
        .spawn((
            Introduction,
            super::kit::NeedsPointer,
            GlobalZIndex(LAYER),
            covering(),
        ))
        .with_children(|root| {
            spawn_shades(root);
            spawn_description(root, &art, [map, mode], |place| {
                place.spawn((
                    Node {
                        margin: UiRect::bottom(unit(360.0)),
                        ..sized(TEXT_WIDTH, 50.0)
                    },
                    children![button(
                        Action::Continue,
                        "Continue",
                        [142.5, 36.2],
                        25.75,
                        BLUE
                    )],
                ));
            });
        });
}

fn act(mut presses: Presses<Action>, mut wishes: MessageWriter<Travel>, mut view: ResMut<View>) {
    for action in presses.read() {
        match action {
            Action::Leave => {
                wishes.write(Travel::Leave);
            }
            Action::Continue => view.skip_overview(),
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(OnEnter(AppMode::Loading), spawn_camera)
        .add_systems(
            Update,
            (
                (show_loading, show_progress, zoom)
                    .chain()
                    .run_if(in_state(AppMode::Loading)),
                show_introduction,
                act,
            ),
        );
}
