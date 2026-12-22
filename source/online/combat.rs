//! This player's fists, blades, bullets and snowballs. Whoever attacks finds out who was
//! hit (`PunchPlayers`, `ItemMelee`, `ItemGun`, `ThrownSnowball`), the host passes it on,
//! and the victim's own game takes the health away.

use super::aim::{Eyes, Sight, Strike, Target};
use super::controls::Controls;
use super::map::Path;
use super::own::Absent;
use super::{Online, OnlineNews, SceneThing};
use crate::controller::{FpsController, gun_shake, push_shake};
use crate::net::client::News;
use crate::net::convert::{rotation, vector};
use crate::net::items::{HeldItem, Item, SNOWBALL, Slot};
use crate::net::packet::PlayerId;
use crate::net::round::{Effect, Round};
use avian3d::prelude::TransformInterpolation;
use bevy::prelude::*;

/// `PunchPlayers.Punch` `0xCEB020`: a ray, then a ball.
const PUNCH_REACH: f32 = 2.5;
const PUNCH_RADIUS: f32 = 1.3;
/// `ItemMelee.TryUse` `0x14191A0`: the share of a swing after which the blade arrives, and
/// the ball that looks for somebody next to the aim.
const SWING_SHARE: f32 = 0.17;
const SWING_RADIUS: f32 = 1.5;
/// How far the game looks for the place that somebody aims at.
const AIM_REACH: f32 = 5000.0;
/// `ThrownSnowball.SetProjectile` `0x172FF00`.
const SNOWBALL_SPEED: f32 = 100.0;
const SNOWBALL_FALL: f32 = 50.0;
const SNOWBALL_RADIUS: f32 = 0.3034;
/// The ground does not stop a snowball right after it was thrown.
const SNOWBALL_START: f32 = 0.02;
/// Not from the original: whoever throws into the void gets rid of the ball.
const SNOWBALL_LIFE: f32 = 10.0;
/// Where a snowball leaves the hand: from the camera for this player, from the position that
/// is sent for everybody else (the item's `gunTip` in the two prefabs).
const OWN_HAND: Vec3 = Vec3::new(0.34, -0.44, -0.98);
const OTHER_HAND: Vec3 = Vec3::new(0.337, 0.803, -0.478);
/// `GunComponent.cameraShake`.
const WEAPON_SHAKE: f32 = 1.0;
const SNOWBALL_SHAKE: f32 = 1.4;

/// What attacks look and sound like. Everything is in Bevy's axes.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum CombatCue {
    /// This player punches, whether somebody is there or not.
    Punched,
    /// This player swings or shoots. A snowball only leaves the hand with
    /// [`CombatCue::Thrown`].
    Used { item: i32 },
    /// This player's weapon has met a wall or a body.
    Struck {
        item: i32,
        place: Vec3,
        normal: Vec3,
    },
    /// This player has hurt somebody, and the number floats up from there.
    Hurt { place: Vec3, damage: i32 },
    /// Somebody's snowball flies.
    Thrown { player: PlayerId, place: Vec3 },
    /// Somebody's snowball has burst.
    Burst { place: Vec3 },
}

/// A blade on its way.
#[derive(Resource, Debug, Default)]
pub(super) struct Swing(Option<(HeldItem, f32)>);

impl Swing {
    /// The weapon that arrives in this frame.
    fn advance(&mut self, seconds: f32) -> Option<HeldItem> {
        let (held, left) = self.0.as_mut()?;
        *left -= seconds;
        let arrived = (*left <= 0.0).then_some(*held);
        if arrived.is_some() {
            self.0 = None;
        }
        arrived
    }
}

/// A click attacks with whatever is in the hand.
pub(super) fn attack(
    time: Res<Time>,
    controls: Controls,
    eyes: Eyes,
    sight: Sight,
    mut online: ResMut<Online>,
    mut swing: ResMut<Swing>,
    mut cues: MessageWriter<CombatCue>,
) {
    let Some(eyes) = eyes.view() else {
        swing.0 = None;
        return;
    };
    let mut attacker = Attacker {
        eyes,
        sight: &sight,
        online: &mut online,
        cues: &mut cues,
    };
    if let Some(held) = swing.advance(time.delta_secs()) {
        attacker.strike(held);
    }
    if !controls.hit(controls.keys().left_click) {
        return;
    }
    let client = attacker.online.client();
    if client.hands().held().is_none() {
        attacker.punch();
    } else if let Some((held, kind)) = client.ready_item() {
        match kind.slot {
            Slot::Melee if attacker.swing() => {
                let period = kind.period() as f32;
                swing.0 = Some((held, period * SWING_SHARE));
            }
            Slot::Throwable => attacker.throw(),
            Slot::Primary | Slot::Secondary => attacker.shoot(held, kind),
            Slot::Melee | Slot::Other => {}
        }
    }
}

