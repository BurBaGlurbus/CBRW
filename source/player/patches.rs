//! How the original's engine puts contacts together.
//!
//! The ground of most maps consists of many triangles. PhysX does not push along the normal of
//! each of them. Triangles that look in nearly the same direction push together, along the
//! middle of their normals, and that is what makes hills smooth. And if somebody is close to
//! things in more than six directions, only the six nearest ones count.
//!
//! The rules were read from the machine code of PhysX 4.1. The addresses below are those of the
//! game's `UnityPlayer.dll`.

use bevy::prelude::*;

/// Triangles push together if their normals are at most 5 degrees apart. This is the cosine.
pub const TOGETHER: f32 = 0.996;
/// So many patches fit into the contacts of a body with one mesh.
const PATCHES: usize = 6;
/// No more places than this stay at one triangle, and at all triangles that push together.
const AT_A_TRIANGLE: usize = 5;
const AT_A_PATCH: usize = 6;
/// Triangles are put together as soon as they have this many places.
const A_LOT: usize = 16;
/// Two places are the same if they are nearer to each other than this (metres).
const SAME_PLACE: f32 = 0.05 * 0.05;

/// The solver only takes so many directions. Two contacts have the same one within 5.7 degrees.
const DIRECTIONS: usize = 6;
const SAME_DIRECTION: f32 = 0.995;
/// Within 2.6 degrees they even share the normal of the first one.
const SAME_NORMAL: f32 = 0.999;

/// Where the body and something else are nearest to each other.
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    /// Points to the body.
    pub normal: Vec3,
    /// Negative if one is inside of the other.
    pub gap: f32,
    /// That of the first place.
    pub first: f32,
    /// The lowest place on the other thing that is near enough.
    pub point: Vec3,
    /// The height of the highest one.
    pub top: f32,
    /// How many there are.
    pub places: usize,
}

impl Contact {
    /// Out of all places where two flat sides meet, each with its gap.
    pub fn new(normal: Vec3, places: &[(f32, Vec3)]) -> Option<Self> {
        let lowest = places.iter().min_by(|a, b| a.1.y.total_cmp(&b.1.y))?;
        Some(Self {
            normal,
            gap: places.iter().map(|(gap, _)| *gap).fold(f32::MAX, f32::min),
            first: places.first()?.0,
            point: lowest.1,
            top: places.iter().map(|(_, p)| p.y).fold(f32::MIN, f32::max),
            places: places.len(),
        })
    }
}

/// Gives each normal the number of a group: that of the last one before it whose first normal is
/// as near as `limit` says, or else a new one. The second list has the first normal of each.
fn groups(normals: impl IntoIterator<Item = Vec3>, limit: f32) -> (Vec<usize>, Vec<Vec3>) {
    let (mut numbers, mut first) = (Vec::new(), Vec::new());
    for normal in normals {
        let is_near = |group: &&usize| normal.dot(first[**group]) >= limit;
        let group = numbers.iter().rev().find(is_near).copied();
        numbers.push(group.unwrap_or(first.len()));
        if group.is_none() {
            first.push(normal);
        }
    }
    (numbers, first)
}

/// Of all contacts in nearly the same direction only the nearest one stays. That is so for the
/// ball at the foot, which touches a triangle in one place (`reduceBatchContactsSphere`
/// 0x13C75C0).
pub fn nearest_of_each_direction(mut contacts: Vec<Contact>) -> Vec<Contact> {
    contacts.sort_by(|a, b| a.gap.total_cmp(&b.gap));
    let (groups, directions) = groups(contacts.iter().map(|c| c.normal), TOGETHER);
    let first = |group| groups.iter().position(|other| *other == group);
    let nearest = (0..directions.len().min(PATCHES)).filter_map(first);
    nearest.map(|number| contacts[number]).collect()
}

/// Where the body and a triangle are near each other.
#[derive(Clone, Copy, Debug)]
struct Place {
    normal: Vec3,
    gap: f32,
    point: Vec3,
}

impl Place {
    fn is_at(&self, other: &Place) -> bool {
        self.point.distance_squared(other.point) < SAME_PLACE * SAME_PLACE
    }

    fn is_at_one_of(&self, others: &[Place]) -> bool {
        others.iter().any(|other| self.is_at(other))
    }
}

