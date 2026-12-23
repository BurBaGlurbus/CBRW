//! The player's body against the triangles of a mesh, by the rules of the original's engine.
//!
//! PhysX looks for the direction in which body and triangle are farthest apart, among those that
//! stand square on a side or on two edges of them. It then pushes along the normal of the
//! triangle or of a side of the body, never askew. Avian (parry) takes the direction between the
//! two nearest points. While they touch that is nearly the same. But contacts count before they
//! touch, and beside the rim of a roof or of a step the nearest points lie askew: whoever falls
//! past would be kicked away from it, and whoever stands beside it could not jump, because the
//! ground seemed to be too steep.
//!
//! The rules were read from the machine code of PhysX 4.1. The addresses below are those of the
//! game's `UnityPlayer.dll`.

use super::body::{Hull, Side};
use avian3d::parry::{
    bounding_volume::Aabb,
    query::PointQueryWithLocation,
    shape::{TriMesh, Triangle, TrianglePointLocation},
};
use bevy::prelude::*;
use std::collections::HashSet;

/// Two triangles are the front and the back of one sheet if their normals are this opposite.
const BACK_TO_BACK: f32 = -0.999;
/// A surface bends at an edge if the normals beside it are 0.1 rad apart. This is the cosine.
const BENT: f32 = 0.995_004_2;
/// The sum of two normals without the first one is as long as a normal, up to this.
const ONE_NORMAL: f32 = 1.0e-3;
/// Another direction than the triangle's own normal has to be better by this (metres).
const PREFERRED: f32 = f32::EPSILON;
/// PhysX measures the gaps along the sides of the body with a quick square root (`rsqrtps`), and
/// they come out this much too short or too long. That decides between a side and its own edges.
/// First the sides around, then the ends of somebody who stands and of somebody who crouches, on
/// an Intel processor.
const ROUGH: [f32; 3] = [1.0 - 4.07e-5, 1.0 + 7.71e-5, 1.0 - 7.47e-5];
/// Who is less than this high above his middle crouches (metres).
const TALL: f32 = 1.5;
/// A side of the body meets a triangle square if they look at each other within 45 degrees.
const SQUARE: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// The ball rolls on a triangle if it is pushed along the normal, up to 5 degrees.
const ROLLS: f32 = 0.996;
/// A place is at a corner of a triangle if that corner has this share of it.
const AT_A_CORNER: f32 = 0.97;

/// Where the body and something else are nearest to each other.
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    /// Points to the body.
    pub normal: Vec3,
    /// Negative if one is inside of the other.
    pub gap: f32,
    /// The lowest place on the other thing that is near enough.
    pub point: Vec3,
    /// The height of the highest one.
    pub top: f32,
}

impl Contact {
    /// Out of all places where two flat sides meet, each with its gap.
    pub fn new(normal: Vec3, places: &[(f32, Vec3)]) -> Option<Self> {
        let lowest = places.iter().min_by(|a, b| a.1.y.total_cmp(&b.1.y))?;
        Some(Self {
            normal,
            gap: places.iter().map(|(gap, _)| *gap).fold(f32::MAX, f32::min),
            point: lowest.1,
            top: places.iter().map(|(_, p)| p.y).fold(f32::MIN, f32::max),
        })
    }
}

/// A triangle near the body, relative to its middle.
pub struct Near {
    corners: [Vec3; 3],
    /// The numbers of the corners. Neighbours share two of them.
    ids: [u32; 3],
    normal: Vec3,
    /// Whether the surface ends at the edge that begins at each corner.
    is_sharp: [bool; 3],
}

impl Near {
    /// The triangles of a mesh in a box around the body. The mesh stands at `place`, relative to
    /// the middle of the body.
    pub fn all(mesh: &TriMesh, place: Vec3, turn: Quat, half_size: Vec3) -> Vec<Self> {
        let back = turn.inverse();
        let half_size = Mat3::from_quat(back).abs() * half_size;
        let middle = back * -place;
        let around = Aabb::new(middle - half_size, middle + half_size);
        let near = mesh.bvh().intersect_aabb(&around);
        near.filter_map(|number| Self::new(mesh, number, place, turn))
            .collect()
    }