struct Attacker<'a, 'w, 's, 'c> {
    eyes: Transform,
    sight: &'a Sight<'w, 's>,
    online: &'a mut Online,
    cues: &'a mut MessageWriter<'c, CombatCue>,
}

impl Attacker<'_, '_, '_, '_> {
    fn path(&self, length: f32, thickness: f32) -> Path {
        Path {
            from: self.eyes.translation,
            direction: self.eyes.forward(),
            length,
            thickness,
        }
    }

    fn first(&self, length: f32, thickness: f32) -> Option<Strike> {
        let round = self.online.round()?;
        self.sight.first(round, self.path(length, thickness), None)
    }

    fn punch(&mut self) {
        let target = self
            .sight
            .first_body(self.path(PUNCH_REACH, 0.0))
            .or_else(|| self.sight.first_body(self.path(PUNCH_REACH, PUNCH_RADIUS)));
        let forward = vector(*self.eyes.forward());
        if self
            .online
            .act(|client, link| client.punch(link, target, forward))
        {
            self.cues.write(CombatCue::Punched);
        }
    }

    /// The others hear of a swing before anybody is hit.
    fn swing(&mut self) -> bool {
        let forward = vector(*self.eyes.forward());
        let used = self
            .online
            .act(|client, link| client.use_item(link, forward));
        if let Some(held) = used {
            self.cues.write(CombatCue::Used { item: held.item });
        }
        used.is_some()
    }

    /// The blade arrives (`0x141BD20`).
    fn strike(&mut self, held: HeldItem) {
        let Some(kind) = crate::net::items::item(held.item) else {
            return;
        };
        let strike = self
            .first(kind.reach(), 0.0)
            .or_else(|| self.first(kind.reach(), SWING_RADIUS));
        // From the victim to the attacker, but nobody is pushed upwards.
        let back = -*self.eyes.forward();
        let direction = if back.y > 0.0 {
            back.with_y(0.0).normalize_or_zero()
        } else {
            back
        };
        self.hit(strike, held, kind, |_| direction);
    }

    /// `ItemGun.TryUse` `0x118C560`: the hit is reported before the shot.
    fn shoot(&mut self, held: HeldItem, kind: Item) {
        let strike = self.first(kind.reach(), 0.0);
        let aim = self.aimed_at();
        self.hit(strike, held, kind, |strike| strike.normal);
        if self
            .online
            .act(|client, link| client.use_item(link, aim))
            .is_some()
        {
            self.cues.write(CombatCue::Used { item: held.item });
        }
    }

    /// The ball flies when the host has given it a number.
    fn throw(&mut self) {
        let aim = self.aimed_at();
        self.online.act(|client, link| client.use_item(link, aim));
    }

    /// The first thing under the crosshair, in the packets' axes.
    fn aimed_at(&self) -> Vec3 {
        let ahead = self.eyes.translation + self.eyes.forward() * AIM_REACH;
        vector(
            self.first(AIM_REACH, 0.0)
                .map_or(ahead, |strike| strike.place),
        )
    }

    fn hit(
        &mut self,
        strike: Option<Strike>,
        held: HeldItem,
        kind: Item,
        direction: impl Fn(&Strike) -> Vec3,
    ) {
        let Some(strike) = strike else {
            return;
        };
        if let Target::Player(target, factor) = strike.target {
            let distance = strike.distance;
            let round = self.online.round();
            let damage = round.and_then(|round| round.hit_damage(target, &kind, distance, factor));
            let Some(damage) = damage else {
                return;
            };
            let direction = vector(direction(&strike));
            self.online
                .act(|client, link| client.hit(link, target, held, direction, damage));
            self.cues.write(CombatCue::Hurt {
                place: strike.place,
                damage,
            });
        }
        self.cues.write(CombatCue::Struck {
            item: held.item,
            place: strike.place,
            normal: strike.normal,
        });
    }
}

/// The camera shakes with this player's own attacks.
pub(super) fn shake(
    online: Res<Online>,
    mut cues: MessageReader<CombatCue>,
    mut players: Query<&mut FpsController, Without<Absent>>,
) {
    for cue in cues.read() {
        for mut controller in &mut players {
            match *cue {
                CombatCue::Punched => push_shake(&mut controller),
                CombatCue::Used { .. } => gun_shake(&mut controller, WEAPON_SHAKE),
                CombatCue::Thrown { player, .. } if player == online.me() => {
                    gun_shake(&mut controller, SNOWBALL_SHAKE);
                }
                _ => {}
            }
        }
    }
}

/// A snowball in the air. Every player's computer lets its own copy fly.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Snowball {
    pub thrower: PlayerId,
    /// The number that its hit is reported with.
    object: i32,
    velocity: Vec3,
    age: f32,
}

/// The crab of Crab Fight, which only snowballs can hurt.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct Crab;