/// Moves the place that has most of something from one list to another one.
fn keep_most(places: &mut Vec<Place>, kept: &mut Vec<Place>, value: impl Fn(&Place) -> f32) {
    let mut most = (0, f32::MIN);
    for (at, place) in places.iter().enumerate() {
        if value(place) > most.1 {
            most = (at, value(place));
        }
    }
    if !places.is_empty() {
        kept.push(places.swap_remove(most.0));
    }
}

/// If there are too many places: keeps the one that has most of something, three that are far
/// from it and from each other, and the deepest of the rest (`reduceContacts` 0x13C7720 for one
/// triangle, `reduceBatchContactsConvex` 0x13C6FE0 for more).
fn thin_out(mut places: Vec<Place>, count: usize, most: impl Fn(&Place) -> f32) -> Vec<Place> {
    if places.len() <= count {
        return places;
    }
    let mut kept = Vec::with_capacity(places.len());
    keep_most(&mut places, &mut kept, most);
    let first = kept[0];
    let far = |place: &Place| place.point.distance_squared(first.point);
    keep_most(&mut places, &mut kept, far);
    let across = (kept[1].point - first.point).cross(first.normal);
    let across = across.normalize_or(first.normal);
    let aside = |place: &Place| (place.point - first.point).dot(across);
    keep_most(&mut places, &mut kept, aside);
    // The fourth one is on the other side of the first two, if anything is there.
    let farthest = places.iter().map(aside).fold(f32::MAX, f32::min);
    let is_one_sided = aside(&kept[2]) * farthest > 0.0;
    let side = if is_one_sided { 1.0 } else { -1.0 };
    keep_most(&mut places, &mut kept, |place| side * aside(place));
    places.sort_by(|a, b| a.gap.total_cmp(&b.gap));
    kept.extend(places);
    kept.truncate(count);
    kept
}

/// Triangles that push together.
#[derive(Clone, Debug)]
struct Patch {
    /// That of the first triangle.
    normal: Vec3,
    places: Vec<Place>,
}

impl Patch {
    fn gap(&self) -> f32 {
        let gaps = self.places.iter().map(|place| place.gap);
        gaps.fold(f32::MAX, f32::min)
    }

    fn middle_of_the_normals(&self) -> Vec3 {
        let sum: Vec3 = self.places.iter().map(|place| place.normal).sum();
        sum.normalize_or(self.normal)
    }
}

/// The contacts of the body with one mesh in one tick.
pub struct Patches {
    /// Where the mesh has its own middle.
    origin: Vec3,
    /// What was not put together yet.
    new: Vec<Patch>,
    done: Vec<Patch>,
}

impl Patches {
    pub fn new(origin: Vec3) -> Self {
        Self {
            origin,
            new: Vec::new(),
            done: Vec::new(),
        }
    }

    /// Adds the places at one triangle, each with its gap (`addContactsToPatch` 0x139F650).
    pub fn add(&mut self, normal: Vec3, places: Vec<(f32, Vec3)>) {
        let places = places.into_iter();
        let places = places.map(|(gap, point)| Place { normal, gap, point });
        let mut kept: Vec<Place> = Vec::new();
        for place in thin_out(places.collect(), AT_A_TRIANGLE, |place| -place.gap) {
            if !place.is_at_one_of(&kept) {
                kept.push(place);
            }
        }
        match self.new.last_mut() {
            Some(last) if last.normal.dot(normal) > TOGETHER => {
                for old in &mut last.places {
                    let nearer = |place: &&Place| place.is_at(old) && place.gap < old.gap;
                    let nearer = kept.iter().find(nearer).copied();
                    kept.retain(|place| !place.is_at(old));
                    *old = nearer.unwrap_or(*old);
                }
                last.places.extend(kept);
            }
            _ if kept.is_empty() => {}
            _ => self.new.push(Patch {
                normal,
                places: kept,
            }),
        }
        if self.new.iter().map(|p| p.places.len()).sum::<usize>() >= A_LOT {
            self.put_together();
        }
    }

