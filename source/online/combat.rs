//! This player's fists, blades, bullets and snowballs. Whoever attacks finds out who was
//! hit (`PunchPlayers`, `ItemMelee`, `ItemGun`, `ThrownSnowball`), the host passes it on,
//! and the victim's own game takes the health away.

use super::aim::{Eyes, Sight, Strike, Target};
use super::controls::Controls;
use super::map::Path;
use super::own::Absent;
use super::{MapCue, Online, OnlineNews, SceneThing};
use crate::controller::{FpsCamera, FpsController, gun_shake, push_player, push_shake};
use crate::net::client::News;
use crate::net::convert::{rotation, vector};
use crate::net::hands::Grip;
use crate::net::items::{HeldItem, Item, SNOWBALL, Slot, item};
use crate::net::packet::PlayerId;
use crate::net::round::{Effect, Round};
use avian3d::prelude::{LinearVelocity, Position, TransformInterpolation};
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
/// `BulletPrefab.SetBullet` `0x100D6F0`: a bullet looks for the surface so far before the
/// place that was aimed at, and on this way.
const IMPACT_START: f32 = 0.1;
const IMPACT_REACH: f32 = 1.0;
/// `ThrownSnowball.SetProjectile` `0x172FF00`.
const SNOWBALL_SPEED: f32 = 100.0;
const SNOWBALL_FALL: f32 = 50.0;
const SNOWBALL_RADIUS: f32 = 0.3034;
/// A snowball does not burst on the ground right after it was thrown, but slides on it. The
/// ground is level up to 5 degrees (the cosine).
const SNOWBALL_START: f32 = 0.02;
const LEVEL_GROUND: f32 = 0.996;
/// Metres between a sliding snowball and the ground.
const SKIN: f32 = 0.005;
/// Metres per second at which Unity moves bodies out of each other.
const PUSH_OUT_SPEED: f32 = 10.0;
/// Not from the original: whoever throws into the void gets rid of the ball.
const SNOWBALL_LIFE: f32 = 10.0;
/// Where somebody holds an item: from the camera for this player, from the position that is
/// sent for everybody else (the snowball's `gunTip` in the two prefabs).
pub const OWN_HAND: Vec3 = Vec3::new(0.34, -0.44, -0.98);
pub const OTHER_HAND: Vec3 = Vec3::new(0.337, 0.803, -0.478);

/// Where the item in this player's hand ends, seen from the camera. Snowballs and bullets
/// start there. Whoever draws the hand moves it.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Muzzle(pub Vec3);

impl Default for Muzzle {
    fn default() -> Self {
        Self(OWN_HAND)
    }
}

/// What attacks look and sound like. Everything is in Bevy's axes.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum CombatCue {
    /// This player punches, whether somebody is there or not.
    Punched,
    /// Somebody swings or shoots, in the direction or at the place `aim`. A snowball only
    /// leaves the hand with [`CombatCue::Thrown`].
    Used {
        player: PlayerId,
        item: i32,
        aim: Vec3,
    },
    /// The weapon in this player's hand clicks because it has no ammunition.
    Empty,
    /// Somebody's weapon has met something: a part of the map, or a body if there is no
    /// `wall`.
    Struck {
        player: PlayerId,
        item: i32,
        place: Vec3,
        normal: Vec3,
        wall: Option<Entity>,
    },
    /// This player has hurt somebody, and the number floats up from there.
    Hurt { item: i32, place: Vec3, damage: i32 },
    /// Somebody's snowball flies.
    Thrown {
        player: PlayerId,
        ball: Entity,
        place: Vec3,
    },
    /// Somebody's snowball has burst.
    Burst { place: Vec3 },
    /// Somebody has picked up an item that lay here.
    PickedUp { place: Vec3 },
}

/// `ItemGun.Update` `0x118E000`: the share of the recoil's curve that a second without the
/// attack button takes back.
const COOLING: f32 = 0.25;
/// `CameraRecoil.Update` `0x10968E0`: how fast the view follows the kick, and the kick ends.
const KICK_RATE: f32 = 40.0;
const RECOVERY_RATE: f32 = 4.0;

/// How the shots of this player throw the view about. Everything is in degrees to the right
/// and upwards.
#[derive(Resource, Debug, Default)]
pub(super) struct Recoil {
    goal: Vec2,
    shown: Vec2,
    /// The gun of the last shot, and how far it is on the curve.
    gun: i32,
    heat: f32,
    /// What the last shot gives this player's velocity.
    push: Vec3,
}

