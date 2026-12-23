//! The meshes of particles and of the lines behind them. They are made anew for every frame,
//! because most of them face the eye.

use super::{
    cloud::Cloud,
    data::{Alignment, Body},
};
use crate::map::paint::Cover;
use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};
use std::sync::LazyLock;

/// Who looks at the particles.
#[derive(Debug, Clone, Copy)]
pub struct Eye {
    pub place: Vec3,
    pub turn: Quat,
    /// Half of the height that it sees at a distance of one metre. No picture is larger
    /// (`m_MaxParticleSize`).
    pub reach: f32,
}

impl Eye {
    /// The turn of a picture at a place that shows its front to the eye.
    fn facing(&self, place: Vec3) -> Quat {
        let away = place - self.place;
        let up = self.turn * Vec3::Y;
        Transform::IDENTITY.looking_to(away, up).rotation
    }
}

/// A picture of one metre. Textures begin with their lowest line, as Unity's do.
static PICTURE: LazyLock<Body> = LazyLock::new(|| Body {
    vertices: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
        .map(|[u, v]| [u - 0.5, v - 0.5, 0.0, 0.0, 0.0, 1.0, u, v])
        .to_vec(),
    corners: vec![0, 1, 2, 0, 2, 3],
});

/// A mesh in the making.
#[derive(Default)]
struct Sheet {
    places: Vec<Vec3>,
    normals: Vec<Vec3>,
    textures: Vec<Vec2>,
    tints: Vec<[f32; 4]>,
    corners: Vec<u32>,
}

impl Sheet {
    fn add(&mut self, place: Vec3, normal: Vec3, texture: Vec2, tint: [f32; 4]) {
        self.places.push(place);
        self.normals.push(normal);
        self.textures.push(texture);
        self.tints.push(tint);
    }

    /// A band along a line that shows its whole width to the eye. Width and tint depend on the
    /// share of the line that has passed.
    fn band(
        &mut self,
        line: &[Vec3],
        eye: Vec3,
        width: impl Fn(f32) -> f32,
        tint: impl Fn(f32) -> [f32; 4],
    ) {
        let length: f32 = line.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
        if length <= 0.0 {
            return;
        }
        let first = self.places.len() as u32;
        let mut passed = 0.0;
        for (number, &place) in line.iter().enumerate() {
            let before = line[number.saturating_sub(1)];
            let after = line[(number + 1).min(line.len() - 1)];
            passed += place.distance(before);
            let share = passed / length;
            let normal = (eye - place).normalize_or(Vec3::Y);
            let across = (after - before).cross(normal).normalize_or_zero();
            let edge = across * (0.5 * width(share));
            for (side, place) in [(0.0, place - edge), (1.0, place + edge)] {
                self.add(place, normal, Vec2::new(share, side), tint(share));
            }
            if number > 0 {
                let at = first + 2 * number as u32;
                self.corners
                    .extend([at - 2, at - 1, at, at, at - 1, at + 1]);
            }
        }
    }

    fn mesh(self, cover: Cover) -> Option<Mesh> {
        (!self.corners.is_empty()).then(|| self.build(cover))
    }

    fn build(self, cover: Cover) -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_indices(Indices::U32(self.corners))
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.places)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.textures);
        if cover != Cover::Lit {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.tints);
        }
        mesh
    }
}

/// All particles of a cloud, seen from its emitter.
pub fn particles(
    cloud: &Cloud,
    emitter: &GlobalTransform,
    eye: &Eye,
    cover: Cover,
) -> Option<Mesh> {
    let system = &*cloud.system;
    let look = system.look.as_ref()?;
    let (scale, turn, _) = emitter.to_scale_rotation_translation();
    let stretch = cloud.stretch();
    // A particle grows with its emitter, but along its own axes. The renderer will turn and
    // stretch everything as the emitter is, so that is taken back here. If the particles stay
    // in the world, `emitter` stands for that and does nothing.
    let along_own = Mat3::from_diagonal(scale);
    let back = Mat3::from_quat(turn.inverse());
    let into_mesh = Mat3::from_diagonal(scale.recip()) * back * Mat3::from_diagonal(stretch);
    let ahead = eye.turn * Vec3::NEG_Z;

    let mut sheet = Sheet::default();
    for particle in &cloud.particles {
        let mut size = particle.size_now(system);
        let body = look.body.as_ref().unwrap_or(&PICTURE);
        let place = emitter.transform_point(particle.place);
        if look.body.is_none() {
            let distance = (place - eye.place).dot(ahead);
            let largest = (size * scale * stretch).max_element();
            size *= (eye.reach * distance / largest.max(1e-6)).clamp(0.0, 1.0);
        }
        if size.max_element() <= 0.0 {
            continue;
        }
        let axes = Mat3::from_quat(match look.alignment {
            Alignment::View => eye.turn,
            Alignment::World => Quat::IDENTITY,
            Alignment::Carrier => turn,
            Alignment::Facing => eye.facing(place),
        });
        let shape = into_mesh * axes * along_own;
        let normals = along_own * back * axes;
        let turn = particle.turn_now(system);
        let tint = cover.tint(particle.color_now(system));
        let first = sheet.places.len() as u32;
        for &[x, y, z, nx, ny, nz, u, v] in &body.vertices {
            let place = particle.place + shape * (turn * (Vec3::new(x, y, z) * size));
            let normal = normals * (turn * Vec3::new(nx, ny, nz));
            sheet.add(place, normal, Vec2::new(u, v), tint);
        }
        let corners = body.corners.iter().map(|corner| first + corner);
        sheet.corners.extend(corners);
    }
    sheet.mesh(cover)
}

