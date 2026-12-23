//! What a round changes in the dorm. In Lights Out all lamps go out, and a clock takes the
//! place of the ready button (`Dorm.Start` `0x11BEED0`).

use super::{AMBIENT, DormEntity};
use crate::light::{self, Fog};
use avian3d::prelude::*;
use bevy::prelude::*;
use fps_controller::{
    net::{round::Round, tables::ModeKind},
    online::Online,
};
use serde::Deserialize;

/// The grey of the ambient light while the lights are out (`GameModeLights.ToggleLights`
/// `0xD69280`), and the fog, which is only there then.
const DARK: f32 = 0.09;
const FOG: Fog = Fog {
    color: Vec3::ZERO,
    density: 0.1,
};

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

/// Ambient light and fog. The lamps themselves have their [`Role`].
pub(super) fn darken(
    mut commands: Commands,
    online: Option<Res<Online>>,
    mut ambient: ResMut<GlobalAmbientLight>,
    fogs: Query<Entity, (With<Fog>, With<DormEntity>)>,
) {
    let is_dark = is_dark(online.as_deref().and_then(Online::round));
    let wanted = light::ambient(Vec3::splat(if is_dark { DARK } else { AMBIENT }));
    if ambient.color == wanted.color {
        return;
    }
    *ambient = wanted;
    for fog in &fogs {
        commands.entity(fog).despawn();
    }
    if is_dark {
        commands.spawn((DormEntity, FOG));
    }
}
