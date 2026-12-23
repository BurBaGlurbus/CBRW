//! Unity's particle systems and trails.
//!
//! An effect is an entity with one child for each of its systems. Every system lives in the
//! axes of its emitter, and its particles share one mesh that is made anew in every frame.
//! Where particles stay in the world when their emitter moves on, the effect stands at the
//! middle of the world and [`Cloud::move_to`] moves the emitter.

mod cloud;
pub mod data;
mod draw;
mod noise;

pub use cloud::Cloud;
pub use draw::square;

use crate::map::paint::{Coat, Cover, Surface};
use avian3d::prelude::{Gravity, SpatialQuery, SpatialQueryFilter};
use bevy::{
    asset::AssetEventSystems,
    camera::visibility::{NoFrustumCulling, VisibilitySystems},
    light::{NotShadowCaster, NotShadowReceiver},
    prelude::*,
};
use cloud::{Hit, end_at};
use data::{Effect, Trail};
use draw::Eye;
use fps_controller::{
    controller::{MAP_BIT, MovementEvents},
    settings::{ManagedGraphicsCamera, NoDynamicShadow},
};
use std::{collections::VecDeque, sync::Arc};

/// Lumens of a point light with Unity's intensity 1, as for the lights of maps.
const LUMENS: f32 = 180_000.0;
/// Seconds after which the renderer knows all materials.
const REHEARSAL: f32 = 2.0;

/// An effect that runs. It goes away when nothing of it is left.
#[derive(Component, Debug)]
#[require(Transform, Visibility)]
pub struct Show {
    left: Option<f32>,
}

/// Runs all systems and makes their pictures. Whoever moves an emitter does it before.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Flow;

/// What a mesh below a system shows of it.
#[derive(Component, Debug, Clone, Copy)]
enum Picture {
    Particles(Cover),
    Tails(Cover),
}

/// The light of a system.
#[derive(Component)]
struct Flash;

/// Something that nobody sees and that only shows the renderer a material. It goes away soon.
#[derive(Component, Debug)]
#[require(Transform, Visibility, NoFrustumCulling)]
pub struct Rehearsal {
    left: f32,
}

impl Default for Rehearsal {
    fn default() -> Self {
        Self { left: REHEARSAL }
    }
}

/// The line behind something that flies. It is no child of it, because it stays for a moment.
#[derive(Component, Debug)]
#[require(Transform, Visibility, NoFrustumCulling, NotShadowCaster)]
struct Band {
    trail: Arc<Trail>,
    cover: Cover,
    thing: Entity,
    /// Whether it runs out when the thing is gone, or ends with it.
    runs_out: bool,
    age: f32,
    /// Where the thing was at which age, the newest last.
    points: VecDeque<(f32, Vec3)>,
}

/// Brings effects into the world.
pub struct Stage<'a, 'w, 's> {
    pub commands: &'a mut Commands<'w, 's>,
    pub meshes: &'a Assets<Mesh>,
    /// All materials, in the order in which the effects number them.
    pub surfaces: &'a [Surface],
    /// What everything is made of instead of that.
    pub coat: Option<&'a Coat>,
}

impl Stage<'_, '_, '_> {
    /// Starts the particle systems of an effect below an entity.
    pub fn begin(&mut self, effect: &Effect, root: Entity) {
        self.commands.entity(root).insert(Show {
            left: effect.seconds,
        });
        for system in &effect.systems {
            let cloud = Cloud::new(system.clone());
            let cloud = (cloud, system.standing(), ChildOf(root));
            let cloud = self.commands.spawn(cloud).id();
            if let Some(look) = &system.look {
                let mut mesh = self.picture(cloud, look.material, Picture::Particles);
                if !look.casts_shadows {
                    mesh.insert(NotShadowCaster);
                }
                if !look.takes_shadows {
                    mesh.insert(NotShadowReceiver);
                }
            }
            if let Some(tail) = &system.trail {
                self.picture(cloud, tail.material, Picture::Tails)
                    .insert((NotShadowCaster, NotShadowReceiver));
            }
            if let Some(light) = &system.light {
                let [red, green, blue] = light.color;
                let light = PointLight {
                    color: Color::srgb(red, green, blue),
                    intensity: light.intensity * LUMENS,
                    ..default()
                };
                let hidden = (Visibility::Hidden, NoDynamicShadow);
                self.commands.spawn((Flash, light, hidden, ChildOf(cloud)));
            }
        }
    }

    fn picture(
        &mut self,
        cloud: Entity,
        material: usize,
        shows: fn(Cover) -> Picture,
    ) -> EntityCommands<'_> {
        let surface = &self.surfaces[material];
        let mut mesh = self.commands.spawn((
            shows(surface.cover),
            Mesh3d(self.meshes.reserve_handle()),
            Visibility::Hidden,
            NoFrustumCulling,
            ChildOf(cloud),
        ));
        self.coat.unwrap_or(&surface.coat).put_on(&mut mesh);
        mesh
    }

    /// Starts the lines behind a thing that is no child of anything.
    pub fn trail(&mut self, effect: &Effect, thing: Entity, place: Vec3, runs_out: bool) {
        for trail in &effect.trails {
            let surface = &self.surfaces[trail.material];
            let mut band = self.commands.spawn((
                Band {
                    trail: trail.clone(),
                    cover: surface.cover,
                    thing,
                    runs_out,
                    age: 0.0,
                    points: VecDeque::from([(0.0, place)]),
                },
                Transform::from_translation(place),
                Mesh3d(self.meshes.reserve_handle()),
            ));
            surface.coat.put_on(&mut band);
        }
    }
}

