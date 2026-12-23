//! The bodies of items that lie on the map. They are loose, and every player's computer moves
//! its own copy, like in the original. What is left of players rolls in the same way.

use super::map::Volume;
use crate::controller::ITEMS;
use crate::net::items::{
    BAT, BOMB, DOUBLE_BARREL, KATANA, KNIFE, PIPE, PISTOL, REVOLVER, RIFLE, SNOWBALL, STICK,
};
use avian3d::prelude::*;
use bevy::prelude::*;
use std::f32::consts::PI;
use std::sync::LazyLock;

/// The material "Item", which counts more than that of the ground.
const FRICTION: f32 = 0.6;
/// `Rigidbody.angularDrag`, and Unity's limit in radians per second.
const SPIN_DRAG: f32 = 0.05;
pub(super) const FASTEST_SPIN: f32 = 7.0;

/// The collider and the mass of an item's prefab.
struct Body {
    volume: Volume,
    density: f32,
    /// Has the material "Item". The rest slides like everything in the maps.
    is_rough: bool,
}

/// A box in metres, seen from the item's own position and in Bevy's axes.
fn block(mass: f32, center: [f32; 3], size: [f32; 3]) -> Body {
    let (center, size) = (Vec3::from_array(center), Vec3::from_array(size));
    Body {
        volume: Volume::block(center, Quat::IDENTITY, size),
        density: mass / size.element_product(),
        is_rough: true,
    }
}

fn smooth(body: Body) -> Body {
    Body {
        is_rough: false,
        ..body
    }
}

/// The prefabs of `ItemData`, with the size of their roots.
fn body(item: i32) -> Option<Body> {
    Some(match item {
        RIFLE => block(15.0, [0.0023, -0.0807, 0.3563], [0.1224, 0.6728, 2.0821]),
        PISTOL => block(7.0, [0.0009, -0.042, 0.0942], [0.1017, 0.3405, 0.5011]),
        REVOLVER => smooth(block(7.0, [0.0, 0.0624, 0.3118], [0.1178, 0.393, 0.794])),
        DOUBLE_BARREL => block(10.0, [0.0, -0.1039, 0.3804], [0.2319, 0.5377, 1.9864]),
        BAT => block(10.0, [0.0, 0.8421, 0.0], [0.195, 2.2851, 0.2]),
        BOMB => {
            const RADIUS: f32 = 0.4156;
            Body {
                volume: Volume::ball(Vec3::new(0.0, 0.1142, -0.0011), RADIUS),
                density: 5.0 / (4.0 / 3.0 * PI * RADIUS.powi(3)),
                is_rough: false,
            }
        }
        KATANA => block(10.0, [0.0, 0.912, 0.0814], [0.1488, 2.5634, 0.4272]),
        KNIFE => smooth(block(
            5.0,
            [0.0003, 0.2506, 0.0121],
            [0.0482, 0.9385, 0.1595],
        )),
        PIPE => block(10.0, [0.0016, 0.6267, -0.0202], [0.2138, 2.1983, 0.2367]),
        // It really has the box of the revolver.
        SNOWBALL => smooth(block(7.0, [0.0, 0.078, 0.3897], [0.1472, 0.4913, 0.9925])),
        STICK => block(5.0, [0.0144, 0.8873, -0.0022], [0.162, 2.497, 0.123]),
        // Milk, Pizza Steve and the grenade.
        11 => block(5.0, [0.0, 0.0011, 0.0], [0.3462, 0.6901, 0.3462]),
        12 => block(10.0, [-0.0224, -0.114, -0.007], [1.0505, 1.3063, 0.4424]),
        13 => block(10.0, [-0.0002, 0.0798, 0.0157], [0.2764, 0.448, 0.3048]),
        _ => return None,
    })
}

static BODIES: LazyLock<Vec<Body>> = LazyLock::new(|| (0..).map_while(body).collect());

fn of(item: i32) -> Option<&'static Body> {
    BODIES.get(usize::try_from(item).ok()?)
}

/// What a look can meet.
pub(super) fn volume(item: i32) -> Option<&'static Volume> {
    of(item).map(|body| &body.volume)
}

fn surface(friction: f32, rule: CoefficientCombine) -> (Friction, Restitution) {
    (
        Friction::new(friction).with_combine_rule(rule),
        Restitution::ZERO.with_combine_rule(rule),
    )
}

/// Something that falls, rolls and lies, with the material "Item".
pub fn rolling() -> impl Bundle {
    (
        RigidBody::Dynamic,
        surface(FRICTION, CoefficientCombine::Max),
        AngularDamping(SPIN_DRAG),
        MaxAngularSpeed(FASTEST_SPIN),
    )
}

/// Lets an item fall, roll and lie. Players walk through it.
pub(super) fn loosen(entity: &mut EntityCommands, item: i32) {
    let Some(body) = of(item) else {
        return;
    };
    entity.insert((
        rolling(),
        body.volume.solid(),
        ColliderDensity(body.density),
        ITEMS,
    ));
    if !body.is_rough {
        entity.insert(surface(0.0, CoefficientCombine::Min));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::items::ITEMS;

    #[test]
    fn every_item_has_a_body() {
        assert_eq!(BODIES.len(), ITEMS.len());
        for (body, item) in BODIES.iter().zip(&ITEMS) {
            let mass = body.volume.solid().mass_properties(body.density).mass;
            assert!((5.0..=15.0).contains(&mass), "{}: {mass} kg", item.name);
        }
    }
}
