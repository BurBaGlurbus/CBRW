//! The other players as this one sees them: they walk, jump and swing like those of the
//! original, look at each other, hold their items and wear the colours of a mode. Nothing of
//! this is sent, every client works it out from places, views and a few events.

use super::{
    Backstage,
    eyes::Eyes,
    held::Hold,
    jaw::Jaw,
    models::{Joint, Models, Part, Puppet, Workshop},
    moves::{Moves, Senses},
    outline::{Line, Lines},
    skeleton::Skeleton,
    wardrobe::{Clothes, Dyes},
};
use crate::lobby::is_online;
use bevy::prelude::*;
use fps_controller::{
    controller::{FpsCamera, FpsController},
    net::{
        client::News,
        convert::vector,
        items::{Slot, item},
        outfit::Worn,
        packet::PlayerId,
        round::{Effect, Player, Round},
        tables::ModeKind,
    },
    online::{
        Online, OnlineNews,
        aim::Bones,
        others::{Footing, OtherPlayerModel},
        own::Absent,
    },
};
use std::collections::HashMap;

/// `PlayerEyes`: metres and degrees.
const SIGHT: f32 = 30.0;
const WIDEST_GLANCE: f32 = 70.0;
/// The object "Head" of this player's own body, above its middle.
pub const OWN_FACE: Vec3 = Vec3::new(0.0, 0.911, 0.0);

/// The middle of the ball that feels the ground, seen from the bone "Toe". [SA2 #699, #700]
const SOLE: Vec3 = Vec3::new(0.0, 0.0411, -0.0161);

/// `PlayerCustomization.HatOutline` `0x144AF60` and the outlines of the roles. The skin "shirt"
/// lies below the clothes and only lends its outline.
const OUTLINED: [&str; 2] = ["shirt", "trousers"];

/// Dodgeball dresses whoever stands so far from the middle (`DodgeballTeamToClothesTrigger`).
const SIDE: std::ops::Range<f32> = 2.0..39.0;

/// The figure of one player. It hangs on the entity with [`OtherPlayerModel`].
#[derive(Component)]
pub struct Doll {
    puppet: Puppet,
    moves: Moves,
    hold: Hold,
    eyes: Eyes,
    jaw: Jaw,
    clothes: Clothes,
    team: Option<usize>,
    /// What the player is known to wear.
    outfit: Option<Vec<Worn>>,
    /// The outline that is there now.
    line: Option<(Line, Vec<Entity>)>,
    /// Places in the world: the mouth, which others look at, the point below the name, and the
    /// soles.
    face: Vec3,
    pub crest: Vec3,
    pub feet: Option<[Vec3; 2]>,
}

impl Doll {
    fn new(models: &Models, commands: &mut Commands, on: Entity) -> Self {
        let player = &models.player;
        let puppet = models.build(player, commands, on);
        let clothes = Clothes::new(models, &puppet, commands);
        for thing in &player.things {
            models.hang(&thing.parts, commands, puppet.nodes[thing.node]);
        }
        Self {
            puppet,
            moves: Moves::default(),
            hold: Hold::new(models),
            eyes: Eyes::new(SIGHT, WIDEST_GLANCE),
            jaw: Jaw::default(),
            clothes,
            team: None,
            outfit: None,
            line: None,
            face: Vec3::ZERO,
            crest: Vec3::ZERO,
            feet: None,
        }
    }

    fn dress(
        &mut self,
        outfit: Option<&[Worn]>,
        models: &Models,
        commands: &mut Commands,
        dyes: &mut Dyes,
    ) {
        if let Some(outfit) = outfit.filter(|_| outfit != self.outfit.as_deref()) {
            self.outfit = Some(outfit.to_vec());
            self.clothes
                .change(outfit, models, &self.puppet, commands, dyes);
        }
    }

    /// The clothes stay as they are once a team is known.
    fn join(
        &mut self,
        team: Option<usize>,
        mode: ModeKind,
        models: &Models,
        commands: &mut Commands,
        dyes: &mut Dyes,
    ) {
        if team.is_none() || team == self.team {
            return;
        }
        self.team = team;
        if let Some(clothes) = team.and_then(|team| models.clothes(mode, team)) {
            self.clothes.join(clothes, commands, dyes);
        }
    }

    fn outline(&mut self, wanted: Option<&Line>, models: &Models, commands: &mut Commands) {
        if self.line.as_ref().map(|(line, _)| line) == wanted {
            return;
        }
        for mesh in self.line.take().into_iter().flat_map(|(_, meshes)| meshes) {
            commands.entity(mesh).despawn();
        }
        self.line = wanted.map(|line| {
            let mut meshes = Vec::new();
            for skin in OUTLINED.iter().filter_map(|name| models.player.skin(name)) {
                for look in line.looks() {
                    let paint = |_: &Part, mesh: &mut EntityCommands| {
                        mesh.insert(look.clone());
                    };
                    meshes.extend(models.dress(skin, &self.puppet, commands, paint));
                }
            }
            (line.clone(), meshes)
        });
    }
}