/// The lines behind all particles of a cloud, seen from its emitter. They have only one width, so
/// a stretched emitter makes them wider by the cube root of what it does to the space
/// (`RenderJobCommon` of Unity's trails).
pub fn tails(cloud: &Cloud, emitter: &GlobalTransform, eye: &Eye, cover: Cover) -> Option<Mesh> {
    let system = &*cloud.system;
    let tail = system.trail.as_ref()?;
    let eye = emitter.affine().inverse().transform_point3(eye.place);
    let wider = cloud.stretch().element_product().abs().cbrt();
    let mut sheet = Sheet::default();
    for particle in &cloud.particles {
        let size = particle.size_now(system).x * wider;
        let tint = cover.tint(particle.color_now(system));
        let width = |share| tail.width.at(share, 0.0) * size;
        sheet.band(&particle.line(system), eye, width, |_| tint);
    }
    sheet.mesh(cover)
}

/// One line. The colours are as they are written.
pub fn line(
    line: &[Vec3],
    eye: Vec3,
    width: impl Fn(f32) -> f32,
    color: impl Fn(f32) -> Vec4,
    cover: Cover,
) -> Option<Mesh> {
    let mut sheet = Sheet::default();
    sheet.band(line, eye, width, |share| cover.tint(color(share)));
    sheet.mesh(cover)
}

/// A picture without any area.
pub fn nothing(cover: Cover) -> Mesh {
    let mut sheet = Sheet::default();
    for corner in 0..3 {
        sheet.add(Vec3::ZERO, Vec3::Y, Vec2::ZERO, [0.0; 4]);
        sheet.corners.push(corner);
    }
    sheet.build(cover)
}

/// A picture of one metre that lies in the plane z = 0. The renderer knows such meshes from
/// the rehearsal, because its corners have colours like those of all other pictures.
pub fn square() -> Mesh {
    let mut sheet = Sheet::default();
    for &[x, y, z, nx, ny, nz, u, v] in &PICTURE.vertices {
        let normal = Vec3::new(nx, ny, nz);
        sheet.add(Vec3::new(x, y, z), normal, Vec2::new(u, v), [1.0; 4]);
    }
    sheet.corners.extend(&PICTURE.corners);
    sheet.build(Cover::Blend)
}

#[cfg(test)]
mod tests {
    use super::{
        super::data::{
            Look, System, Tail, Value,
            tests::{plain, staying},
        },
        *,
    };
    use bevy::mesh::VertexAttributeValues;
    use std::{f32::consts::FRAC_PI_2, sync::Arc};

    fn places(mesh: &Mesh) -> Vec<Vec3> {
        let Some(VertexAttributeValues::Float32x3(places)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("no places");
        };
        places.iter().copied().map(Vec3::from_array).collect()
    }