    /// The nearest triangle comes first, and all that look in nearly the same direction join it
    /// (`addManifoldContactPoints` 0x13C3030).
    fn put_together(&mut self) {
        let mut new = std::mem::take(&mut self.new);
        new.sort_by(|a, b| a.gap().total_cmp(&b.gap()));
        let (groups, directions) = groups(new.iter().map(|patch| patch.normal), TOGETHER);
        let is_first = self.done.is_empty();
        for (group, normal) in directions.into_iter().enumerate() {
            let members = new
                .iter()
                .zip(&groups)
                .filter(|(_, other)| **other == group);
            let mut members: Vec<Patch> = members.map(|(patch, _)| patch.clone()).collect();
            let fits = |patch: &Patch| patch.middle_of_the_normals().dot(normal) >= TOGETHER;
            let same = self.done.iter().position(fits).filter(|_| !is_first);
            members.extend(same.map(|at| self.done[at].clone()));
            let patch = self.join(normal, members);
            if let Some(at) = same {
                self.done[at] = patch;
            } else if self.done.len() < PATCHES {
                self.done.push(patch);
            } else if !is_first {
                self.replace_the_farthest(patch);
            }
        }
    }

    fn join(&self, normal: Vec3, patches: Vec<Patch>) -> Patch {
        let mut places: Vec<Place> = Vec::new();
        let mut last: Vec<Place> = Vec::new();
        for mut patch in patches {
            patch.places.retain(|place| !place.is_at_one_of(&last));
            places.extend(&patch.places);
            last = patch.places;
        }
        let far = |place: &Place| place.point.distance_squared(self.origin);
        Patch {
            normal,
            places: thin_out(places, AT_A_PATCH, far),
        }
    }

    fn replace_the_farthest(&mut self, patch: Patch) {
        let farthest = self
            .done
            .iter_mut()
            .max_by(|a, b| a.gap().total_cmp(&b.gap()));
        if let Some(farthest) = farthest.filter(|farthest| farthest.gap() > patch.gap()) {
            *farthest = patch;
        }
    }

    /// Every patch pushes along the middle of its normals (`addManifoldContactsToContactBuffer`
    /// 0x13C3790).
    pub fn contacts(mut self) -> Vec<Contact> {
        self.put_together();
        let contact = |patch: &Patch| {
            let places = patch.places.iter().map(|place| (place.gap, place.point));
            Contact::new(patch.middle_of_the_normals(), &places.collect::<Vec<_>>())
        };
        self.done.iter().filter_map(contact).collect()
    }
}