impl Recoil {
    /// `GunComponent.GetRecoil` `0x105D770`: up by the same angle with every shot, and to
    /// the right with the first half of a magazine, to the left with the second.
    fn shoot(&mut self, held: HeldItem, kind: Item) {
        if self.gun != held.object {
            (self.gun, self.heat) = (held.object, 0.0);
        }
        self.heat = (self.heat + 1.0 / kind.ammo as f32).min(1.0);
        self.goal += kind.recoil * Vec2::new(sideways(self.heat), 1.0);
    }

    fn advance(&mut self, seconds: f32, is_held: bool) {
        if !is_held {
            self.heat = (self.heat - COOLING * seconds).max(0.0);
        }
        self.shown = self.shown.lerp(self.goal, (KICK_RATE * seconds).min(1.0));
        self.goal = self
            .goal
            .lerp(Vec2::ZERO, (RECOVERY_RATE * seconds).min(1.0));
    }

    fn turn(&self) -> Quat {
        let [right, up] = self.shown.to_array().map(f32::to_radians);
        Quat::from_euler(EulerRot::YXZ, -right, up, 0.0)
    }
}

/// `recoilX` of all guns but the Double Barrel, which nobody may shoot: one piece between two
/// keys of the same value.
fn sideways(share: f32) -> f32 {
    const KEYS: f32 = -0.004_46;
    const SLOPES: [f32; 2] = [3.340, 3.329];
    let [t, t2, t3] = [1, 2, 3].map(|power| share.powi(power));
    KEYS + SLOPES[0] * (t3 - 2.0 * t2 + t) + SLOPES[1] * (t3 - t2)
}

/// The view goes with the recoil before anybody aims with it.
pub(super) fn recoil(
    time: Res<Time>,
    controls: Controls,
    mut recoil: ResMut<Recoil>,
    mut cameras: Query<&mut FpsCamera>,
) {
    let is_held = controls.held(controls.keys().left_click);
    recoil.advance(time.delta_secs(), is_held);
    for mut camera in &mut cameras {
        camera.recoil = recoil.turn();
    }
}

/// A blade on its way.
#[derive(Debug, Clone, Copy)]
struct Blow {
    held: HeldItem,
    grip: Grip,
    /// Seconds until it arrives.
    left: f32,
}

#[derive(Resource, Debug, Default)]
pub(super) struct Swing(Option<Blow>);

impl Swing {
    /// The blow goes with the weapon, because it is an `Invoke` of the weapon's own object.
    /// It is another object when somebody takes the same weapon anew.
    fn follow(&mut self, in_hand: Option<Grip>) {
        if self.0.map(|blow| blow.grip) != in_hand {
            self.0 = None;
        }
    }