    fn look(alignment: &str) -> Look {
        let text = format!(
            r#"{{"mesh":null,"material":0,"alignment":"{alignment}","casts_shadows":false,
            "takes_shadows":false}}"#
        );
        serde_json::from_str(&text).unwrap()
    }

    fn start(system: System) -> Cloud {
        let mut cloud = Cloud::new(Arc::new(system));
        cloud.run(0.01, Vec3::ZERO, &|_, _, _| None);
        cloud
    }

    /// Twice the area of the first triangle, along its front.
    fn front(mesh: &Mesh) -> Vec3 {
        let places = places(mesh);
        let mut corners = mesh.indices().unwrap().iter();
        let [a, b, c] = [0; 3].map(|_| places[corners.next().unwrap()]);
        (b - a).cross(c - a)
    }

    #[test]
    fn a_picture_faces_the_eye_however_its_emitter_stands() {
        let cloud = start(System {
            size: vec![Value::always(0.5)],
            look: Some(look("view")),
            ..plain()
        });
        let emitter = Transform::from_xyz(3.0, 0.0, 0.0)
            .with_rotation(Quat::from_euler(EulerRot::YXZ, 1.0, 2.0, 3.0))
            .with_scale(Vec3::splat(2.0));
        let eye = Transform::from_xyz(0.0, 4.0, 5.0).looking_at(emitter.translation, Vec3::Y);
        let eye = Eye {
            place: eye.translation,
            turn: eye.rotation,
            reach: 1.0,
        };
        let emitter = GlobalTransform::from(emitter);
        let mesh = particles(&cloud, &emitter, &eye, Cover::Blend).unwrap();
        assert!(mesh.attribute(Mesh::ATTRIBUTE_COLOR).is_some());
        let front = emitter.rotation() * front(&mesh);
        let toward = eye.place - emitter.translation();
        assert!(front.angle_between(toward) < 1e-3, "{front}");
        // Half a metre at a scale of two.
        let edge = places(&mesh)[0].distance(places(&mesh)[1]) * 2.0;
        assert!((edge - 1.0).abs() < 1e-4, "{edge}");

        // It never fills more than half of the view.
        let near = Eye { reach: 0.01, ..eye };
        let mesh = particles(&cloud, &emitter, &near, Cover::Blend).unwrap();
        let edge = places(&mesh)[0].distance(places(&mesh)[1]) * 2.0;
        assert!((edge - 0.01 * toward.length()).abs() < 1e-4, "{edge}");
    }

    /// The dust of the train looks at the place of the eye, wherever that looks to.
    #[test]
    fn a_picture_can_look_at_the_place_of_the_eye() {
        let place = Vec3::new(10.0, 2.0, -20.0);
        let source = Transform::from_translation(place);
        let system = System {
            look: Some(look("facing")),
            ..plain()
        };
        let cloud = start(staying(system, source));
        let eye = Eye {
            place: Vec3::new(1.0, 5.0, 0.0),
            turn: Quat::IDENTITY,
            reach: 1.0,
        };
        let world = GlobalTransform::IDENTITY;
        let mesh = particles(&cloud, &world, &eye, Cover::Blend).unwrap();
        let toward = eye.place - place;
        assert!(front(&mesh).angle_between(toward) < 1e-3);
    }

    /// The wind of the maps stands on its back and is as large as (0.83, 0.83, 0.53).
    #[test]
    fn a_stretched_emitter_stretches_along_the_axes_of_the_world() {
        let source = Transform {
            translation: Vec3::NEG_Z * 10.0,
            rotation: Quat::from_rotation_x(1.0),
            scale: Vec3::new(1.0, 0.5, 0.25),
        };
        let system = System {
            push: Value::always(100.0),
            look: Some(look("view")),
            trail: Some(Tail {
                share: Value::always(1.0),
                step: 0.1,
                width: Value::always(2.0),
                material: 0,
            }),
            ..plain()
        };
        let cloud = start(staying(system, source));
        let world = GlobalTransform::IDENTITY;
        let sides = |turn: Quat| {
            let eye = Eye {
                place: source.translation - turn * Vec3::NEG_Z * 50.0,
                turn,
                reach: 1.0,
            };
            let mesh = particles(&cloud, &world, &eye, Cover::Blend).unwrap();
            let places = places(&mesh);
            let tails = tails(&cloud, &world, &eye, Cover::Blend).unwrap();
            let tails = self::places(&tails);
            [
                places[0].distance(places[1]),
                places[1].distance(places[2]),
                tails[0].distance(tails[1]),
            ]
        };
        // From the front it is as wide as x and as high as y, from the right as wide as z.
        for (turn, expected) in [
            (Quat::IDENTITY, [1.0, 0.5, 1.0]),
            (Quat::from_rotation_y(FRAC_PI_2), [0.25, 0.5, 1.0]),
        ] {
            for (found, expected) in sides(turn).into_iter().zip(expected) {
                assert!((found - expected).abs() < 1e-4, "{found} not {expected}");
            }
        }
    }

    #[test]
    fn a_band_shows_its_front_and_its_width() {
        let way = [Vec3::ZERO, Vec3::X, Vec3::X * 3.0];
        let color = |_| Vec4::ONE;
        let mesh = line(&way, Vec3::Z * 9.0, |share| 1.0 - share, color, Cover::Lit).unwrap();
        assert!(front(&mesh).z > 0.0);
        let places = places(&mesh);
        assert!((places[0].distance(places[1]) - 1.0).abs() < 1e-5);
        assert!((places[2].distance(places[3]) - 2.0 / 3.0).abs() < 1e-2);
        assert!(places[4].distance(places[5]) < 1e-5);
        assert!(line(&way[..1], Vec3::Z, |_| 1.0, color, Cover::Lit).is_none());
    }
}