/// Gives a figure to everybody who has none.
fn make_dolls(
    mut commands: Commands,
    workshop: Res<Workshop>,
    bare: Query<Entity, (With<OtherPlayerModel>, Without<Doll>)>,
) {
    let Some(models) = workshop.models() else {
        return;
    };
    for entity in &bare {
        let doll = Doll::new(models, &mut commands, entity);
        let bones = Bones::find(|bone| Some(doll.puppet.nodes[models.player.node(bone)?]));
        commands.entity(entity).insert(doll);
        if let Some(bones) = bones {
            commands.entity(entity).insert(bones);
        }
    }
}

/// Figures and their outlines get ready before the first player comes.
fn rehearse(
    mut commands: Commands,
    workshop: Res<Workshop>,
    lines: Res<Lines>,
    stages: Query<Entity, Added<Backstage>>,
) {
    let Some(models) = workshop.models() else {
        return;
    };
    for stage in &stages {
        let mut doll = Doll::new(models, &mut commands, stage);
        doll.outline(Some(&lines.role), models, &mut commands);
    }
}

/// Punches and swings (`OnlinePlayerMovement.SetAnimation` `0xAE74D0`).
fn swing_arms(
    mut news: MessageReader<OnlineNews>,
    mut dolls: Query<(&OtherPlayerModel, &mut Doll)>,
) {
    for OnlineNews(news) in news.read() {
        let (who, speed) = match *news {
            News::Round(Effect::Swung { player, speed }) => (player, speed),
            News::Round(Effect::ItemUsed {
                player,
                item: number,
                ..
            }) => match item(number) {
                // Guns move no arm.
                Some(item) if matches!(item.slot, Slot::Melee | Slot::Throwable) => {
                    (player, item.uses_per_minute / 60.0)
                }
                _ => continue,
            },
            _ => continue,
        };
        for (model, mut doll) in &mut dolls {
            if model.0 == who {
                doll.moves.swing(speed);
                doll.hold.swing();
            }
        }
    }
}

/// The team that a player's clothes show.
fn team_of(id: PlayerId, player: &Player, round: &Round) -> Option<usize> {
    match round.mode.kind {
        ModeKind::TileDrive => {
            let team = round.facts().teams.get(&id)?;
            usize::try_from(*team).ok()
        }
        // The second pair of clothes is the red one.
        ModeKind::DodgeBall => {
            let side = player.body.position.z;
            SIDE.contains(&side.abs())
                .then_some(usize::from(side < 0.0))
        }
        _ => None,
    }
}

/// Clothes, outlines and the crown.
fn show_roles(
    mut commands: Commands,
    online: Res<Online>,
    workshop: Res<Workshop>,
    lines: Res<Lines>,
    mut dyes: ResMut<Dyes>,
    mut dolls: Query<(&OtherPlayerModel, &mut Doll)>,
    mut nodes: Query<&mut Visibility, With<Joint>>,
) {
    let (Some(round), Some(models)) = (online.round(), workshop.models()) else {
        return;
    };
    let mode = round.mode.kind;
    for (model, mut doll) in &mut dolls {
        let Some(player) = round.player(model.0) else {
            continue;
        };
        let outfit = online.client().outfit(model.0);
        doll.dress(outfit, models, &mut commands, &mut dyes);
        if doll.team.is_none() || mode == ModeKind::TileDrive {
            let team = team_of(model.0, player, round);
            doll.join(team, mode, models, &mut commands, &mut dyes);
        }
        let is_marked = round.facts().marked.contains(&model.0);
        let line = match mode {
            ModeKind::Tag | ModeKind::BombTag | ModeKind::HideAndSeek => Some(&lines.role),
            ModeKind::HatKing => Some(&lines.crown),
            _ => None,
        };
        doll.outline(line.filter(|_| is_marked), models, &mut commands);
        for thing in &models.player.things {
            if let Ok(mut visibility) = nodes.get_mut(doll.puppet.nodes[thing.node]) {
                let is_shown = is_marked && mode == ModeKind::HatKing;
                visibility.set_if_neq(if is_shown {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                });
            }
        }
    }
}

type OwnBody<'w, 's> =
    Query<'w, 's, &'static Transform, (With<FpsController>, Without<Absent>, Without<Joint>)>;
type Bodies<'w, 's> = Query<'w, 's, (&'static Transform, &'static Footing), Without<Joint>>;
type Dolls<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static OtherPlayerModel,
        &'static ChildOf,
        &'static Transform,
        &'static mut Doll,
    ),
    Without<Joint>,
>;

