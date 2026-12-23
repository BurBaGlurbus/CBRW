//! This player's own figure in the main menu ("CosmeticsPlayer" of `level0`).
//!
//! It has the animator of the players in a game ("LobbyPlayer"), but nobody ever sets one of
//! its parameters, so it only stands there and breathes ("Idle2" of the state "Idle / Walk").
//! It neither blinks nor looks around nor walks: the scripts for that are only on the players
//! of a game. It wears what this player has chosen (`MenuPlayerCosmetics`, which is only there
//! so that `CosmeticsManager` finds the figure).

use super::{
    BACKSTAGE,
    models::{self, Models, Workshop},
    wardrobe::{Dyes, show_all},
    winner::Dancer,
};
use crate::{
    AppMode,
    lobby::inventory::ChoiceSystems,
    ui::{fade::Unfinished, shaders::Missing},
};
use bevy::prelude::*;
use fps_controller::{net::wardrobe::Wardrobe, settings::ManagedGraphicsCamera};

/// The figure can be drawn when nothing has been missing for so many frames, as for a new
/// scene (`ui::fade`).
const COMPLETE_FRAMES: u32 = 3;

/// Where this player's figure stands. What hangs there at first is a stand-in that the importer
/// of the menu has bent: the usual clothes in the first moment of the motion. The figure takes
/// its place as soon as it can be drawn.
#[derive(Component, Default)]
#[require(Transform, Visibility)]
pub struct MenuStage {
    is_taken: bool,
}

/// This figure is still behind the camera, where the graphics card gets to know it.
#[derive(Component, Default)]
struct Waiting {
    complete_frames: u32,
}

/// Everything that can be worn. It hangs behind the camera for a moment, so that nothing is
/// missing when it is chosen later.
#[derive(Component)]
struct Rail;

/// The figure looks like its stand-in unless the player has chosen something else. The curtain
/// waits for it then, but not for the importer, which takes a while at the very first start.
fn begin(
    mut workshop: ResMut<Workshop>,
    wardrobe: Res<Wardrobe>,
    mut unfinished: ResMut<Unfinished>,
) {
    unfinished.0 = models::are_imported() && !wardrobe.choice().is_empty();
    workshop.ask();
}

fn end(mut unfinished: ResMut<Unfinished>) {
    unfinished.0 = false;
}

fn hang_rail(models: &Models, commands: &mut Commands, camera: Entity) {
    let place = Transform::from_xyz(0.0, 0.0, BACKSTAGE);
    let rail = (Rail, place, Visibility::default(), ChildOf(camera));
    let rail = commands.spawn(rail).id();
    let puppet = models.build(&models.player, commands, rail);
    show_all(models, &puppet, commands);
}

fn call(
    mut commands: Commands,
    (workshop, wardrobe): (Res<Workshop>, Res<Wardrobe>),
    (mut unfinished, mut dyes): (ResMut<Unfinished>, ResMut<Dyes>),
    mut has_shown_all: Local<bool>,
    stages: Query<&MenuStage>,
    waiting: Query<(), With<Waiting>>,
    cameras: Query<Entity, With<ManagedGraphicsCamera>>,
) {
    let is_free = stages.iter().any(|stage| !stage.is_taken) && waiting.is_empty();
    let Some(camera) = cameras.iter().next().filter(|_| is_free) else {
        return;
    };
    let Some(models) = workshop.models() else {
        if !workshop.is_busy() {
            // The stand-in stays.
            unfinished.set_if_neq(Unfinished(false));
        }
        return;
    };
    let place = Transform::from_xyz(0.0, 0.0, BACKSTAGE);
    let figure = (Waiting::default(), place, Visibility::default());
    let figure = commands.spawn((figure, ChildOf(camera))).id();
    let outfit = wardrobe.worn();
    let dancer = Dancer::new(
        models,
        &mut commands,
        &mut dyes,
        figure,
        None,
        Some(&outfit),
    );
    commands.entity(figure).insert(dancer);
    if !*has_shown_all {
        hang_rail(models, &mut commands, camera);
        *has_shown_all = true;
    }
}