    fn new(mesh: &TriMesh, number: u32, place: Vec3, turn: Quat) -> Option<Self> {
        let ids = *mesh.indices().get(number as usize)?;
        let corners = ids.map(|id| place + turn * mesh.vertices()[id as usize]);
        let [a, b, c] = corners;
        let normal = (b - a).cross(c - a).try_normalize()?;
        let sums = mesh.pseudo_normals();
        let sums = sums.and_then(|all| all.edges_pseudo_normal.get(number as usize));
        let is_sharp = std::array::from_fn(|edge| {
            let along = corners[(edge + 1) % 3] - corners[edge];
            sums.is_none_or(|sums| is_sharp(along, normal, turn * sums[edge]))
        });
        Some(Self {
            corners,
            ids,
            normal,
            is_sharp,
        })
    }

    /// A mesh has only a front.
    fn faces(&self, place: Vec3) -> bool {
        (place - self.corners[0]).dot(self.normal) > 0.0
    }

    /// The edges, each with the numbers of both ends, which are the same for the neighbour.
    fn edges(&self) -> [(u32, u32); 3] {
        let [a, b, c] = self.ids;
        [(a, b), (b, c), (c, a)].map(|(a, b)| (a.min(b), a.max(b)))
    }

    /// The edges behind which the surface goes on.
    fn inner_edges(&self) -> impl Iterator<Item = (u32, u32)> {
        let edges = self.edges().into_iter().zip(self.is_sharp);
        edges.filter_map(|(edge, is_sharp)| (!is_sharp).then_some(edge))
    }

    /// The number of the corner at a place on the triangle, if there is one.
    fn corner_at(&self, place: Vec3) -> Option<u32> {
        let [a, b, c] = self.corners;
        let share = |b: Vec3, c: Vec3| (b - place).cross(c - place).dot(self.normal);
        let shares = [share(b, c), share(c, a), share(a, b)];
        let least = AT_A_CORNER * shares.iter().sum::<f32>();
        let at = shares.iter().position(|share| *share > least)?;
        Some(self.ids[at])
    }

    /// The directions to the body that stand square on a sharp edge of the triangle and on an
    /// edge of the body (`testPolyEdgeNormal` 0x13B2BE0).
    fn between_edges<'a>(&'a self, hull: &'a Hull) -> impl Iterator<Item = Vec3> + 'a {
        let sharp = (0..3).filter(|edge| self.is_sharp[*edge]);
        sharp.flat_map(move |edge| {
            let along = (self.corners[(edge + 1) % 3] - self.corners[edge]).normalize_or_zero();
            hull.edges().filter_map(move |other| {
                let direction = other.cross(along).try_normalize()?;
                let forward = direction.dot(self.normal);
                (forward != 0.0).then(|| direction * forward.signum())
            })
        })
    }
}

/// Whether a surface ends at an edge: nothing is behind it, it bends away, or more than two
/// triangles meet (`EdgeListBuilder::computeActiveEdges` 0x11825E0, with the angle from
/// `TriangleMeshBuilder::createEdgeList` 0x11880C0). `sum` is that of all normals at the edge.
fn is_sharp(along: Vec3, normal: Vec3, sum: Vec3) -> bool {
    let behind = sum - normal;
    let is_one = (behind.length() - 1.0).abs() < ONE_NORMAL;
    let bends_away = behind.dot(along.cross(normal)) > 0.0;
    let bend = behind.dot(normal);
    !is_one || bend < BACK_TO_BACK || (bends_away && bend < BENT)
}

/// The direction in which body and triangle are farthest apart.
#[derive(Clone, Copy, Debug)]
enum Apart {
    /// Along the normal of the triangle.
    Triangle,
    /// Along that of a side of the body. It points out of the body.
    Side(Vec3),
    /// Between two edges. It points to the body.
    Edges(Vec3),
}

