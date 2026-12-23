//! What the effects of the original consist of, as `importers/unity_particles.py` writes it.
//! Everything is in Bevy's axes and seen from the object that emits.
//!
//! Most particles move with this object. Those of a system with a [`System::stretch`] stay where
//! they are in the world.

use crate::effect::curve::{Key, value_at};
use bevy::prelude::*;
use serde::Deserialize;
use std::{array, io, sync::Arc};

/// A number that can change with the time. With two curves it is a different one between them
/// for every particle.
#[derive(Deserialize, Debug, Clone)]
#[serde(transparent)]
pub struct Value(Vec<Vec<Key>>);

impl Value {
    /// `chance` is the share of the second curve.
    pub fn at(&self, time: f32, chance: f32) -> f32 {
        let mut curves = self.0.iter().map(|curve| value_at(curve, time));
        let first = curves.next().unwrap_or(0.0);
        curves
            .next()
            .map_or(first, |second| first.lerp(second, chance))
    }

    /// The largest number of its keys.
    pub fn most(&self) -> f32 {
        let keys = self.0.iter().flatten();
        keys.map(|&(_, number, _)| number).fold(0.0, f32::max)
    }

    #[cfg(test)]
    pub fn always(number: f32) -> Self {
        Self(vec![vec![(0.0, number, 0.0)]])
    }
}

/// Colours and opacities between 0 and 1, as they are written (not as light).
#[derive(Deserialize, Debug, Clone)]
pub struct Gradient {
    /// Time, red, green and blue.
    colors: Vec<[f32; 4]>,
    /// Time and opacity.
    alphas: Vec<[f32; 2]>,
}

/// The stops of a gradient start with their time.
fn between<const N: usize>(stops: &[[f32; N]], time: f32) -> [f32; N] {
    for pair in stops.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        if time <= to[0] {
            let share = ((time - from[0]) / (to[0] - from[0]).max(1e-6)).clamp(0.0, 1.0);
            return array::from_fn(|part| from[part].lerp(to[part], share));
        }
    }
    stops.last().copied().unwrap_or([1.0; N])
}

impl Gradient {
    pub fn at(&self, time: f32) -> Vec4 {
        let [_, red, green, blue] = between(&self.colors, time);
        let [_, alpha] = between(&self.alphas, time);
        Vec4::new(red, green, blue, alpha)
    }

    #[cfg(test)]
    pub fn plain(color: Vec4) -> Self {
        Self {
            colors: vec![[0.0, color.x, color.y, color.z]],
            alphas: vec![[0.0, color.w]],
        }
    }
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Outline {
    Ball,
    /// Its tip is behind the disc from which the particles come.
    Cone,
    Box,
    /// The corners of a mesh.
    Points,
    Circle,
}

/// Where particles come from (`ShapeModule`). They fly away along -z of a cone or a box, and
/// outwards of all others.
#[derive(Deserialize, Debug, Clone)]
pub struct Shape {
    pub kind: Outline,
    /// Of a cone, in degrees.
    pub angle: f32,
    pub radius: f32,
    /// The share of the radius, from outside, where particles start.
    pub thickness: f32,
    pub place: Vec3,
    pub turn: Quat,
    pub scale: Vec3,
    /// How much of the direction is up to chance.
    pub scatter: f32,
    /// Whether the particles look where they fly to.
    pub aligns: bool,
    /// The first number of the points in the files, and how many points there are.
    points: Option<[usize; 2]>,
    /// The points with their normals.
    #[serde(skip)]
    pub corners: Vec<[Vec3; 2]>,
}

/// To whose axes a particle keeps.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Alignment {
    View,
    World,
    Carrier,
    /// To those of somebody at the place of the eye who looks at it.
    Facing,
}

/// Where a mesh is in the files.
#[derive(Deserialize, Debug, Clone, Copy)]
struct MeshPlace {
    vertices: [usize; 2],
    corners: [usize; 2],
}

/// Position, normal and place in the texture of every vertex, and the corners of the triangles.
#[derive(Debug, Clone)]
pub struct Body {
    pub vertices: Vec<[f32; 8]>,
    pub corners: Vec<u32>,
}

/// What a particle looks like (`ParticleSystemRenderer`).
#[derive(Deserialize, Debug, Clone)]
pub struct Look {
    mesh: Option<MeshPlace>,
    pub material: usize,
    pub alignment: Alignment,
    pub casts_shadows: bool,
    pub takes_shadows: bool,
    /// Without one it is a picture of one metre.
    #[serde(skip)]
    pub body: Option<Body>,
}