/// The figure steps onto the stage as soon as nothing of it is missing, and the stand-in goes.
fn enter(
    mut commands: Commands,
    missing: Res<Missing>,
    mut unfinished: ResMut<Unfinished>,
    mut stages: Query<(Entity, &mut MenuStage, Option<&Children>)>,
    mut newcomers: Query<(Entity, &mut Waiting, &mut Dancer, &mut Transform)>,
    rails: Query<Entity, With<Rail>>,
) {
    for (figure, mut waiting, mut dancer, mut place) in &mut newcomers {
        waiting.complete_frames = match missing.count() {
            0 => waiting.complete_frames + 1,
            _ => 0,
        };
        let mut free = stages.iter_mut().filter(|(_, stage, _)| !stage.is_taken);
        let Some((entity, mut stage, stand_in)) = free.next() else {
            continue;
        };
        if waiting.complete_frames < COMPLETE_FRAMES {
            continue;
        }
        for &part in stand_in.into_iter().flatten() {
            commands.entity(part).despawn();
        }
        for rail in &rails {
            commands.entity(rail).despawn();
        }
        *place = Transform::IDENTITY;
        dancer.begin_again();
        stage.is_taken = true;
        unfinished.0 = false;
        let mut figure = commands.entity(figure);
        figure.remove::<Waiting>().insert(ChildOf(entity));
    }
}

/// It puts on at once what the player has chosen.
fn dress(
    mut commands: Commands,
    workshop: Res<Workshop>,
    wardrobe: Res<Wardrobe>,
    mut dyes: ResMut<Dyes>,
    mut figures: Query<&mut Dancer>,
) {
    let Some(models) = workshop.models() else {
        return;
    };
    let outfit = wardrobe.worn();
    for mut figure in &mut figures {
        figure.change(&outfit, models, &mut commands, &mut dyes);
    }
}

pub fn install(app: &mut App) {
    let dress = dress.run_if(resource_changed::<Wardrobe>);
    app.add_systems(OnEnter(AppMode::Menu), begin.after(ChoiceSystems))
        .add_systems(OnExit(AppMode::Menu), end)
        .add_systems(
            Update,
            (dress, call, enter).chain().run_if(in_state(AppMode::Menu)),
        );
}

#[cfg(test)]
mod tests {
    use super::super::{
        human::Pose,
        models::{Figure, read_corners},
        moves::Clip,
        skeleton::Skeleton,
        winner,
    };
    use super::*;
    use crate::{
        light::LitMaterial,
        map::{shield::ShieldMaterial, water::WaterMaterial},
    };
    use bevy::{
        mesh::skinning::SkinnedMeshInverseBindposes, state::app::StatesPlugin,
        time::TimeUpdateStrategy,
    };
    use std::{fs, path::Path, time::Duration};

