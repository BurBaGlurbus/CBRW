//! Names over the heads of those whom this player looks at (`RevealPlayerNames`,
//! `DisplayNameUI`).

use super::{
    Backstage,
    players::{Doll, PoseDolls},
};
use crate::{
    lobby::{hud::Every, is_online},
    ui::{
        caption::{Caption, Opacity},
        writing::{Writing, WritingSystems},
    },
};
use avian3d::prelude::*;
use bevy::{camera::visibility::NoFrustumCulling, prelude::*};
use fps_controller::{
    controller::{FpsCamera, MovementEvents, PLAYERS},
    net::tables::ModeKind,
    online::{
        Online,
        others::{OtherPlayer, OtherPlayerModel},
    },
    settings::GameSettings,
};

/// Seconds between two looks, and how long a name stays after a look.
const LOOKS: f32 = 0.25;
const SHOWN: f32 = 1.0;
/// Seconds in which it appears and disappears.
const FADE: f32 = 0.2;
/// The look is a ball that flies so far, in the dark only a few metres. Walls do not stop it.
const THICKNESS: f32 = 3.0;
const FAR: f32 = 200.0;
const FAR_IN_THE_DARK: f32 = 7.0;
/// Size of the letters, width of the box, and its height above the point over the head.
pub(super) const SIZE: f32 = 0.408;
pub(super) const WIDTH: f32 = 3.97;
pub(super) const ABOVE: f32 = 0.027;

/// The name of the player on whose body it hangs.
#[derive(Component)]
struct NameTag {
    left: f32,
}

fn make(mut commands: Commands, players: Query<Entity, Added<OtherPlayer>>) {
    for player in &players {
        commands.spawn((
            NameTag { left: 0.0 },
            Writing::new(Caption::new("", SIZE, Color::WHITE).cut(WIDTH)),
            Opacity(0.0),
            ChildOf(player),
        ));
    }
}

/// Texts get ready before the first one shows.
fn rehearse(mut commands: Commands, stages: Query<Entity, Added<Backstage>>) {
    for stage in &stages {
        let text = Writing::new(Caption::new("0", SIZE, Color::WHITE));
        commands.spawn((text, NoFrustumCulling, ChildOf(stage)));
    }
}

/// `RevealPlayerNames.SlowUpdate` `0x17F03F0`.
fn reveal(
    time: Res<Time>,
    online: Res<Online>,
    mut looks: Local<Option<Every>>,
    space: SpatialQuery,
    cameras: Query<&GlobalTransform, With<FpsCamera>>,
    players: Query<&Children, With<OtherPlayer>>,
    mut tags: Query<&mut NameTag>,
) {
    let looks = looks.get_or_insert(Every::after(LOOKS));
    let (Some(round), Some(camera)) = (online.round(), cameras.iter().next()) else {
        return;
    };
    if !looks.is_due(time.delta_secs()) {
        return;
    }
    let distance = if round.mode.kind == ModeKind::LightsOut {
        FAR_IN_THE_DARK
    } else {
        FAR
    };
    let hits = space.shape_hits(
        &Collider::sphere(THICKNESS),
        camera.translation(),
        Quat::IDENTITY,
        camera.forward(),
        u32::MAX,
        &ShapeCastConfig::from_max_distance(distance),
        &SpatialQueryFilter::from_mask(PLAYERS.memberships),
    );
    for hit in hits {
        let children = players.get(hit.entity).into_iter().flatten();
        let mut tags = tags.iter_many_mut(children);
        while let Some(tag) = tags.fetch_next() {
            if let Ok(mut tag) = tag {
                tag.left = SHOWN;
            }
        }
    }
}

type Tag<'a> = (
    &'a ChildOf,
    &'a mut NameTag,
    &'a mut Transform,
    &'a mut Visibility,
    &'a mut Opacity,
    &'a mut Writing,
);

fn place(
    (time, online, settings): (Res<Time>, Res<Online>, Res<GameSettings>),
    cameras: Query<&Transform, (With<FpsCamera>, Without<NameTag>)>,
    bodies: Query<(&OtherPlayer, &Transform, &Children), Without<NameTag>>,
    dolls: Query<&Doll, With<OtherPlayerModel>>,
    mut tags: Query<Tag>,
) {
    let (Some(round), Some(camera)) = (online.round(), cameras.iter().next()) else {
        return;
    };
    let seconds = time.delta_secs();
    for (above, mut tag, mut transform, mut visibility, mut opacity, mut writing) in &mut tags {
        let Ok((id, body, children)) = bodies.get(above.parent()) else {
            continue;
        };
        let Some(player) = round.player(id.0) else {
            continue;
        };
        let doll = children.iter().find_map(|child| dolls.get(child).ok());
        let Some(doll) = doll.filter(|_| player.alive) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        let goal = if tag.left > 0.0 { 1.0 } else { 0.0 };
        tag.left -= seconds;
        let step = seconds / FADE;
        opacity.set_if_neq(Opacity(opacity.0 + (goal - opacity.0).clamp(-step, step)));
        if opacity.0 <= 0.0 {
            continue;
        }
        // Hidden by the player, or by the one at this computer (`DisplayNameUI`).
        let name = if player.streamer_mode || settings.streamer_mode {
            String::new()
        } else {
            online.link().name(id.0)
        };
        Writing::set_text(&mut writing, &format!("#{} {name}", player.number));
        // It turns to the camera on all axes (`LookAtPlayer.Update` `0x10D6490`).
        let place = doll.crest + Vec3::Y * ABOVE;
        *transform = Transform::from_translation(place - body.translation)
            .looking_to(place - camera.translation, Vec3::Y);
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Update, (make, reveal, rehearse).run_if(is_online))
        .add_systems(
            PostUpdate,
            place
                .after(PoseDolls)
                .after(MovementEvents)
                .before(WritingSystems)
                .run_if(is_online),
        );
}