/// Slows down whatever is faster (`ClampVelocityModule`).
#[derive(Deserialize, Debug, Clone)]
pub struct Limit {
    pub speed: Value,
    pub dampen: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Noise {
    pub strength: Value,
    pub frequency: f32,
    pub scroll: Value,
}

/// What is left of the speed after a hit (`CollisionModule`).
#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Collision {
    pub dampen: f32,
    pub bounce: f32,
    /// How close it comes, as a share of its own radius (`radiusScale`).
    pub radius: f32,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Glow {
    /// So many of the particles shine.
    pub share: f32,
    pub color: [f32; 3],
    pub intensity: f32,
    /// Of a particle of one metre.
    pub range: f32,
}

/// The line that a particle leaves behind.
#[derive(Deserialize, Debug, Clone)]
pub struct Tail {
    /// How long it stays, as a share of the life of its particle.
    pub share: Value,
    /// Points are not closer than this.
    pub step: f32,
    /// From the particle to the end, for a particle of one metre.
    pub width: Value,
    pub material: usize,
}

/// One `ParticleSystem`.
#[derive(Deserialize, Debug, Clone)]
pub struct System {
    pub(super) place: Vec3,
    pub(super) facing: Quat,
    pub(super) scale: f32,
    /// The size of the object if its particles stay in the world when it moves on
    /// (`simulationSpace`). See [`System::source`].
    #[serde(default)]
    pub(super) stretch: Option<Vec3>,
    pub seconds: f32,
    pub loops: bool,
    /// It starts as if it had always run (`prewarm`).
    pub has_past: bool,
    pub delay: f32,
    /// Its time goes by so many times as fast.
    pub speed: f32,
    /// There are never more particles.
    pub most: usize,
    /// New particles per second.
    pub rate: Value,
    /// Particles that all come at the same time.
    pub bursts: Vec<(f32, Value)>,
    pub shape: Option<Shape>,
    /// What a particle has from the start on. Size and turn have one number or three.
    pub life: Value,
    pub push: Value,
    pub size: Vec<Value>,
    pub turn: Vec<Value>,
    /// The colour comes from any place of it, or from that of the system's time.
    pub color: Gradient,
    #[serde(default)]
    pub color_by_time: bool,
    pub gravity: Value,
    /// What changes with the share of its life that has passed.
    pub size_by_age: Option<Value>,
    pub color_by_age: Option<Gradient>,
    /// Radians per second.
    pub spin: Option<Vec<Value>>,
    /// Speeds that do not add up.
    pub wind: Option<[Value; 3]>,
    pub outwards: Option<Value>,
    pub force: Option<[Value; 3]>,
    pub limit: Option<Limit>,
    pub noise: Option<Noise>,
    pub collision: Option<Collision>,
    pub light: Option<Glow>,
    pub look: Option<Look>,
    pub trail: Option<Tail>,
}

impl System {
    /// Where the emitter is, seen from the effect. Particles that stay in the world are seen
    /// from there.
    pub fn standing(&self) -> Transform {
        if self.stretch.is_some() {
            return Transform::IDENTITY;
        }
        Transform {
            translation: self.place,
            rotation: self.facing.normalize(),
            scale: Vec3::splat(self.scale),
        }
    }

    /// The emitter of particles that stay in the world, and where it stands at first.
    ///
    /// Its size stretches the places where particles start along its own axes, but neither
    /// their speed nor what pushes them. The pictures are stretched along the axes of the world
    /// (`ShapeModule::Start`, `GenerateParticleGeometry` of Unity 2022, whose names are known).
    pub fn source(&self) -> Option<Transform> {
        self.stretch.map(|stretch| Transform {
            translation: self.place,
            rotation: self.facing.normalize(),
            scale: stretch,
        })
    }
}

/// The line that a flying thing leaves behind (`TrailRenderer`).
#[derive(Deserialize, Debug, Clone)]
pub struct Trail {
    pub seconds: f32,
    /// Points are not closer than this.
    pub step: f32,
    /// In metres, from the thing to the end.
    pub width: Value,
    pub color: Gradient,
    pub material: usize,
}

#[derive(Deserialize)]
pub struct EffectData {
    /// How the original holds it unless something else is said.
    turn: Quat,
    seconds: Option<f32>,
    systems: Vec<System>,
    trails: Vec<Trail>,
}

/// An effect that is ready to be played.
#[derive(Debug, Clone)]
pub struct Effect {
    pub turn: Quat,
    /// It is taken away after so many seconds.
    pub seconds: Option<f32>,
    pub systems: Vec<Arc<System>>,
    pub trails: Vec<Arc<Trail>>,
}

/// The files that hold the large tables.
pub struct Tables<'a> {
    pub vertices: &'a [[f32; 8]],
    pub corners: &'a [u32],
    pub numbers: &'a [f32],
}

/// A part of a table.
pub fn slice<T>(values: &[T], first: usize, count: usize) -> io::Result<&[T]> {
    let error = || io::Error::other("the files of the models do not belong together");
    values.get(first..first + count).ok_or_else(error)
}

