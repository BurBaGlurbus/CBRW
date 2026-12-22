//! This player's fists, blades, bullets and snowballs. Whoever attacks finds out who was
//! hit (`PunchPlayers`, `ItemMelee`, `ItemGun`, `ThrownSnowball`), the host passes it on,
//! and the victim's own game takes the health away.

use super::aim::{Eyes, Sight, Strike, Target};
use super::controls::Controls;
use super::map::Path;
use super::own::Absent;
use super::{Online, OnlineNews, SceneThing};
use crate::controller::{FpsCamera, FpsController, gun_shake, push_shake};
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
    /// This player swings or shoots, in the direction or at the place `aim`. A snowball only
    /// leaves the hand with [`CombatCue::Thrown`].
    Used { item: i32, aim: Vec3 },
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
#[derive(Resource, Debug, Default)]
pub(super) struct Swing(Option<(HeldItem, f32)>);

impl Swing {
    /// The blow goes with the weapon, because it is an `Invoke` of the weapon's own object.
    fn follow(&mut self, in_hand: Option<HeldItem>) {
        let number = |held: HeldItem| (held.item, held.object);
        if self.0.map(|(held, _)| number(held)) != in_hand.map(number) {
            self.0 = None;
        }
    }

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
    (mut swing, mut recoil): (ResMut<Swing>, ResMut<Recoil>),
    mut cues: MessageWriter<CombatCue>,
) {
    let (Some(eyes), Some(aim)) = (eyes.view(), eyes.aim()) else {
        swing.0 = None;
        return;
    };
    swing.follow(online.client().hands().held());
    let mut attacker = Attacker {
        eyes,
        aim,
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
            Slot::Primary | Slot::Secondary => {
                if attacker.shoot(held, kind) {
                    recoil.shoot(held, kind);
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
    sight: &'a Sight<'w, 's>,
    online: &'a mut Online,
    cues: &'a mut MessageWriter<'c, CombatCue>,
}

impl Attacker<'_, '_, '_, '_> {
    fn first(&self, length: f32, thickness: f32) -> Option<Strike> {
        let round = self.online.round()?;
        self.sight
            .first(round, path(&self.aim, length, thickness), None)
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
            let item = held.item;
            self.cues.write(CombatCue::Used { item, aim });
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
    fn shoot(&mut self, held: HeldItem, kind: Item) -> bool {
        let strike = self.first(kind.reach(), 0.0);
        let aim = self.aimed_at();
        self.hit(strike, held, kind, |strike| strike.normal);
        self.use_item(aim)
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

fn path(from: &Transform, length: f32, thickness: f32) -> Path {
    Path {
        from: from.translation,
        direction: from.forward(),
        length,
        thickness,
        is_body: false,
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
            eyes.aim().map(|eyes| eyes.transform_point(OWN_HAND))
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
                ground: None,
            },
            SceneThing,
            Transform::from_translation(place),
            Visibility::default(),
            TransformInterpolation,
        ));
        cues.write(CombatCue::Thrown { player, place });
    }
}

/// How a step of a snowball ends.
enum Flight {
    /// It flies on.
    Goes,
    /// It bursts on something, or on somebody whose fate another computer decides.
    Bursts(Option<Strike>),
}

impl Snowball {
    /// Moves the ball on by some seconds. `first` finds what it meets on a way, and how far
    /// it comes.
    fn fly(
        &mut self,
        place: &mut Vec3,
        seconds: f32,
        first: impl Fn(Path) -> Option<(Option<Strike>, f32)>,
    ) -> Flight {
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
            let Some((strike, way)) = first(path) else {
                *place += self.velocity * left;
                break;
            };
            let Some(ground) = strike.filter(|strike| self.slides_on(strike)) else {
                *place += direction * way;
                return Flight::Bursts(strike);
            };
            if way > 0.0 {
                *place += direction * (way - SKIN).max(0.0);
                left *= 1.0 - way / length;
            } else {
                *place += ground.normal * PUSH_OUT_SPEED * left;
            }
            self.velocity -= ground.normal * self.velocity.dot(ground.normal).min(0.0);
        }
        Flight::Goes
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
#[allow(clippy::too_many_arguments)]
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
        let Some(round) = online.round().filter(|_| ball.age < SNOWBALL_LIFE) else {
            commands.entity(entity).despawn();
            continue;
        };
        let thrower = ball.thrower;
        // Somebody else's ball also bursts on this player, whose fate the thrower decides.
        let own_body = own.iter().next().filter(|_| thrower != online.me());
        let first = |path| {
            let strike = sight.first(round, path, Some(thrower));
            let on_me = own_body.and_then(|own| sight.world.first(path, &|entity| entity == own));
            match (on_me, strike) {
                (Some(me), Some(other)) if me.distance < other.distance => {
                    Some((None, me.distance))
                }
                (Some(me), None) => Some((None, me.distance)),
                (_, strike) => strike.map(|strike| (Some(strike), strike.distance)),
            }
        };
        let mut place = transform.translation;
        let flight = ball.fly(&mut place, seconds, first);
        transform.translation = place;
        let Flight::Bursts(strike) = flight else {
            continue;
        };
        if let Some(strike) = strike.filter(|_| thrower == online.me()) {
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
    fn meets(path: Path) -> Option<(Option<Strike>, f32)> {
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
        let first = strikes
            .into_iter()
            .flatten()
            .min_by(|a, b| a.distance.total_cmp(&b.distance));
        first.map(|strike| (Some(strike), strike.distance))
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
            if let Flight::Bursts(strike) = ball.fly(&mut place, STEP, meets) {
                let on = strike.map(|strike| match strike.target {
                    Target::Wall(wall) => wall,
                    Target::Player(..) => unreachable!("nobody is there"),
                });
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
        let bat = HeldItem {
            item: 4,
            object: 20,
            ammo: 0,
        };
        let swung = |in_hand| {
            let mut swing = Swing(Some((bat, 0.1)));
            swing.follow(in_hand);
            (swing.advance(0.05), swing.advance(0.06))
        };
        assert_eq!(swung(Some(bat)), (None, Some(bat)));
        assert_eq!(swung(None), (None, None));
        let another = HeldItem { object: 21, ..bat };
        assert_eq!(swung(Some(another)), (None, None));
    }
}