/// Nothing if they are too far apart in any direction (`processTriangle` 0x13B1370).
///
/// At a wall the edges of the body give nearly the same direction as the wall's own normal, and
/// the last bits of the numbers decide. That is so in the original: whoever runs along a wall of
/// triangles is pushed askew by it now and then.
fn farthest_apart(hull: &Hull, near: &Near, reach: f32) -> Option<Apart> {
    let gap_along = |direction: Vec3| {
        let triangle = near.corners.map(|corner| corner.dot(direction));
        -hull.extent(direction) - triangle.into_iter().fold(f32::MIN, f32::max)
    };
    // All corners are equally far along the triangle's normal.
    let own = -hull.extent(near.normal) - near.corners[0].dot(near.normal);
    if own > reach {
        return None;
    }
    let (mut widest, mut apart) = (own + PREFERRED, Apart::Triangle);
    for out in hull.sides() {
        let gap = gap_along(-out) * roughness(hull, out);
        if gap > reach {
            return None;
        }
        if gap > widest + PREFERRED {
            (widest, apart) = (gap, Apart::Side(out));
        }
    }
    for direction in near.between_edges(hull) {
        let gap = gap_along(direction);
        if gap > reach {
            return None;
        }
        if gap > widest {
            (widest, apart) = (gap, Apart::Edges(direction));
        }
    }
    Some(apart)
}

fn roughness(hull: &Hull, out: Vec3) -> f32 {
    let is_end = out.y != 0.0;
    match is_end {
        false => ROUGH[0],
        true if hull.extent(Vec3::Y) > TALL => ROUGH[1],
        true => ROUGH[2],
    }
}

/// How a triangle pushes the body.
struct Push {
    side: Side,
    normal: Vec3,
    /// Only if no other triangle does it already.
    waits: bool,
}

impl Push {
    fn new(hull: &Hull, near: &Near, apart: Apart) -> Self {
        let (side, normal, waits) = match apart {
            Apart::Triangle => (hull.side_towards(-near.normal), near.normal, false),
            Apart::Side(out) if -out.dot(near.normal) * roughness(hull, out) > SQUARE => {
                (hull.side_towards(out), near.normal, false)
            }
            Apart::Side(out) => (hull.side_towards(out), -out, true),
            Apart::Edges(direction) => {
                let side = hull.side_towards(-direction);
                let normal = -side.out;
                (side, normal, false)
            }
        };
        Self {
            side,
            normal,
            waits,
        }
    }

    /// The places of the triangle that are near the side, each with the gap along the push: below
    /// the corners of the side, at the own corners, and where the rims cross (0x13A7AA0 and
    /// 0x13A6D60). Both shapes are seen along the push, but from a corner the way to the other
    /// shape is square to that one.
    fn places(&self, near: &Near, reach: f32) -> Vec<(f32, Vec3)> {
        let Side { corners, out } = &self.side;
        let below = corners.iter().filter_map(|corner| {
            let far = (*corner - near.corners[0]).dot(near.normal);
            let is_above = |along| covers(&near.corners, *corner, along);
            let is_near = far <= reach && is_above(self.normal) && is_above(near.normal);
            let gap = far * near.normal.dot(self.normal);
            is_near.then(|| (gap, *corner - near.normal * far))
        });
        let own = near.corners.iter().filter_map(|corner| {
            let far = (*corner - corners[0]).dot(*out);
            let is_near = far <= reach && covers(corners, *corner, self.normal);
            is_near.then(|| (-far * out.dot(self.normal), *corner))
        });
        let crossings = crossings(&near.corners, corners, self.normal);
        let crossings = crossings.into_iter().filter_map(|place| {
            let gap = (corners[0] - place).dot(*out) / self.normal.dot(*out);
            (gap <= reach).then_some((gap, place))
        });
        below.chain(own).chain(crossings).collect()
    }
}

/// The edges of a flat shape.
fn rim(shape: &[Vec3]) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
    let next = shape.iter().cycle().skip(1);
    shape.iter().zip(next).map(|(a, b)| (*a, *b))
}

/// How far a place is on the one or on the other side of a line, seen along a direction.
fn beside((a, b): (Vec3, Vec3), place: Vec3, along: Vec3) -> f32 {
    (b - a).cross(place - a).dot(along)
}

