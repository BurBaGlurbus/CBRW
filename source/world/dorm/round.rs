//! What a round changes in the dorm. In Lights Out all lamps go out, and a clock takes the
//! place of the ready button (`Dorm.Start` `0x11BEED0`).

use super::{AMBIENT, SurfaceMaterial};
use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::{
    controller::FpsCamera,
    net::{round::Round, tables::ModeKind},
    online::Online,
};
use serde::Deserialize;

/// Ambient light in the dark against the one with the lights on. The original changes the grey
/// from 0.7735849 to 0.09 in gamma space; this is the same ratio in linear light.
const DARK_SHARE: f32 = 0.0088;
/// The fog of the dorm is black, grows with the square of the distance and has a density of
/// 0.1 in gamma space. For black fog, √2.2 times the density does the same in linear light.
const FOG_DENSITY: f32 = 0.1483;

/// What switches a thing in the dorm on and off.
#[derive(Component, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Role {
    /// It is always there.
    Room,
    /// One of `LightsManager.lights`, which go out together.
    Lamp,
    /// The ready button is away in Lights Out.
    Button,
    /// The clock is only there in Lights Out.
    Clock,
}

impl Role {
    fn is_there(self, round: Option<&Round>) -> bool {
        let is_lights_out = round.is_some_and(|round| round.mode.kind == ModeKind::LightsOut);
        match self {
            Self::Room => true,
            Self::Lamp => !is_dark(round),
            Self::Button => !is_lights_out,
            Self::Clock => is_lights_out,
        }
    }
}

fn is_dark(round: Option<&Round>) -> bool {
    round.is_some_and(|round| round.facts().dark)
}

/// Shows what belongs to the current round.
pub(super) fn dress(
    mut commands: Commands,
    online: Option<Res<Online>>,
    mut looks: Query<(&Role, &mut Visibility)>,
    bodies: Query<(Entity, &Role, Has<ColliderDisabled>), With<Collider>>,
) {
    let round = online.as_deref().and_then(Online::round);
    for (role, mut visibility) in &mut looks {
        visibility.set_if_neq(match role.is_there(round) {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        });
    }
    for (body, role, is_away) in &bodies {
        match (role.is_there(round), is_away) {
            (false, false) => {
                commands.entity(body).insert(ColliderDisabled);
            }
            (true, true) => {
                commands.entity(body).remove::<ColliderDisabled>();
            }
            _ => {}
        }
    }
}

/// The rest of `GameModeLights.ToggleLights` `0xD69280`: ambient light and fog. The light that
/// the door and the ceiling lamps throw on the walls next to them goes out as well.
pub(super) fn darken(
    mut commands: Commands,
    online: Option<Res<Online>>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut surfaces: ResMut<Assets<SurfaceMaterial>>,
    cameras: Query<(Entity, Has<DistanceFog>), With<FpsCamera>>,
) {
    let is_dark = is_dark(online.as_deref().and_then(Online::round));
    for (camera, has_fog) in &cameras {
        match (is_dark, has_fog) {
            (true, false) => {
                commands.entity(camera).insert(DistanceFog {
                    color: Color::BLACK,
                    falloff: FogFalloff::ExponentialSquared {
                        density: FOG_DENSITY,
                    },
                    ..default()
                });
            }
            (false, true) => {
                commands.entity(camera).remove::<DistanceFog>();
            }
            _ => {}
        }
    }
    let brightness = AMBIENT * if is_dark { DARK_SHARE } else { 1.0 };
    if ambient.brightness != brightness {
        ambient.brightness = brightness;
        for (_, surface) in surfaces.iter_mut() {
            surface.extension.spill = if is_dark { 0.0 } else { 1.0 };
        }
    }
}