/// The renderer builds a shader when something needs it for the first time, and leaves that out
/// until it is done. A flash would be over by then, so all materials are shown before.
pub fn rehearse<'a>(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    surfaces: impl Iterator<Item = &'a Surface>,
) {
    for surface in surfaces {
        let mesh = Mesh3d(meshes.add(draw::nothing(surface.cover)));
        let mut mesh = commands.spawn((Rehearsal::default(), mesh, NotShadowCaster));
        surface.coat.put_on(&mut mesh);
    }
}

fn end_rehearsals(
    mut commands: Commands,
    time: Res<Time>,
    mut rehearsals: Query<(Entity, &mut Rehearsal)>,
) {
    for (entity, mut rehearsal) in &mut rehearsals {
        rehearsal.left -= time.delta_secs();
        if rehearsal.left <= 0.0 {
            commands.entity(entity).try_despawn();
        }
    }
}

/// Lines go with their things.
fn follow(
    mut commands: Commands,
    time: Res<Time>,
    mut bands: Query<(Entity, &mut Band, &mut Transform)>,
    things: Query<&Transform, Without<Band>>,
) {
    for (entity, mut band, mut transform) in &mut bands {
        band.age += time.delta_secs();
        let (age, seconds) = (band.age, band.trail.seconds);
        if let Ok(thing) = things.get(band.thing) {
            transform.translation = thing.translation;
            let last = band.points.back();
            let step = band.trail.step;
            if last.is_none_or(|(_, last)| last.distance(thing.translation) >= step) {
                band.points.push_back((age, thing.translation));
            }
        } else if !band.runs_out || band.points.back().is_none_or(|(at, _)| age - at > seconds) {
            commands.entity(entity).despawn();
            continue;
        }
        // One point too old is still needed for the end of the line.
        while band.points.get(1).is_some_and(|(at, _)| age - at > seconds) {
            band.points.pop_front();
        }
    }
}

fn run(
    time: Res<Time>,
    gravity: Res<Gravity>,
    space: SpatialQuery,
    mut clouds: Query<(&mut Cloud, &GlobalTransform)>,
) {
    let filter = SpatialQueryFilter::from_mask(MAP_BIT);
    for (mut cloud, emitter) in &mut clouds {
        let (scale, turn, _) = emitter.to_scale_rotation_translation();
        let obstacles = |from: Vec3, way: Vec3, radius: f32| -> Option<Hit> {
            let from = emitter.transform_point(from);
            let way = emitter.affine().transform_vector3(way);
            let (direction, length) = Dir3::new_and_length(way).ok()?;
            let radius = radius * scale.max_element();
            let hit = space.cast_ray(from, direction, length + radius, true, &filter)?;
            // The middle stops where the edge touches the surface.
            let slope = -direction.dot(hit.normal);
            let free = hit.distance - radius / slope.max(0.1);
            (slope > 0.0 && free < length)
                .then(|| ((free / length).max(0.0), turn.inverse() * hit.normal))
        };
        cloud.run(
            time.delta_secs(),
            gravity_at(emitter, gravity.0),
            &obstacles,
        );
    }
}