impl EffectData {
    pub fn finish(self, tables: &Tables) -> io::Result<Effect> {
        let mut systems = self.systems;
        for system in &mut systems {
            let look = system.look.as_mut();
            if let Some((look, mesh)) = look.and_then(|look| look.mesh.map(|mesh| (look, mesh))) {
                let [vertices, corners] = [mesh.vertices, mesh.corners];
                look.body = Some(Body {
                    vertices: slice(tables.vertices, vertices[0], vertices[1])?.to_vec(),
                    corners: slice(tables.corners, corners[0], corners[1])?.to_vec(),
                });
            }
            let shape = system.shape.as_mut();
            if let Some((shape, [first, count])) = shape.and_then(|shape| {
                let points = shape.points?;
                Some((shape, points))
            }) {
                let numbers: &[[f32; 3]] = slice(tables.numbers, first, 6 * count)?.as_chunks().0;
                let pairs = numbers.as_chunks::<2>().0.iter();
                shape.corners = pairs.map(|pair| pair.map(Vec3::from_array)).collect();
            }
        }
        Ok(Effect {
            turn: self.turn.normalize(),
            seconds: self.seconds,
            systems: systems.into_iter().map(Arc::new).collect(),
            trails: self.trails.into_iter().map(Arc::new).collect(),
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// One particle at the start that never changes, and nothing else.
    pub fn plain() -> System {
        System {
            place: Vec3::ZERO,
            facing: Quat::IDENTITY,
            scale: 1.0,
            stretch: None,
            seconds: 1.0,
            loops: false,
            has_past: false,
            delay: 0.0,
            speed: 1.0,
            most: 1000,
            rate: Value::always(0.0),
            bursts: vec![(0.0, Value::always(1.0))],
            shape: None,
            life: Value::always(10.0),
            push: Value::always(0.0),
            size: vec![Value::always(1.0)],
            turn: vec![Value::always(0.0)],
            color: Gradient::plain(Vec4::ONE),
            color_by_time: false,
            gravity: Value::always(0.0),
            size_by_age: None,
            color_by_age: None,
            spin: None,
            wind: None,
            outwards: None,
            force: None,
            limit: None,
            noise: None,
            collision: None,
            light: None,
            look: None,
            trail: None,
        }
    }

    /// A system whose particles stay in the world.
    pub fn staying(system: System, source: Transform) -> System {
        System {
            place: source.translation,
            facing: source.rotation,
            stretch: Some(source.scale),
            ..system
        }
    }

    pub fn shape(kind: Outline) -> Shape {
        Shape {
            kind,
            angle: 30.0,
            radius: 2.0,
            thickness: 1.0,
            place: Vec3::ZERO,
            turn: Quat::IDENTITY,
            scale: Vec3::ONE,
            scatter: 0.0,
            aligns: false,
            points: None,
            corners: Vec::new(),
        }
    }

    #[test]
    fn a_value_lies_between_its_curves() {
        let value: Value = serde_json::from_str("[[[0,1,1],[1,2,1]],[[0,5,0]]]").unwrap();
        assert_eq!(value.at(0.0, 0.0), 1.0);
        assert_eq!(value.at(1.0, 0.0), 2.0);
        assert_eq!(value.at(0.5, 1.0), 5.0);
        assert_eq!(value.at(1.0, 0.5), 3.5);
        assert_eq!(value.most(), 5.0);
        assert_eq!(Value::always(3.0).at(0.7, 0.9), 3.0);
    }

    /// All snow of the original has this curve.
    #[test]
    fn flakes_grow_at_once_and_melt_for_the_rest_of_their_life() {
        let text = "[[[0,0,0],[0.08972502,1,0],[1,0,-0.33365482]]]";
        let size: Value = serde_json::from_str(text).unwrap();
        let size = |share| size.at(share, 0.0);
        assert!(size(0.0).abs() < 1e-5);
        assert!((size(0.089725) - 1.0).abs() < 1e-3);
        assert!((size(0.5) - 0.61).abs() < 0.01, "{}", size(0.5));
        assert!((size(0.75) - 0.23).abs() < 0.02, "{}", size(0.75));
        assert!(size(1.0).abs() < 1e-5);
    }

    #[test]
    fn colours_and_opacities_have_times_of_their_own() {
        let text = r#"{"colors":[[0.2,1,0,0],[0.4,0,1,0]],"alphas":[[0,1],[1,0]]}"#;
        let gradient: Gradient = serde_json::from_str(text).unwrap();
        assert_eq!(gradient.at(0.0), Vec4::new(1.0, 0.0, 0.0, 1.0));
        let middle = gradient.at(0.3);
        assert!((middle - Vec4::new(0.5, 0.5, 0.0, 0.7)).length() < 1e-5);
        assert_eq!(gradient.at(1.0), Vec4::new(0.0, 1.0, 0.0, 0.0));
    }
}