/// The host has let somebody throw a snowball.
pub(super) fn throw_snowballs(
    mut commands: Commands,
    mut news: MessageReader<OnlineNews>,
    online: Res<Online>,
    eyes: Eyes,
    bodies: Query<(&super::others::OtherPlayer, &Transform)>,
    mut cues: MessageWriter<CombatCue>,
) {
    for OnlineNews(item) in news.read() {
        let &News::Round(Effect::ItemUsed {
            player,
            item: SNOWBALL,
            aim,
            object,
        }) = item
        else {
            continue;
        };
        let place = if player == online.me() {
            eyes.view().map(|eyes| eyes.transform_point(OWN_HAND))
        } else {
            let turn = online
                .round()
                .and_then(|round| round.player(player))
                .map(|other| rotation(other.body.rotation));
            bodies
                .iter()
                .find(|(other, _)| other.0 == player)
                .zip(turn)
                .map(|((_, body), turn)| body.translation + turn * OTHER_HAND)
        };
        let Some(place) = place else {
            continue;
        };
        let direction = (vector(aim) - place).normalize_or(Vec3::NEG_Z);
        commands.spawn((
            Name::new("Snowball"),
            Snowball {
                thrower: player,
                object,
                velocity: direction * SNOWBALL_SPEED,
                age: 0.0,
            },
            SceneThing,
            Transform::from_translation(place),
            Visibility::default(),
            TransformInterpolation,
        ));
        cues.write(CombatCue::Thrown { player, place });
    }
}

/// One physics step of all snowballs (`ThrownSnowball.FixedUpdate` `0x172F5B0`).
pub(super) fn fly(
    mut commands: Commands,
    time: Res<Time>,
    sight: Sight,
    mut online: ResMut<Online>,
    own: Query<Entity, (With<FpsController>, Without<Absent>)>,
    crabs: Query<(), With<Crab>>,
    mut balls: Query<(Entity, &mut Snowball, &mut Transform), Without<super::others::OtherPlayer>>,
    mut cues: MessageWriter<CombatCue>,
) {
    let seconds = time.delta_secs();
    for (entity, mut ball, mut transform) in &mut balls {
        ball.age += seconds;
        ball.velocity.y -= SNOWBALL_FALL * seconds;
        let step = ball.velocity * seconds;
        let Some(round) = online.round().filter(|_| ball.age < SNOWBALL_LIFE) else {
            commands.entity(entity).despawn();
            continue;
        };
        let mine = ball.thrower == online.me();
        let path = Path {
            from: transform.translation,
            direction: Dir3::new(step).unwrap_or(Dir3::NEG_Y),
            length: step.length(),
            thickness: SNOWBALL_RADIUS,
        };
        // Somebody else's ball also bursts on this player, whose fate the thrower decides.
        let own_body = own.iter().next().filter(|_| !mine);
        let on_me = own_body.and_then(|own| sight.world.first(path, &|entity| entity == own));
        let strike = sight
            .first(round, path, Some(ball.thrower))
            .filter(|strike| {
                let ground = strike.normal.y > 0.996;
                !(ball.age <= SNOWBALL_START && ground)
            });
        let way = match (&on_me, &strike) {
            (Some(own), Some(other)) => own.distance.min(other.distance),
            (Some(own), None) => own.distance,
            (None, Some(other)) => other.distance,
            (None, None) => {
                transform.translation += step;
                continue;
            }
        };
        let place = path.from + path.direction * way;
        if let Some(strike) = strike.filter(|_| mine) {
            report(&mut online, &ball, &strike, &crabs, &mut cues);
        }
        cues.write(CombatCue::Burst { place });
        commands.entity(entity).despawn();
    }
}

/// This player's snowball has hit something that the host wants to know about.
fn report(
    online: &mut Online,
    ball: &Snowball,
    strike: &Strike,
    crabs: &Query<(), With<Crab>>,
    cues: &mut MessageWriter<CombatCue>,
) {
    let held = HeldItem {
        item: SNOWBALL,
        object: ball.object,
        ammo: 0,
    };
    let damage = match strike.target {
        Target::Player(target, factor) => {
            let Some(damage) = online
                .round()
                .and_then(|round| snowball_damage(round, target, strike, factor))
            else {
                return;
            };
            let direction = vector(-ball.velocity.normalize_or_zero());
            online.act(|client, link| client.hit(link, target, held, direction, damage));
            damage
        }
        Target::Wall(entity) if crabs.contains(entity) => {
            online.act(|client, link| client.hit_crab(link, held.object));
            1
        }
        Target::Wall(_) => return,
    };
    cues.write(CombatCue::Hurt {
        place: strike.place,
        damage,
    });
}

fn snowball_damage(round: &Round, target: PlayerId, strike: &Strike, factor: f32) -> Option<i32> {
    let kind = crate::net::items::item(SNOWBALL)?;
    round.hit_damage(target, &kind, strike.distance, factor)
}