/// Puts all figures into their pose for this frame.
fn pose_dolls(
    mut commands: Commands,
    (time, online, workshop): (Res<Time>, Res<Online>, Res<Workshop>),
    own: OwnBody,
    cameras: Query<&GlobalTransform, With<FpsCamera>>,
    bodies: Bodies,
    mut dolls: Dolls,
    mut joints: Query<(&mut Transform, &mut Visibility), With<Joint>>,
) {
    let (Some(round), Some(models)) = (online.round(), workshop.models()) else {
        return;
    };
    let Some(avatar) = &models.player.avatar else {
        return;
    };
    let seconds = time.delta_secs();
    let camera = cameras.iter().next().map(GlobalTransform::translation);
    // Everybody's place and face, as they were a frame ago.
    let mut faces: HashMap<PlayerId, (Vec3, Vec3)> = HashMap::new();
    if let Some(own) = own.iter().next() {
        let place = own.translation;
        faces.insert(online.me(), (place, place + OWN_FACE));
    }
    for (_, model, above, _, doll) in &dolls {
        if let Ok((body, _)) = bodies.get(above.parent()) {
            faces.insert(model.0, (body.translation, doll.face));
        }
    }
    // The dead still draw the eyes of others to the place where they have died.
    for (id, player) in round.players().filter(|(_, player)| !player.alive) {
        let place = vector(player.body.position);
        faces.insert(id, (place, place + OWN_FACE));
    }
    let node = |name: &str| models.player.node(name);
    let (head, mouth, crest) = (node("Head"), node("Jaw_upper"), node("NamePosition"));
    let eyes: Vec<usize> = ["Eye.L", "Eye.R"].into_iter().filter_map(node).collect();
    let toes = node("Toe.L").zip(node("Toe.R"));

    for (entity, model, above, turn, mut doll) in &mut dolls {
        let Some(player) = round.player(model.0).filter(|player| player.alive) else {
            continue;
        };
        let Ok((body, footing)) = bodies.get(above.parent()) else {
            continue;
        };
        let doll = &mut *doll;
        // Where the figure stands in the world. It has the size of the world.
        let place = body.mul_transform(*turn);
        let back = place.rotation.inverse();

        let velocity = player.body.rotation.inverse() * player.body.velocity;
        let senses = Senses {
            is_grounded: footing.is_grounded,
            is_jumping: footing.is_jumping,
            is_crouching: player.crouching,
            velocity: Vec2::new(velocity.x, velocity.z),
            speed: player.body.speed,
        };
        let motions = &models.player.motions;
        doll.moves.step(seconds, &senses, motions);
        let mut skeleton = Skeleton::new(&models.player);
        skeleton.stand(avatar, &doll.moves.pose(motions));
        skeleton.bend(avatar, player.body.pitch);
        doll.clothes.fit.lift(&models.player, &mut skeleton.places);
        doll.hold.follow(player.item, models, &mut commands, entity);
        doll.hold
            .step(seconds, player.body.pitch, models, &mut skeleton);
        let now = time.elapsed_secs_f64();
        let jaw = doll.jaw.step(seconds, now, online.voice(), model.0);
        if let Some(angle) = jaw.filter(|_| round.rules().proximity_chat) {
            skeleton.open_mouth(angle);
        }

        let others = faces.iter().filter(|(id, _)| **id != model.0);
        let others = others.map(|(id, (place, _))| (*id, *place));
        doll.eyes.choose(seconds, body.translation, camera, others);
        let target = doll.eyes.target().and_then(|target| faces.get(&target));
        if let (Some((_, face)), Some(head)) = (target, head) {
            let target = back * (face - place.translation);
            doll.eyes.turn(&mut skeleton, head, &eyes, target);
        }

        let outside = |node: Option<usize>| {
            let node = node.map_or(Vec3::ZERO, |node| skeleton.whole(node).translation);
            place.transform_point(node)
        };
        doll.face = outside(mouth);
        doll.crest = outside(crest);
        doll.feet =
            toes.map(|(left, right)| [left, right].map(|toe| place * skeleton.whole(toe) * SOLE));
        for (&node, place) in doll.puppet.nodes.iter().zip(&skeleton.places) {
            if let Ok((mut transform, _)) = joints.get_mut(node) {
                *transform = *place;
            }
        }
        if let Some((item, place)) = doll.hold.shown()
            && let Ok((mut transform, mut visibility)) = joints.get_mut(item)
        {
            *transform = place;
            visibility.set_if_neq(Visibility::Inherited);
        }
    }
}

/// When the figures have their poses for a frame, before anything reads where they are.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct PoseDolls;

pub fn install(app: &mut App) {
    app.add_systems(
        Update,
        (
            rehearse,
            (make_dolls, ApplyDeferred, (swing_arms, show_roles)).chain(),
        )
            .run_if(is_online),
    )
    .add_systems(
        PostUpdate,
        pose_dolls
            .in_set(PoseDolls)
            .before(TransformSystems::Propagate)
            .run_if(is_online),
    );
}