/// Gravity in the space of an emitter, where its particles live. A large emitter makes the way of
/// its particles larger and the pull smaller by as much, so everything falls as fast as elsewhere.
/// `InitialModule::Update` (`UnityPlayer.dll` `0x2051D0`) takes the matrix from the world to the
/// emitter for that. That it has the scale in it was read in the player of Unity 2022.3
/// (`UpdateLocalToWorldMatrixAndScales` `0xD78B50`).
fn gravity_at(emitter: &GlobalTransform, gravity: Vec3) -> Vec3 {
    let into_emitter = emitter.affine().inverse();
    match into_emitter.is_finite() {
        true => into_emitter.transform_vector3(gravity),
        false => Vec3::ZERO,
    }
}

fn draw(
    eyes: Query<(&Camera, &GlobalTransform, &Projection), With<ManagedGraphicsCamera>>,
    clouds: Query<(&Cloud, &GlobalTransform)>,
    mut pictures: Query<(&Picture, &Mesh3d, &ChildOf, &mut Visibility), Without<Band>>,
    mut bands: Query<(&Band, &GlobalTransform, &Mesh3d, &mut Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Some((_, place, projection)) = eyes.iter().find(|(camera, ..)| camera.is_active) else {
        return;
    };
    let eye = Eye {
        place: place.translation(),
        turn: place.rotation(),
        reach: match projection {
            Projection::Perspective(perspective) => (perspective.fov / 2.0).tan(),
            _ => 1.0,
        },
    };
    let mut show = |handle: &Mesh3d, mesh: Option<Mesh>, visibility: &mut Mut<Visibility>| {
        let is_seen = mesh.is_some();
        if let Some(mesh) = mesh {
            // It can only fail for a handle whose asset is gone.
            let _ = meshes.insert(&handle.0, mesh);
        }
        visibility.set_if_neq(if is_seen {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    };
    for (picture, handle, of, mut visibility) in &mut pictures {
        let Ok((cloud, emitter)) = clouds.get(of.parent()) else {
            continue;
        };
        let mesh = match *picture {
            Picture::Particles(cover) => draw::particles(cloud, emitter, &eye, cover),
            Picture::Tails(cover) => draw::tails(cloud, emitter, &eye, cover),
        };
        show(handle, mesh, &mut visibility);
    }
    for (band, place, handle, mut visibility) in &mut bands {
        let place = place.translation();
        // It hangs on the thing, or on the place where that was last.
        let points = band.points.iter().map(|&(at, point)| (at, point - place));
        let line = end_at(band.age - band.trail.seconds, Vec3::ZERO, points);
        let mesh = draw::line(
            &line,
            eye.place - place,
            |share| band.trail.width.at(share, 0.0),
            |share| band.trail.color.at(share),
            band.cover,
        );
        show(handle, mesh, &mut visibility);
    }
}

fn shine(
    clouds: Query<(&Cloud, &GlobalTransform)>,
    mut lights: Query<(&ChildOf, &mut PointLight, &mut Transform, &mut Visibility), With<Flash>>,
) {
    for (of, mut light, mut transform, mut visibility) in &mut lights {
        let Ok((cloud, emitter)) = clouds.get(of.parent()) else {
            continue;
        };
        let system = &*cloud.system;
        let mut particles = cloud.particles.iter();
        let shining = particles.find(|particle| particle.shines(system));
        visibility.set_if_neq(match shining {
            Some(_) => Visibility::Inherited,
            None => Visibility::Hidden,
        });
        if let Some((particle, glow)) = shining.zip(system.light) {
            let size = particle.size_now(system) * emitter.scale();
            light.range = glow.range * size.max_element();
            transform.translation = particle.place;
        }
    }
}

fn finish(
    mut commands: Commands,
    time: Res<Time>,
    mut shows: Query<(Entity, &mut Show, &Children)>,
    clouds: Query<&Cloud>,
) {
    for (entity, mut show, children) in &mut shows {
        if let Some(left) = &mut show.left {
            *left -= time.delta_secs();
        }
        let is_late = show.left.is_some_and(|left| left <= 0.0);
        let mut clouds = clouds.iter_many(children).flatten();
        if is_late || clouds.all(|cloud| cloud.is_over()) {
            commands.entity(entity).try_despawn();
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, end_rehearsals)
        .add_systems(
            PostUpdate,
            (
                follow
                    .after(MovementEvents)
                    .before(TransformSystems::Propagate),
                (run, draw, shine)
                    .chain()
                    .in_set(Flow)
                    .after(TransformSystems::Propagate)
                    .before(VisibilitySystems::VisibilityPropagate)
                    .before(AssetEventSystems),
            ),
        )
        // In the same frame Bevy still adds a component to each light that has moved, and stops
        // the game if the light is gone by then (`update_point_light_bounding_spheres`).
        .add_systems(Last, finish);
}

#[cfg(test)]
mod tests {
    use super::{
        data::{Gradient, Value, tests::plain},
        *,
    };
    use std::time::Duration;

    fn app() -> App {
        let mut app = App::new();
        app.insert_resource(Time::<()>::default())
            .add_systems(Update, (follow, finish));
        app
    }

    fn step(app: &mut App, seconds: f32) {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(seconds));
        app.update();
    }

    #[test]
    fn an_effect_goes_when_its_time_is_over_or_nothing_is_left() {
        let mut app = app();
        let mut spawn = |left: Option<f32>, loops: bool| {
            let mut system = plain();
            system.loops = loops;
            let show = app.world_mut().spawn(Show { left }).id();
            let mut cloud = Cloud::new(Arc::new(system));
            cloud.run(1.5, Vec3::ZERO, &|_, _, _| None);
            app.world_mut().spawn((cloud, ChildOf(show)));
            show
        };
        let [timed, endless] = [spawn(Some(1.0), true), spawn(None, true)];
        let ending = spawn(None, false);
        step(&mut app, 0.5);
        let is_there = |app: &App, entity| app.world().get_entity(entity).is_ok();
        assert!(
            [timed, endless, ending]
                .iter()
                .all(|&show| is_there(&app, show))
        );
        let mut clouds = app.world_mut().query::<&mut Cloud>();
        for mut cloud in clouds.iter_mut(app.world_mut()) {
            cloud.particles.clear();
        }
        step(&mut app, 0.6);
        assert!(!is_there(&app, timed) && is_there(&app, endless) && !is_there(&app, ending));
    }

    /// The dust of a crab that lands comes from an emitter of five times the size.
    #[test]
    fn particles_of_a_large_emitter_fall_as_fast_as_others() {
        for scale in [1.0, 5.0] {
            let emitter = Transform::from_xyz(1.0, 2.0, 3.0)
                .with_rotation(Quat::from_rotation_x(1.0))
                .with_scale(Vec3::splat(scale));
            let emitter = GlobalTransform::from(emitter);
            let mut system = plain();
            system.gravity = Value::always(3.0);
            let mut cloud = Cloud::new(Arc::new(system));
            let gravity = gravity_at(&emitter, Vec3::NEG_Y * 9.81);
            for _ in 0..100 {
                cloud.run(0.01, gravity, &|_, _, _| None);
            }
            let place = emitter.transform_point(cloud.particles[0].place);
            // 3 · 9.81 / 2 metres in the first second.
            let expected = Vec3::new(1.0, 2.0 - 14.715, 3.0);
            assert!(place.distance(expected) < 0.2, "{scale}: {place}");
        }
        let nothing = GlobalTransform::from_scale(Vec3::ZERO);
        assert_eq!(gravity_at(&nothing, Vec3::NEG_Y), Vec3::ZERO);
    }

    #[test]
    fn a_line_runs_out_behind_a_thing_or_ends_with_it() {
        let mut app = app();
        let thing = app.world_mut().spawn(Transform::default()).id();
        let bands = [true, false].map(|runs_out| {
            let band = Band {
                trail: Arc::new(Trail {
                    seconds: 0.2,
                    step: 0.1,
                    width: Value::always(1.0),
                    color: Gradient::plain(Vec4::ONE),
                    material: 0,
                }),
                cover: Cover::Blend,
                thing,
                runs_out,
                age: 0.0,
                points: VecDeque::new(),
            };
            app.world_mut().spawn(band).id()
        });
        for number in 0..100 {
            let mut transform = app.world_mut().get_mut::<Transform>(thing).unwrap();
            transform.translation.x = number as f32 * 0.11;
            step(&mut app, 0.01);
        }
        let band = app.world().get::<Band>(bands[0]).unwrap();
        assert!((20..=22).contains(&band.points.len()), "{band:?}");
        let place = app.world().get::<Transform>(bands[0]).unwrap().translation;
        assert!((place.x - 10.89).abs() < 1e-3);

        app.world_mut().despawn(thing);
        step(&mut app, 0.1);
        let is_there = |app: &App, entity| app.world().get_entity(entity).is_ok();
        assert!(is_there(&app, bands[0]) && !is_there(&app, bands[1]));
        step(&mut app, 0.15);
        assert!(!is_there(&app, bands[0]));
    }
}