/// Whether a flat shape covers a place. There is no tolerance, as in the original: who falls
/// along a wall is not caught by the rim of a floor that begins there. But the last bits of the
/// numbers can decide that he is, and he is lifted onto a low wall then.
fn covers(shape: &[Vec3], place: Vec3, along: Vec3) -> bool {
    let sides = || rim(shape).map(|line| beside(line, place, along));
    sides().all(|side| side >= 0.0) || sides().all(|side| side <= 0.0)
}

/// The places on the rim of a flat shape where that of another one crosses it.
fn crossings(shape: &[Vec3], other: &[Vec3], along: Vec3) -> Vec<Vec3> {
    let pairs = rim(shape).flat_map(|line| rim(other).map(move |cross| (line, cross)));
    pairs
        .filter_map(|(line, cross)| {
            let sides = |line, ends: (Vec3, Vec3)| {
                let side = |place| beside(line, place, along);
                (side(ends.0), side(ends.1))
            };
            let (from, to) = sides(cross, line);
            let (left, right) = sides(line, cross);
            let is_crossing = from * to < 0.0 && left * right < 0.0;
            is_crossing.then(|| line.0.lerp(line.1, from / (from - to)))
        })
        .collect()
}

/// The contacts of the prism with the triangles around it. A side of the body that meets a
/// triangle askew only counts where the surface ends: elsewhere the neighbour pushes already
/// (`generateLastContacts` 0x13A4420).
pub fn hull_contacts(hull: &Hull, near: &[Near], reach: f32) -> Vec<Contact> {
    let front = near.iter().filter(|triangle| triangle.faces(Vec3::ZERO));
    let pushes = front.filter_map(|triangle| {
        let apart = farthest_apart(hull, triangle, reach)?;
        Some((triangle, Push::new(hull, triangle, apart)))
    });
    let (waiting, at_once): (Vec<_>, Vec<_>) = pushes.partition(|(_, push)| push.waits);
    let (mut edges, mut corners) = (HashSet::new(), HashSet::new());
    let mut contacts = Vec::new();
    for (triangle, push) in at_once {
        let contact = Contact::new(push.normal, &push.places(triangle, reach));
        if contact.is_some() {
            edges.extend(triangle.inner_edges());
            corners.extend(triangle.ids);
        }
        contacts.extend(contact);
    }
    for (triangle, push) in waiting {
        if triangle.inner_edges().any(|edge| edges.contains(&edge)) {
            continue;
        }
        let mut places = push.places(triangle, reach);
        places.retain(|(_, place)| {
            let corner = triangle.corner_at(*place);
            corner.is_none_or(|corner| !corners.contains(&corner))
        });
        contacts.extend(Contact::new(push.normal, &places));
    }
    contacts
}

/// Of two contacts of the ball in nearly the same direction only the nearer one stays
/// (`addToPatch` 0x13A0010).
fn add_to_ball(contacts: &mut Vec<Contact>, contact: Contact) {
    match contacts.last_mut() {
        Some(last) if last.normal.dot(contact.normal) > ROLLS => {
            if contact.gap < last.gap {
                *last = contact;
            }
        }
        _ => contacts.push(contact),
    }
}

/// The contacts of the ball at the foot with the triangles around it (`processTriangle`
/// 0x13B1AA0). An edge or a corner only counts where the surface ends and if no triangle beside
/// it is nearer (`generateLastContacts` 0x13A49C0).
pub fn ball_contacts(middle: Vec3, radius: f32, near: &[Near], reach: f32) -> Vec<Contact> {
    let mut contacts = Vec::new();
    let mut waiting = Vec::new();
    let mut edges = HashSet::new();
    for triangle in near.iter().filter(|triangle| triangle.faces(middle)) {
        let (point, is_sharp) = nearest_place(triangle, middle);
        let away = middle - point;
        let gap = away.length() - radius;
        if gap > reach {
            continue;
        }
        let normal = match is_sharp {
            Some(_) => away.try_normalize().unwrap_or(triangle.normal),
            None => triangle.normal,
        };
        let contact = Contact {
            normal,
            gap,
            point,
            top: point.y,
        };
        if normal.dot(triangle.normal) > ROLLS {
            add_to_ball(&mut contacts, contact);
            edges.extend(triangle.edges());
        } else {
            waiting.push((contact, triangle, is_sharp.unwrap_or_default()));
        }
    }
    waiting.sort_by(|(a, ..), (b, ..)| a.gap.total_cmp(&b.gap));
    for (contact, triangle, is_sharp) in waiting {
        let is_alone = triangle.edges().iter().all(|edge| !edges.contains(edge));
        edges.extend(triangle.edges());
        if is_alone && is_sharp {
            add_to_ball(&mut contacts, contact);
        }
    }
    contacts
}