    /// The weapon that arrives in this frame.
    fn advance(&mut self, seconds: f32) -> Option<HeldItem> {
        let blow = self.0.as_mut()?;
        blow.left -= seconds;
        let arrived = (blow.left <= 0.0).then_some(blow.held);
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
    (eyes, sight): (Eyes, Sight),
    mut online: ResMut<Online>,
    muzzle: Res<Muzzle>,
    (mut swing, mut recoil): (ResMut<Swing>, ResMut<Recoil>),
    mut cues: MessageWriter<CombatCue>,
) {
    let (Some(eyes), Some(aim)) = (eyes.view(), eyes.aim()) else {
        swing.0 = None;
        return;
    };
    let grip = online.client().hands().grip();
    swing.follow(grip);
    let mut attacker = Attacker {
        eyes,
        aim,
        muzzle: aim.transform_point(muzzle.0),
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
    let Some(grip) = grip else {
        return attacker.punch();
    };
    if attacker.online.act(|client, _| client.click_empty()) {
        attacker.cues.write(CombatCue::Empty);
    } else if let Some((held, kind)) = attacker.online.client().ready_item() {
        match kind.slot {
            Slot::Melee if attacker.swing() => {
                let left = kind.period() as f32 * SWING_SHARE;
                swing.0 = Some(Blow { held, grip, left });
            }
            Slot::Throwable => attacker.throw(),
            Slot::Primary | Slot::Secondary => {
                if attacker.shoot(held, kind) {
                    recoil.shoot(held, kind);
                    recoil.push = aim.back() * kind.push_self;
                }
            }
            Slot::Melee | Slot::Other => {}
        }
    }
}

struct Attacker<'a, 'w, 's, 'c> {
    /// Fists go where the player looks, items where the recoil has turned the view.
    eyes: Transform,
    aim: Transform,
    /// Where bullets start.
    muzzle: Vec3,
    sight: &'a Sight<'w, 's>,
    online: &'a mut Online,
    cues: &'a mut MessageWriter<'c, CombatCue>,
}

impl Attacker<'_, '_, '_, '_> {
    fn first(&self, length: f32, thickness: f32) -> Option<Strike> {
        let path = path(&self.aim, length, thickness);
        self.sight
            .first(self.online.round()?, path, self.online.me())
    }

    fn punch(&mut self) {
        let reach = |radius| self.sight.first_body(path(&self.eyes, PUNCH_REACH, radius));
        let target = reach(0.0).or_else(|| reach(PUNCH_RADIUS));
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
        self.use_item(*self.aim.forward())
    }

    fn use_item(&mut self, aim: Vec3) -> bool {
        let used = self
            .online
            .act(|client, link| client.use_item(link, vector(aim)));
        if let Some(held) = used {
            self.cues.write(CombatCue::Used {
                player: self.online.me(),
                item: held.item,
                aim,
            });
        }
        used.is_some()
    }

    /// The blade arrives (`0x141BD20`).
    fn strike(&mut self, held: HeldItem) {
        let Some(kind) = item(held.item) else {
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
        if let Some(strike) = strike {
            self.hit(&strike, held, kind, direction);
            self.cues
                .write(struck(self.online.me(), held.item, &strike));
        }
    }

    /// What a bullet meets first (`ItemGun.LocalUse` `0x118B830`). If that is nobody, a wide
    /// one looks for the first body next to its way, up to the next wall.
    fn met_by_bullet(&self, kind: Item) -> Option<Strike> {
        let straight = self.first(kind.reach(), 0.0);
        let length = match straight.map(|strike| (strike.target, strike.distance)) {
            Some((Target::Player(..), _)) => return straight,
            Some((Target::Wall(_), distance)) => distance,
            None => AIM_REACH,
        };
        if kind.width <= 0.0 {
            return straight;
        }
        let around = Path {
            is_body: true,
            ..path(&self.aim, length, kind.width)
        };
        self.sight
            .first_part(self.online.round()?, around, self.online.me())
    }

    /// `ItemGun.TryUse` `0x118C560`: the hit is reported before the shot.
    fn shoot(&mut self, held: HeldItem, kind: Item) -> bool {
        let aim = self.aimed_at();
        if let Some(strike) = self.met_by_bullet(kind) {
            self.hit(&strike, held, kind, strike.normal);
        }
        let is_shot = self.use_item(aim);
        if let Some(round) = self.online.round().filter(|_| is_shot) {
            let impact = impact(self.sight, round, self.muzzle, aim, round.me());
            self.cues
                .write_batch(impact.map(|strike| struck(round.me(), held.item, &strike)));
        }
        is_shot
    }

    /// The ball flies when the host has given it a number.
    fn throw(&mut self) {
        let aim = vector(self.aimed_at());
        self.online.act(|client, link| client.use_item(link, aim));
    }

    /// The first thing under the crosshair.
    fn aimed_at(&self) -> Vec3 {
        let ahead = self.aim.translation + self.aim.forward() * AIM_REACH;
        self.first(AIM_REACH, 0.0)
            .map_or(ahead, |strike| strike.place)
    }

    /// Reports a hit if somebody can be hurt there. `direction` points to the attacker.
    fn hit(&mut self, strike: &Strike, held: HeldItem, kind: Item, direction: Vec3) {
        let Target::Player(target, factor) = strike.target else {
            return;
        };
        let round = self.online.round();
        let damage =
            round.and_then(|round| round.hit_damage(target, &kind, strike.distance, factor));
        let Some(damage) = damage else {
            return;
        };
        let direction = vector(direction);
        self.online
            .act(|client, link| client.hit(link, target, held, direction, damage));
        self.cues.write(CombatCue::Hurt {
            item: held.item,
            place: strike.place,
            damage,
        });
    }
}

fn struck(player: PlayerId, item: i32, strike: &Strike) -> CombatCue {
    CombatCue::Struck {
        player,
        item,
        place: strike.place,
        normal: strike.normal,
        wall: match strike.target {
            Target::Wall(wall) => Some(wall),
            Target::Player(..) => None,
        },
    }
}

/// What a bullet from the hand of `attacker` meets at the place `aim`.
fn impact(
    sight: &Sight,
    round: &Round,
    hand: Vec3,
    aim: Vec3,
    attacker: PlayerId,
) -> Option<Strike> {
    let direction = Dir3::new(aim - hand).ok()?;
    let path = Path {
        from: aim - direction * IMPACT_START,
        direction,
        length: IMPACT_REACH,
        thickness: 0.0,
        is_body: false,
    };
    sight.first(round, path, attacker)
}

/// What the attacks of the others look and sound like. Whether they hurt anybody is for the
/// attackers to say, and what they meet is only for the eyes and ears (`ItemMelee`
/// `0x141EB50`, `ItemGun.AllUse` `0x118B170`).
pub(super) fn watch_attacks(
    mut news: MessageReader<OnlineNews>,
    online: Res<Online>,
    sight: Sight,
    bodies: Query<(&super::others::OtherPlayer, &Transform)>,
    mut cues: MessageWriter<CombatCue>,
) {
    let Some(round) = online.round() else {
        news.clear();
        return;
    };
    for OnlineNews(news) in news.read() {
        let &News::Round(Effect::ItemUsed {
            player, item, aim, ..
        }) = news
        else {
            continue;
        };
        let kind = crate::net::items::item(item).filter(|_| player != round.me());
        let body = bodies.iter().find(|(other, _)| other.0 == player);
        let (Some(kind), Some((_, body))) = (kind, body) else {
            continue;
        };
        let aim = vector(aim);
        let strike = match kind.slot {
            Slot::Melee => Dir3::new(aim).ok().and_then(|direction| {
                let first = |thickness| {
                    let path = Path {
                        from: body.translation,
                        direction,
                        length: kind.reach(),
                        thickness,
                        is_body: false,
                    };
                    sight.first(round, path, player)
                };
                first(0.0).or_else(|| first(SWING_RADIUS))
            }),
            Slot::Primary | Slot::Secondary => hand_of(round, player, body)
                .and_then(|hand| impact(&sight, round, hand, aim, player)),
            Slot::Throwable | Slot::Other => continue,
        };
        cues.write(CombatCue::Used { player, item, aim });
        cues.write_batch(strike.map(|strike| struck(player, item, &strike)));
    }
}

/// Where somebody else holds an item.
fn hand_of(round: &Round, player: PlayerId, body: &Transform) -> Option<Vec3> {
    let turn = rotation(round.player(player)?.body.rotation);
    Some(body.translation + turn * OTHER_HAND)
}

fn path(from: &Transform, length: f32, thickness: f32) -> Path {
    Path {
        from: from.translation,
        direction: from.forward(),
        length,
        thickness,
        is_body: false,
    }
}

type OwnBody<'a> = (&'a Position, &'a mut LinearVelocity, &'a mut FpsController);

/// The camera shakes with this player's own attacks, and some guns throw back whoever shoots.
pub(super) fn shake(
    online: Res<Online>,
    mut recoil: ResMut<Recoil>,
    mut cues: MessageReader<CombatCue>,
    mut players: Query<OwnBody, Without<Absent>>,
    mut pushes: MessageWriter<MapCue>,
) {
    let me = online.me();
    let push = std::mem::take(&mut recoil.push);
    let uses: Vec<CombatCue> = cues.read().copied().collect();
    for (position, mut velocity, mut controller) in &mut players {
        for cue in &uses {
            let number = match *cue {
                CombatCue::Punched => {
                    push_shake(&mut controller);
                    continue;
                }
                CombatCue::Used { player, item, .. } if player == me => item,
                CombatCue::Thrown { player, .. } if player == me => SNOWBALL,
                _ => continue,
            };
            if let Some(kind) = item(number) {
                gun_shake(&mut controller, kind.shake);
            }
        }
        if push != Vec3::ZERO {
            push_player(&mut velocity, &mut controller, push);
            pushes.write(MapCue::Bounced { place: position.0 });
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
    /// The ground that it slides on since it has left the hand.
    ground: Option<Entity>,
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
    muzzle: Res<Muzzle>,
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
            eyes.aim().map(|eyes| eyes.transform_point(muzzle.0))
        } else {
            let body = bodies.iter().find(|(other, _)| other.0 == player);
            online
                .round()
                .zip(body)
                .and_then(|(round, (_, body))| hand_of(round, player, body))
        };
        let Some(place) = place else {
            continue;
        };
        let direction = (vector(aim) - place).normalize_or(Vec3::NEG_Z);
        let ball = commands.spawn((
            Name::new("Snowball"),
            Snowball {
                thrower: player,
                object,
                velocity: direction * SNOWBALL_SPEED,
                age: 0.0,
                ground: None,
            },
            SceneThing,
            Transform::from_translation(place),
            Visibility::default(),
            TransformInterpolation,
        ));
        cues.write(CombatCue::Thrown {
            player,
            ball: ball.id(),
            place,
        });
    }
}

impl Snowball {
    /// Moves the ball on by some seconds. `first` finds what it meets on a way. Returns what
    /// it bursts on.
    fn fly(
        &mut self,
        place: &mut Vec3,
        seconds: f32,
        first: impl Fn(Path) -> Option<Strike>,
    ) -> Option<Strike> {
        let mut left = seconds;
        // Along the ground and up to the next thing.
        for _ in 0..3 {
            let Ok((direction, length)) = Dir3::new_and_length(self.velocity * left) else {
                break;
            };
            let path = Path {
                from: *place,
                direction,
                length,
                thickness: SNOWBALL_RADIUS,
                is_body: true,
            };
            let Some(strike) = first(path) else {
                *place += self.velocity * left;
                break;
            };
            let way = strike.distance;
            if !self.slides_on(&strike) {
                *place += direction * way;
                return Some(strike);
            }
            if way > 0.0 {
                *place += direction * (way - SKIN).max(0.0);
                left *= 1.0 - way / length;
            } else {
                *place += strike.normal * PUSH_OUT_SPEED * left;
            }
            self.velocity -= strike.normal * self.velocity.dot(strike.normal).min(0.0);
        }
        None
    }

    /// `ThrownSnowball.OnCollisionEnter` `0x172F680` overlooks level ground at first, and
    /// Unity does not report the same contact a second time.
    fn slides_on(&mut self, strike: &Strike) -> bool {
        let Target::Wall(wall) = strike.target else {
            return false;
        };
        if self.age <= SNOWBALL_START && strike.normal.y > LEVEL_GROUND {
            self.ground = Some(wall);
        }
        self.ground == Some(wall)
    }
}

/// One physics step of all snowballs (`ThrownSnowball.FixedUpdate` `0x172F5B0`).
pub(super) fn fly(
    mut commands: Commands,
    time: Res<Time>,
    sight: Sight,
    mut online: ResMut<Online>,
    crabs: Query<(), With<Crab>>,
    mut balls: Query<(Entity, &mut Snowball, &mut Transform), Without<super::others::OtherPlayer>>,
    mut cues: MessageWriter<CombatCue>,
) {
    let seconds = time.delta_secs();
    for (entity, mut ball, mut transform) in &mut balls {
        ball.age += seconds;
        ball.velocity.y -= SNOWBALL_FALL * seconds;
        let Some(round) = online.round().filter(|_| ball.age < SNOWBALL_LIFE) else {
            commands.entity(entity).despawn();
            continue;
        };
        let thrower = ball.thrower;
        let mut place = transform.translation;
        let strike = ball.fly(&mut place, seconds, |path| {
            sight.first(round, path, thrower)
        });
        transform.translation = place;
        let Some(strike) = strike else {
            continue;
        };
        // The thrower decides about everybody else's fate.
        if thrower == online.me() {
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
        item: SNOWBALL,
        place: strike.place,
        damage,
    });
}

fn snowball_damage(round: &Round, target: PlayerId, strike: &Strike, factor: f32) -> Option<i32> {
    let kind = item(SNOWBALL)?;
    round.hit_damage(target, &kind, strike.distance, factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f32 = 0.02;

    fn ground() -> Entity {
        Entity::from_bits(1)
    }

    fn wall() -> Entity {
        Entity::from_bits(2)
    }

    /// Level ground at height 0 and a wall at x = 6.
    fn meets(path: Path) -> Option<Strike> {
        let plane = |entity, normal: Vec3, gap: f32| {
            let speed = -path.direction.dot(normal);
            let distance = (gap - path.thickness).max(0.0) / speed;
            (speed > 0.0 && distance <= path.length).then_some(Strike {
                distance,
                place: Vec3::ZERO,
                normal,
                target: Target::Wall(entity),
            })
        };
        let strikes = [
            plane(ground(), Vec3::Y, path.from.y),
            plane(wall(), Vec3::NEG_X, 6.0 - path.from.x),
        ];
        strikes
            .into_iter()
            .flatten()
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    /// Where a ball bursts, in which step, and on what.
    fn throw(place: Vec3, direction: Vec3) -> (Vec3, usize, Option<Entity>) {
        let mut ball = Snowball {
            thrower: 1,
            object: 0,
            velocity: direction.normalize() * SNOWBALL_SPEED,
            age: 0.0,
            ground: None,
        };
        let mut place = place;
        for step in 1..500 {
            ball.age += STEP;
            ball.velocity.y -= SNOWBALL_FALL * STEP;
            if let Some(strike) = ball.fly(&mut place, STEP, meets) {
                let on = match strike.target {
                    Target::Wall(wall) => Some(wall),
                    Target::Player(..) => None,
                };
                return (place, step, on);
            }
        }
        (place, 500, None)
    }

    #[test]
    fn a_snowball_bursts_on_what_it_meets() {
        let (place, _, on) = throw(Vec3::Y * 2.0, Vec3::X);
        assert_eq!(on, Some(wall()));
        assert!((place.x - (6.0 - SNOWBALL_RADIUS)).abs() < 1e-3, "{place}");
        let (_, step, on) = throw(Vec3::Y * 4.0, Vec3::new(0.5, -1.0, 0.0));
        assert_eq!((step, on), (3, Some(ground())));
    }

    #[test]
    fn a_snowball_at_the_own_feet_slides_on() {
        for start in [1.5, SNOWBALL_RADIUS, 0.1] {
            let (place, step, on) = throw(Vec3::Y * start, Vec3::new(0.5, -1.0, 0.0));
            assert_eq!(on, Some(wall()), "from {start}");
            assert!(step > 3, "from {start}: {step}");
            assert!((0.0..0.6).contains(&place.y), "from {start}: {place}");
        }
    }

    #[test]
    fn a_shot_kicks_the_view_for_a_moment() {
        let pistol = HeldItem {
            item: 1,
            object: 20,
            ammo: 12,
        };
        let kind = crate::net::items::ITEMS[1];
        let mut recoil = Recoil::default();
        recoil.shoot(pistol, kind);
        assert!(recoil.goal.distance(Vec2::new(1.249, 6.0)) < 1e-2);
        recoil.advance(STEP, false);
        let up = recoil.turn() * Vec3::NEG_Z;
        assert!(up.y > 0.07 && up.x > 0.01, "{up}");
        for _ in 0..100 {
            recoil.advance(STEP, false);
        }
        assert!(recoil.turn().angle_between(Quat::IDENTITY) < 1e-3);

        // The second half of the magazine goes to the other side.
        for _ in 0..12 {
            recoil.shoot(pistol, kind);
            (recoil.goal, recoil.shown) = default();
        }
        recoil.heat = 0.75;
        recoil.shoot(pistol, kind);
        assert!(recoil.goal.x < -1.0, "{recoil:?}");
    }

    #[test]
    fn a_blow_goes_with_the_weapon() {
        let held = HeldItem {
            item: 4,
            object: 20,
            ammo: 0,
        };
        let grip = Grip {
            item: 4,
            object: 20,
            since: 7.0,
        };
        let swung = |in_hand| {
            let left = 0.1;
            let mut swing = Swing(Some(Blow { held, grip, left }));
            swing.follow(in_hand);
            (swing.advance(0.05), swing.advance(0.06))
        };
        assert_eq!(swung(Some(grip)), (None, Some(held)));
        assert_eq!(swung(None), (None, None));
        let another = Grip { object: 21, ..grip };
        assert_eq!(swung(Some(another)), (None, None));
        let taken_anew = Grip { since: 7.1, ..grip };
        assert_eq!(swung(Some(taken_anew)), (None, None));
    }
}