    /// The corners of the meshes that `import_menu.py` has bent.
    fn stand_in() -> Vec<Vec3> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/menu");
        let scene = fs::read(folder.join("scene.json")).unwrap();
        let scene: serde_json::Value = serde_json::from_slice(&scene).unwrap();
        let count = |list: &str| -> usize {
            let batches = scene[list].as_array().unwrap().iter();
            batches
                .map(|batch| batch["count"].as_u64().unwrap() as usize)
                .sum()
        };
        let bytes = fs::read(folder.join("vertices.bin")).unwrap();
        let corners: &[[u8; 32]] = bytes.as_chunks().0;
        assert_eq!(
            corners.len(),
            count("env_batches") + count("player_batches")
        );
        let corners = corners[count("env_batches")..].iter().map(|corner| {
            let numbers: &[[u8; 4]] = corner.as_chunks().0;
            Vec3::from_array([0, 1, 2].map(|axis| f32::from_le_bytes(numbers[axis])))
        });
        corners.collect()
    }

    fn first_moment(player: &Figure) -> Vec<Mat4> {
        let mut skeleton = Skeleton::new(player);
        let avatar = player.avatar.as_ref().unwrap();
        skeleton.stand(avatar, &player.motions[Clip::Idle as usize].at(0.0));
        let nodes = 0..player.nodes.len();
        nodes.map(|node| skeleton.whole(node).to_matrix()).collect()
    }

    /// Otherwise the picture would jump when one takes the place of the other.
    #[test]
    #[ignore = "reads the original's files"]
    fn the_stand_in_stands_like_the_figure() {
        let figure = read_corners(&["body", "sweater", "trousers", "hair"], first_moment);
        for corner in stand_in() {
            let nearest = figure.iter().map(|other| other.distance(corner));
            let nearest = nearest.fold(f32::MAX, f32::min);
            assert!(nearest < 1e-3, "{corner} is {nearest} m away");
        }
    }

    /// A picture of the motion.
    const FRAME: f32 = 1.0 / 30.0;

    /// The main menu without its scenery, and the entity on which the stand-in hangs.
    fn menu(wardrobe: Wardrobe) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), StatesPlugin))
            .init_state::<AppMode>()
            .init_asset::<Mesh>()
            .init_asset::<Image>()
            .init_asset::<SkinnedMeshInverseBindposes>()
            .init_asset::<LitMaterial>()
            .init_asset::<ShieldMaterial>()
            .init_asset::<WaterMaterial>()
            .init_resource::<Missing>()
            .init_resource::<Unfinished>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
                FRAME,
            )));
        models::install(&mut app);
        winner::install(&mut app);
        install(&mut app);
        app.insert_resource(wardrobe);
        app.world_mut().spawn(ManagedGraphicsCamera::default());
        let stage = app.world_mut().spawn(MenuStage::default()).id();
        app.world_mut().spawn((Mesh3d::default(), ChildOf(stage)));
        (app, stage)
    }

    fn models(app: &App) -> &Models {
        app.world().resource::<Workshop>().models().unwrap()
    }

    /// The entity of a node of the figure on the stage.
    fn joint(app: &App, figure: Entity, name: &str) -> Entity {
        let node = models(app).player.node(name).unwrap();
        app.world().get::<Dancer>(figure).unwrap().joints()[node]
    }

    fn number_of_meshes_on(app: &mut App, entity: Entity) -> usize {
        let world = app.world_mut();
        let mut meshes = world.query_filtered::<&ChildOf, With<Mesh3d>>();
        let on_it = meshes.iter(world).filter(|above| above.0 == entity);
        on_it.count()
    }

    /// Whether the figure stands as in this picture of the motion. Only a hat moves a few nodes.
    fn check_pose(app: &App, figure: Entity, frame: usize) {
        let player = &models(app).player;
        let mut poses = player.motions[Clip::Idle as usize].poses.iter().cycle();
        let mut skeleton = Skeleton::new(player);
        // The turns in the clip are not quite of the length 1.
        let pose = Pose::mix([(1.0, poses.nth(frame).unwrap().clone())]);
        skeleton.stand(player.avatar.as_ref().unwrap(), &pose);
        for (node, goal) in player.nodes.iter().zip(&skeleton.places) {
            if [HAT, "Crown2"].contains(&&*node.name) {
                continue;
            }
            let place = joint(app, figure, &node.name);
            let place = app.world().get::<Transform>(place).unwrap();
            let away = place.translation.distance(goal.translation);
            // The cosine of half of the angle between them.
            let alike = place.rotation.dot(goal.rotation).abs();
            let is_there = away < 1e-5 && alike > 1.0 - 1e-6;
            assert!(is_there, "{}: {away} m, {alike}", node.name);
        }
    }

    const HAT: &str = "HatRend  (1)";

    #[test]
    #[ignore = "reads the original's files"]
    fn the_figure_takes_the_stage_and_breathes() {
        let save = "<hat>7</hat><hatDefId>205</hatDefId>";
        let (mut app, stage) = menu(Wardrobe::read_save(save));
        app.world().resource::<Missing>().set(1);
        app.update();
        // The curtain waits, because the stand-in has no hat.
        assert_eq!(*app.world().resource::<Unfinished>(), Unfinished(true));
        while app.world().resource::<Workshop>().models().is_none() {
            std::thread::sleep(Duration::from_millis(50));
            app.update();
        }
        for _ in 0..5 {
            app.update();
        }
        // Something of the figure is still missing.
        assert_eq!(number_of_meshes_on(&mut app, stage), 1);

        app.world().resource::<Missing>().set(0);
        while *app.world().resource::<Unfinished>() == Unfinished(true) {
            app.update();
        }
        assert_eq!(number_of_meshes_on(&mut app, stage), 0);
        let on_stage = app.world().get::<Children>(stage).unwrap();
        let figure = on_stage[0];
        let last = models(&app).player.motions[Clip::Idle as usize].poses.len() - 1;
        for frame in 1..=last + 30 {
            if [1, 74, 147, last - 1].contains(&frame) {
                check_pose(&app, figure, frame);
            }
            // It begins again.
            if frame == last + 30 {
                check_pose(&app, figure, 30);
            }
            app.update();
        }

        let hat = joint(&app, figure, HAT);
        assert!(number_of_meshes_on(&mut app, hat) > 0);
        app.insert_resource(Wardrobe::default());
        app.update();
        assert_eq!(number_of_meshes_on(&mut app, hat), 0);
    }
}