/// The place of a triangle that is nearest to another one. If it is at the rim: whether the
/// surface ends there.
fn nearest_place(triangle: &Near, from: Vec3) -> (Vec3, Option<bool>) {
    let [a, b, c] = triangle.corners;
    let shape = Triangle::new(a, b, c);
    let (nearest, place) = shape.project_local_point_and_get_location(from, false);
    let sharp = triangle.is_sharp;
    let is_sharp = match place {
        // The third edge ends where the first one begins.
        TrianglePointLocation::OnVertex(corner) => {
            let corner = corner as usize;
            Some(sharp[corner] || sharp[(corner + 2) % 3])
        }
        TrianglePointLocation::OnEdge(edge, _) => Some(sharp[edge as usize]),
        _ => None,
    };
    (nearest.point, is_sharp)
}

#[cfg(test)]
mod tests {
    use super::super::controller::build_solid_trimesh;
    use super::*;
    use avian3d::prelude::Collider;

    const REACH: f32 = 0.2;

    /// Triangles from their corners.
    fn mesh<const N: usize>(corners: [[f32; 3]; N], triangles: &[[u32; 3]]) -> Collider {
        let corners = corners.map(Vec3::from).to_vec();
        build_solid_trimesh(corners, triangles.to_vec()).unwrap()
    }

    /// The end of a flat roof with a wall below it. The roof is at height 0 and ends at x = 0.
    fn roof() -> Collider {
        let corners = [
            [-4.0, 0.0, -4.0],
            [-4.0, 0.0, 4.0],
            [0.0, 0.0, 4.0],
            [0.0, 0.0, -4.0],
            [0.0, -4.0, 4.0],
            [0.0, -4.0, -4.0],
        ];
        mesh(corners, &[[0, 1, 2], [0, 2, 3], [3, 2, 4], [3, 4, 5]])
    }

    /// Two squares of 4 m that share the line x = 0. The second one is turned down by an angle.
    fn bend(degrees: f32) -> Collider {
        let far = Vec2::from_angle(-degrees.to_radians()) * 4.0;
        let corners = [
            [-4.0, 0.0, -2.0],
            [-4.0, 0.0, 2.0],
            [0.0, 0.0, 2.0],
            [0.0, 0.0, -2.0],
            [far.x, far.y, 2.0],
            [far.x, far.y, -2.0],
        ];
        mesh(corners, &[[0, 1, 2], [0, 2, 3], [3, 2, 4], [3, 4, 5]])
    }

    fn near(mesh: &Collider, body: Vec3) -> Vec<Near> {
        let mesh = mesh.shape_scaled().as_trimesh().unwrap();
        Near::all(mesh, -body, Quat::IDENTITY, Vec3::new(0.8, 2.1, 0.8))
    }

    fn standing() -> Hull {
        Hull::new(Vec3::new(1.2, 1.9, 1.2))
    }

    /// What a standing player's prism touches.
    fn touched(mesh: &Collider, body: Vec3) -> Vec<Contact> {
        hull_contacts(&standing(), &near(mesh, body), REACH)
    }

    fn all_are(contacts: &[Contact], normal: Vec3, gap: f32) -> bool {
        let fits = |c: &Contact| c.normal.distance(normal) < 1.0e-4 && (c.gap - gap).abs() < 1.0e-4;
        !contacts.is_empty() && contacts.iter().all(fits)
    }