/// What the solver makes of all contacts with the same thing. Everything that stands still is
/// one thing (0x12E1B6F). Returns the numbers of the contacts that count, in the order in which
/// they are solved, each with the normal that it uses.
///
/// `mergeContacts` 0x12D9990 and `ContactReduction::reduceContacts` 0x12DD240 choose the
/// directions, `createContactPatches` 0x12D2F90 and `correlatePatches` 0x12D24A0 share the
/// normals.
pub fn in_the_solver(contacts: &[Contact]) -> Vec<(usize, Vec3)> {
    let (directions, first) = groups(contacts.iter().map(|c| c.normal), SAME_DIRECTION);
    let mut gaps = vec![f32::MAX; first.len()];
    let mut before = None;
    for (direction, contact) in directions.iter().zip(contacts) {
        // Of contacts that follow each other only the first one is asked.
        if before != Some(direction) {
            gaps[*direction] = gaps[*direction].min(contact.first);
        }
        before = Some(direction);
    }
    let mut nearest: Vec<usize> = (0..gaps.len()).collect();
    nearest.sort_by(|a, b| gaps[*a].total_cmp(&gaps[*b]));
    nearest.truncate(DIRECTIONS);
    let is_near = |number: &usize| nearest.contains(&directions[*number]);
    let numbers: Vec<usize> = (0..contacts.len()).filter(is_near).collect();
    let (groups, normals) = groups(numbers.iter().map(|n| contacts[*n].normal), SAME_NORMAL);
    let mut order: Vec<_> = groups.into_iter().zip(numbers).collect();
    order.sort_by_key(|(group, _)| *group);
    let order = order.into_iter();
    order
        .map(|(group, number)| (number, normals[group]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Up, turned around the z axis.
    fn up(degrees: f32) -> Vec3 {
        Vec2::from_angle(degrees.to_radians()).perp().extend(0.0)
    }

    fn contact(normal: Vec3, gap: f32) -> Contact {
        Contact::new(normal, &[(gap, Vec3::ZERO)]).unwrap()
    }

    /// Corners of a square of 1 m around a place.
    fn square(gap: f32, x: f32) -> Vec<(f32, Vec3)> {
        [(-0.5, -0.5), (-0.5, 0.5), (0.5, 0.5), (0.5, -0.5)]
            .map(|(a, z)| (gap, Vec3::new(x + a, 0.0, z)))
            .to_vec()
    }

    /// The contacts of triangles with these slopes and gaps.
    fn over(triangles: &[(f32, f32)]) -> Vec<Contact> {
        let mut patches = Patches::new(Vec3::ZERO);
        for (at, (degrees, gap)) in triangles.iter().enumerate() {
            patches.add(up(*degrees), square(*gap, 2.0 * at as f32));
        }
        patches.contacts()
    }

    #[test]
    fn triangles_that_look_alike_push_together() {
        let hill = over(&[(0.0, 0.02), (4.0, 0.01)]);
        assert_eq!(hill.len(), 1);
        let between = hill[0].normal.angle_between(Vec3::Y).to_degrees();
        assert!(between > 0.5 && between < 3.5, "{between}");
        assert_eq!(hill[0].gap, 0.01);
        let roof = over(&[(0.0, 0.02), (6.0, 0.01)]);
        assert_eq!(roof.len(), 2);
        assert!(roof[0].normal.angle_between(up(6.0)) < 1.0e-3 && roof[0].gap == 0.01);
    }

    /// The nearest triangle takes its neighbours with it. A chain of small bends does not
    /// become one slope.
    #[test]
    fn a_curve_is_more_than_one_slope() {
        let curve: Vec<_> = (0..9).map(|i| (i as f32 * 4.0, 0.01 * i as f32)).collect();
        let contacts = over(&curve);
        assert!((3..=PATCHES).contains(&contacts.len()), "{contacts:?}");
        assert!(contacts[0].normal.angle_between(Vec3::Y).to_degrees() < 4.0);
    }

    /// No place is lost that is deeper than the others, however many there are.
    #[test]
    fn the_deepest_place_stays() {
        for deepest in 0..40 {
            let mut patches = Patches::new(Vec3::ZERO);
            for triangle in 0..10 {
                let mut places = square(0.1, triangle as f32 * 0.3);
                for (at, place) in places.iter_mut().enumerate() {
                    if triangle * 4 + at == deepest {
                        place.0 = 0.05;
                    }
                }
                patches.add(Vec3::Y, places);
            }
            let contacts = patches.contacts();
            assert_eq!(contacts.len(), 1);
            assert_eq!(contacts[0].gap, 0.05, "{deepest}");
        }
    }

    /// Measured at the foot of a rock on Snowtop: the floor is only the seventh direction there,
    /// and a falling player goes on through it for one tick.
    #[test]
    fn only_the_six_nearest_directions_count() {
        let around = |count: usize, floor: f32| {
            let mut contacts: Vec<_> = (0..count)
                .map(|i| {
                    contact(
                        Quat::from_rotation_y(i as f32) * up(60.0),
                        0.1 + 0.001 * i as f32,
                    )
                })
                .collect();
            contacts.push(contact(Vec3::Y, floor));
            let solved = in_the_solver(&contacts);
            assert_eq!(solved.len(), (count + 1).min(DIRECTIONS));
            solved.iter().any(|(number, _)| *number == count)
        };
        assert!(around(5, 0.2));
        assert!(!around(6, 0.2));
        assert!(around(6, 0.1025));
    }

    #[test]
    fn nearly_the_same_directions_are_one_to_the_solver() {
        let solve = |degrees| {
            let contacts = [contact(up(0.0), 0.01), contact(up(degrees), 0.02)];
            in_the_solver(&contacts)[1]
                .1
                .angle_between(Vec3::Y)
                .to_degrees()
        };
        assert!(solve(2.0) < 0.1);
        assert!((solve(3.0) - 3.0).abs() < 0.1);
    }

    #[test]
    fn the_ball_only_touches_the_nearest_of_similar_triangles() {
        let contacts = [(0.0, 0.03), (4.0, 0.01), (20.0, 0.02)];
        let contacts = contacts.map(|(degrees, gap)| contact(up(degrees), gap));
        let nearest = nearest_of_each_direction(contacts.to_vec());
        assert_eq!(
            nearest.iter().map(|c| c.gap).collect::<Vec<_>>(),
            [0.01, 0.02]
        );
    }
}