    #[test]
    fn a_roof_carries_and_its_wall_stops() {
        let on = |x, y| touched(&roof(), Vec3::new(x, y, 0.0));
        assert!(all_are(&on(-2.0, 1.95), Vec3::Y, 0.05));
        // Only a tenth of the body is still over the roof.
        assert!(all_are(&on(0.5, 1.95), Vec3::Y, 0.05));
        assert!(all_are(&on(0.65, -2.5), Vec3::X, 0.05));
    }

    /// The nearest points lie askew here, 11 cm apart. PhysX has no contact at all.
    #[test]
    fn nobody_touches_the_rim_of_a_roof_beside_him() {
        for x in [0.600_001, 0.65] {
            let beside = touched(&roof(), Vec3::new(x, 2.0, 0.0));
            assert!(beside.is_empty(), "{x}: {beside:?}");
        }
    }

    #[test]
    fn a_mesh_is_open_from_behind() {
        let below = touched(&roof(), Vec3::new(-2.0, -1.95, 0.0));
        assert!(below.is_empty(), "{below:?}");
    }

    /// A box of 3 x 4 x 5 m, turned about its middle.
    fn against_a_box(turn: Quat, body: Vec3, reach: f32) -> Vec<Contact> {
        let half = Vec3::new(1.5, 2.0, 2.5);
        let corner = |i| {
            let is_high = BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0);
            Vec3::select(is_high, half, -half).to_array()
        };
        let sides = [
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ];
        let triangles = sides.map(|[a, b, c, d]| [[a, b, c], [a, c, d]]).concat();
        let mesh = mesh::<8>(std::array::from_fn(corner), &triangles);
        let mesh = mesh.shape_scaled().as_trimesh().unwrap();
        let near = Near::all(mesh, -body, turn, Vec3::new(0.9, 2.2, 0.9));
        hull_contacts(&standing(), &near, reach)
    }

    /// Whether the contacts are those that PhysX 4.1 finds at the same place: the direction and
    /// the smallest gap of each.
    fn are_the_originals(contacts: &[Contact], original: &[([f32; 3], f32)]) -> bool {
        let nearest = |normal: Vec3| {
            let same = contacts
                .iter()
                .filter(|c| c.normal.distance(normal) < 1.0e-3);
            same.map(|c| c.gap).min_by(f32::total_cmp)
        };
        let is_there = |(normal, gap): &([f32; 3], f32)| {
            nearest(Vec3::from(*normal)).is_some_and(|here| (here - gap).abs() < 3.0e-4)
        };
        let is_known = |c: &Contact| {
            let mut normals = original.iter().map(|(normal, _)| Vec3::from(*normal));
            normals.any(|normal| c.normal.distance(normal) < 1.0e-3)
        };
        original.iter().all(is_there) && contacts.iter().all(is_known)
    }

    #[test]
    fn corners_and_edges_count_as_in_the_original() {
        let tilted = |degrees: f32| Quat::from_rotation_x(degrees.to_radians());
        let askew = Quat::from_euler(EulerRot::YXZ, 0.7, 0.4, 0.3);
        let cases: [(_, _, _, &[_]); 4] = [
            (
                tilted(20.0),
                [-1.9632, -4.7141, 1.2739],
                0.1511,
                &[([0.0, -0.9397, -0.3420], 0.0749)],
            ),
            (
                tilted(46.0),
                [-2.1701, -0.7027, 3.4438],
                0.1521,
                &[([-1.0, 0.0, 0.0], 0.1126)],
            ),
            (
                tilted(46.0),
                [2.0555, -1.0415, -3.4287],
                0.1072,
                &[([1.0, 0.0, 0.0], 0.0154), ([0.8910, 0.0, -0.4540], 0.0786)],
            ),
            (
                askew,
                [0.5574, 0.5453, 4.1221],
                0.0880,
                &[([0.5934, -0.3894, 0.7045], 0.0673)],
            ),
        ];
        for (turn, body, reach, original) in cases {
            let contacts = against_a_box(turn, body.into(), reach);
            assert!(are_the_originals(&contacts, original), "{contacts:?}");
        }
    }

    /// Beside the stairs of a map. The rim of a steep slope is below the end of the body rather
    /// than below its side, although it looks the other way: the body is taller than wide.
    #[test]
    fn a_steep_rim_lifts() {
        let corners = [
            [-0.151, -2.762, -4.264],
            [2.849, 1.238, -0.264],
            [2.849, 1.238, -4.264],
            [-0.151, -2.762, -0.264],
            [2.849, -4.762, -0.264],
        ];
        let stairs = mesh(corners, &[[0, 1, 2], [0, 3, 1], [3, 4, 1]]);
        let contacts = hull_contacts(&standing(), &near(&stairs, Vec3::ZERO), 0.104);
        let original = [([0.0, 1.0, 0.0], -0.0468)];
        assert!(are_the_originals(&contacts, &original), "{contacts:?}");
    }

    /// How many edges of the bend are the end of a surface, out of the two that lie there.
    #[test]
    fn a_surface_ends_where_it_bends_away() {
        let ends = |degrees: f32| {
            let all = near(&bend(degrees), Vec3::Y * 0.1);
            let is_bend = |edge: &(u32, u32)| {
                let is_at_the_bend = |corner: Vec3| corner.xy().length() < 1.0e-4;
                let at_the_bend = |id| all.iter().any(|t| t.is_there(id, is_at_the_bend));
                at_the_bend(edge.0) && at_the_bend(edge.1)
            };
            let inner = all.iter().flat_map(Near::inner_edges).filter(is_bend);
            2 - inner.count()
        };
        assert_eq!(ends(0.0), 0);
        assert_eq!(ends(5.0), 0);
        assert_eq!(ends(6.0), 2);
        assert_eq!(ends(90.0), 2);
        assert_eq!(ends(-90.0), 0);
    }

    impl Near {
        fn is_there(&self, id: u32, place: impl Fn(Vec3) -> bool) -> bool {
            let body = Vec3::Y * 0.1;
            let mut corners = self.ids.iter().zip(self.corners);
            corners.any(|(other, corner)| *other == id && place(corner + body))
        }
    }

    /// The two triangles of the roof meet below the ball. Their edge must not push it aside.
    #[test]
    fn a_ball_rolls_over_the_edges_inside_of_a_floor() {
        for x in [-2.3, -2.1, -2.0, -1.9, -1.7] {
            let near = near(&roof(), Vec3::new(x, 0.6, 0.0));
            let contacts = ball_contacts(Vec3::ZERO, 0.56, &near, REACH);
            assert!(all_are(&contacts, Vec3::Y, 0.04), "{x}: {contacts:?}");
        }
    }

    #[test]
    fn a_ball_rolls_off_the_rim() {
        let near = near(&roof(), Vec3::new(0.3, 0.4, 0.0));
        let contacts = ball_contacts(Vec3::ZERO, 0.56, &near, REACH);
        assert!(all_are(&contacts, Vec3::new(0.6, 0.8, 0.0), -0.06));
    }

    /// The wall ahead only meets the side of the body that looks 81 degrees away from it. The
    /// part beside the body pushes already, and nobody bumps into a wall that he walks along.
    #[test]
    fn a_wall_is_smooth() {
        let corners = [
            [0.0, 4.0, 4.0],
            [0.0, -4.0, 4.0],
            [0.0, -4.0, 0.2],
            [0.0, 4.0, 0.2],
            [0.0, -4.0, -4.0],
            [0.0, 4.0, -4.0],
        ];
        let wall = mesh(corners, &[[0, 1, 2], [0, 2, 3], [3, 2, 4], [3, 4, 5]]);
        assert!(all_are(
            &touched(&wall, Vec3::new(0.6, 0.0, 0.8)),
            Vec3::X,
            0.0
        ));
        // Without that part the end of the wall is an obstacle.
        let end = mesh(
            [corners[3], corners[2], corners[4], corners[5]],
            &[[0, 1, 2], [0, 2, 3]],
        );
        let contacts = touched(&end, Vec3::new(0.5, 0.0, 0.8));
        assert!(!contacts.is_empty() && contacts.iter().all(|c| c.normal.z > 0.5));
    }
}
