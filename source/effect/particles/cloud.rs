//! The particles of one system and how they move. Everything is seen from the emitter, which
//! has gravity turned into its axes.

use super::{
    data::{Outline, Shape, System, Value},
    noise::wind,
};
use bevy::prelude::*;
use fps_controller::net::convert::look_along;
use std::{array, collections::VecDeque, f32::consts::TAU, mem, sync::Arc};

/// `Maximum Particle Timestep` of the game's `TimeManager`.
const LONGEST_STEP: f32 = 0.03;
/// Unity dampens per frame of this rate.
const DAMPEN_RATE: f32 = 60.0;

/// What is up to chance for a particle. Its lot stays the same for all of its life.
#[derive(Clone, Copy)]
enum Lot {
    Life,
    Push,
    Color,
    Size,
    Turn = 7,
    Spin = 10,
    Wind = 13,
    Outwards = 16,
    Force,
    Limit = 20,
    Noise,
    Tail,
    Light,
}

/// A particle draws the same number between 0 and 1 for a lot again and again.
fn chance(seed: u32, lot: Lot, axis: usize) -> f32 {
    let mut hash = seed ^ (lot as u32 + axis as u32 + 1).wrapping_mul(0x9E37_79B9);
    for _ in 0..2 {
        hash = (hash ^ hash >> 16).wrapping_mul(0x045D_9F3B);
    }
    (hash ^ hash >> 16) as f32 / u32::MAX as f32
}

#[derive(Debug, Clone)]
pub struct Particle {
    seed: u32,
    age: f32,
    life: f32,
    pub place: Vec3,
    speed: Vec3,
    size: Vec3,
    color: Vec4,
    /// From the axes of its look to those in which it turns.
    aim: Quat,
    /// About which it turns if it has only one angle.
    axis: Vec3,
    angles: Vec3,
    /// Where it was at which age, the newest last.
    trail: VecDeque<(f32, Vec3)>,
}

/// What a particle meets on its way: after which share of the way, and the normal there.
pub type Hit = (f32, Vec3);

/// Finds what stops a particle of a radius, from a place along a way.
pub type Obstacles<'a> = dyn Fn(Vec3, Vec3, f32) -> Option<Hit> + 'a;

/// A running system.
#[derive(Component, Debug, Clone)]
#[require(Transform, Visibility)]
pub struct Cloud {
    pub system: Arc<System>,
    pub particles: Vec<Particle>,
    /// Whether new particles come.
    pub emits: bool,
    /// Seconds of its own time since the first particle could come.
    time: f32,
    /// Seconds of its own time that it has to catch up with.
    past: f32,
    /// The part of the next particle that is ready.
    ready: f32,
    dice: fastrand::Rng,
}

impl Cloud {
    pub fn new(system: Arc<System>) -> Self {
        Self::with_dice(system, fastrand::Rng::new())
    }

    fn with_dice(system: Arc<System>, dice: fastrand::Rng) -> Self {
        Self {
            time: -system.delay,
            past: if system.has_past { system.seconds } else { 0.0 },
            system,
            particles: Vec::new(),
            emits: true,
            ready: 0.0,
            dice,
        }
    }

    /// Whether nothing is there any more and nothing will come.
    pub fn is_over(&self) -> bool {
        !self.system.loops && self.time > self.system.seconds && self.particles.is_empty()
    }

    /// Runs on. Gravity is an acceleration in the axes of the emitter.
    pub fn run(&mut self, seconds: f32, gravity: Vec3, obstacles: &Obstacles) {
        let mut left = seconds * self.system.speed + mem::take(&mut self.past);
        while left > 0.0 {
            let step = left.min(LONGEST_STEP);
            left -= step;
            self.time += step;
            let system = &*self.system;
            let world = World {
                gravity,
                obstacles,
                time: self.time,
            };
            self.particles
                .retain_mut(|particle| particle.run(system, step, &world));
            for age in self.births(step) {
                let mut particle = self.bear();
                if particle.run(&self.system, age, &world) {
                    self.particles.push(particle);
                }
            }
        }
    }

    /// The ages, at the end of a step, of all particles that come during it.
    fn births(&mut self, step: f32) -> Vec<f32> {
        let system = &*self.system;
        let start = (self.time - step).max(0.0);
        let end = if system.loops {
            self.time
        } else {
            self.time.min(system.seconds)
        };
        let mut ages = Vec::new();
        if !self.emits || end < start || self.time <= 0.0 {
            return ages;
        }
        for (at, count) in &system.bursts {
            // The very first burst belongs to the first step.
            if (start..end).contains(at) {
                let count = count.at(0.0, self.dice.f32()).round_ties_even();
                ages.extend((0..count as usize).map(|_| self.time - at));
            }
        }
        let rate = system.rate.at(self.share(end), 0.0);
        if rate > 0.0 {
            self.ready += rate * (end - start);
            while self.ready >= 1.0 {
                self.ready -= 1.0;
                ages.push(self.ready / rate + self.time - end);
            }
        }
        let room = system.most.saturating_sub(self.particles.len());
        ages.truncate(room);
        ages
    }

    /// How much of its cycle has passed.
    fn share(&self, time: f32) -> f32 {
        let share = time / self.system.seconds;
        if self.system.loops {
            share.fract()
        } else {
            share.min(1.0)
        }
    }

    fn bear(&mut self) -> Particle {
        let seed = self.dice.u32(..);
        let share = self.share(self.time);
        let system = &*self.system;
        let (place, direction, aim) = match &system.shape {
            Some(shape) => {
                let (place, direction) = shape.start(&mut self.dice);
                let aim = if shape.aligns {
                    look_along(direction)
                } else {
                    Quat::IDENTITY
                };
                (place, direction, aim)
            }
            None => (Vec3::ZERO, Vec3::NEG_Z, Quat::IDENTITY),
        };
        let draw = |values: &[Value], lot| {
            let parts = values.iter().enumerate();
            let mut parts = parts.map(|(axis, value)| value.at(share, chance(seed, lot, axis)));
            let first = parts.next().unwrap_or(0.0);
            (first, parts.next().zip(parts.next()))
        };
        let size = match draw(&system.size, Lot::Size) {
            (size, None) => Vec3::splat(size),
            (x, Some((y, z))) => Vec3::new(x, y, z),
        };
        let angles = match draw(&system.turn, Lot::Turn) {
            (angle, None) => Vec3::Z * angle,
            (x, Some((y, z))) => Vec3::new(x, y, z),
        };
        let mut trail = VecDeque::new();
        if system.trail.is_some() {
            trail.push_back((0.0, place));
        }
        Particle {
            seed,
            age: 0.0,
            life: system.life.at(share, chance(seed, Lot::Life, 0)).max(1e-3),
            place,
            speed: direction * system.push.at(share, chance(seed, Lot::Push, 0)),
            size,
            color: system.color.at(chance(seed, Lot::Color, 0)),
            aim,
            axis: tumbling_axis(direction, place),
            angles,
            trail,
        }
    }
}

/// Meshes with a single angle turn across their first direction.
fn tumbling_axis(direction: Vec3, place: Vec3) -> Vec3 {
    let across = |of: Vec3| Vec3::new(of.y, -of.x, 0.0).try_normalize();
    across(direction)
        .or_else(|| across(place))
        .unwrap_or(Vec3::Y)
}

impl Shape {
    /// Where a particle starts, and in which direction.
    fn start(&self, dice: &mut fastrand::Rng) -> (Vec3, Vec3) {
        // The share of the radius where a share of the area, or of the space, is inside.
        let mut away = |dimensions: i32| {
            let inside = (1.0 - self.thickness).powi(dimensions);
            inside.lerp(1.0, dice.f32()).powf(1.0 / dimensions as f32)
        };
        let (place, direction) = match self.kind {
            Outline::Ball => {
                let away = away(3);
                let direction = anywhere(dice);
                (direction * away * self.radius, direction)
            }
            Outline::Cone => {
                let away = away(2);
                let side = Vec2::from_angle(dice.f32() * TAU).extend(0.0) * away;
                let direction = side * self.angle.to_radians().tan() + Vec3::NEG_Z;
                (side * self.radius, direction.normalize())
            }
            Outline::Circle => {
                let away = away(2);
                let direction = Vec2::from_angle(dice.f32() * TAU).extend(0.0);
                (direction * away * self.radius, direction)
            }
            Outline::Box => {
                let place = Vec3::from_array(array::from_fn(|_| dice.f32() - 0.5));
                (place, Vec3::NEG_Z)
            }
            Outline::Points => {
                let corner = dice.choice(&self.corners);
                let [place, normal] = corner.copied().unwrap_or([Vec3::ZERO, Vec3::NEG_Z]);
                (place, normal)
            }
        };
        let direction = if self.scatter > 0.0 {
            let direction = direction.lerp(anywhere(dice), self.scatter);
            direction.normalize_or(Vec3::NEG_Z)
        } else {
            direction
        };
        let turn = self.turn.normalize();
        (turn * (place * self.scale) + self.place, turn * direction)
    }
}

/// A direction, each as likely as any other.
fn anywhere(dice: &mut fastrand::Rng) -> Vec3 {
    let z = dice.f32() * 2.0 - 1.0;
    let side = Vec2::from_angle(dice.f32() * TAU) * (1.0 - z * z).sqrt();
    side.extend(z)
}

/// What is around the particles.
struct World<'a> {
    gravity: Vec3,
    obstacles: &'a Obstacles<'a>,
    /// Of the system.
    time: f32,
}

impl Particle {
    /// The share of its life that has passed.
    fn share(&self) -> f32 {
        self.age / self.life
    }

    /// Lives on and returns whether it is still there.
    fn run(&mut self, system: &System, seconds: f32, world: &World) -> bool {
        self.age += seconds;
        let share = self.share();
        if share >= 1.0 {
            return false;
        }
        if let Some(spin) = &system.spin {
            let of = |axis: usize| spin[axis].at(share, chance(self.seed, Lot::Spin, axis));
            self.angles += seconds
                * if spin.len() == 3 {
                    Vec3::new(of(0), of(1), of(2))
                } else {
                    Vec3::Z * of(0)
                };
        }
        self.fly(system, seconds, world);
        if let Some(tail) = &system.trail {
            let far = |(_, last): &(f32, Vec3)| last.distance(self.place) >= tail.step;
            if self.trail.back().is_none_or(far) {
                self.trail.push_back((self.age, self.place));
            }
            let oldest = self.age - self.tail_seconds(system);
            // One point too old is still needed for the end of the line.
            while self.trail.get(1).is_some_and(|(age, _)| *age <= oldest) {
                self.trail.pop_front();
            }
        }
        true
    }

    fn fly(&mut self, system: &System, seconds: f32, world: &World) {
        let (seed, share) = (self.seed, self.share());
        let vector = |of: &[Value; 3], lot| {
            let parts = array::from_fn(|axis| of[axis].at(share, chance(seed, lot, axis)));
            Vec3::from_array(parts)
        };
        self.speed += world.gravity * system.gravity.at(0.0, 0.0) * seconds;
        if let Some(force) = &system.force {
            self.speed += vector(force, Lot::Force) * seconds;
        }
        let mut way = self.speed * seconds;
        if let Some(limit) = &system.limit {
            let most = limit.speed.at(share, chance(seed, Lot::Limit, 0));
            let (direction, speed) = self.speed.normalize_and_length();
            if speed > most {
                let next = most + (speed - most) * (1.0 - limit.dampen).powf(seconds * DAMPEN_RATE);
                // The way does not depend on the number of steps.
                let fading = -DAMPEN_RATE * (1.0 - limit.dampen).ln();
                way = direction * (most * seconds + (speed - next) / fading);
                self.speed = direction * next;
            }
        }
        if let Some(wind) = &system.wind {
            way += vector(wind, Lot::Wind) * seconds;
        }
        if let Some(outwards) = &system.outwards {
            let speed = outwards.at(share, chance(seed, Lot::Outwards, 0));
            way += self.place.normalize_or_zero() * speed * seconds;
        }
        if let Some(noise) = &system.noise {
            let strength = noise.strength.at(share, chance(seed, Lot::Noise, 0));
            let scrolled = Vec3::splat(noise.scroll.at(0.0, 0.0) * world.time);
            let swirl = wind(self.place * noise.frequency + scrolled);
            way += swirl * strength / noise.frequency * seconds;
        }
        if let Some(collision) = system.collision {
            let radius = 0.5 * self.size_now(system).max_element() * collision.radius;
            if let Some((share, normal)) = (world.obstacles)(self.place, way, radius) {
                self.place += way * share;
                let into = normal * self.speed.dot(normal).min(0.0);
                let bounced = self.speed - into * (1.0 + collision.bounce);
                // Even without any speed left it falls on as soon as nothing holds it.
                self.speed = bounced * (1.0 - collision.dampen);
                return;
            }
        }
        self.place += way;
    }

    /// In metres, or how much a mesh is stretched.
    pub fn size_now(&self, system: &System) -> Vec3 {
        let by_age = system.size_by_age.as_ref();
        let factor = by_age.map_or(1.0, |by_age| {
            by_age.at(self.share(), chance(self.seed, Lot::Size, 3))
        });
        self.size * factor.max(0.0)
    }

    /// As it is written, not as light.
    pub fn color_now(&self, system: &System) -> Vec4 {
        let by_age = system.color_by_age.as_ref();
        self.color * by_age.map_or(Vec4::ONE, |by_age| by_age.at(self.share()))
    }

    /// Its turn in the axes to which it keeps.
    pub fn turn_now(&self, system: &System) -> Quat {
        let Vec3 { x, y, z } = self.angles;
        let has_body = system.look.as_ref().is_some_and(|look| look.body.is_some());
        let turn = if system.turn.len() == 3 || system.spin.as_ref().is_some_and(|s| s.len() == 3) {
            // Unity turns about z first, then about x, then about y.
            Quat::from_euler(EulerRot::YXZ, y, x, z)
        } else if has_body {
            Quat::from_axis_angle(self.axis, z)
        } else {
            Quat::from_rotation_z(z)
        };
        self.aim * turn
    }

    /// Whether it is one of those that shine.
    pub fn shines(&self, system: &System) -> bool {
        let light = system.light.as_ref();
        light.is_some_and(|light| chance(self.seed, Lot::Light, 0) < light.share)
    }

    fn tail_seconds(&self, system: &System) -> f32 {
        let share = system.trail.as_ref().map_or(0.0, |tail| {
            tail.share.at(0.0, chance(self.seed, Lot::Tail, 0))
        });
        share * self.life
    }

    /// The line behind it, from the particle to the end.
    pub fn line(&self, system: &System) -> Vec<Vec3> {
        let points = self.trail.iter().copied();
        end_at(self.age - self.tail_seconds(system), self.place, points)
    }
}

/// A line from its newest place back to where something was at a certain time. The points are
/// times and places, the oldest first.
pub fn end_at(
    oldest: f32,
    newest: Vec3,
    points: impl DoubleEndedIterator<Item = (f32, Vec3)>,
) -> Vec<Vec3> {
    let mut line = vec![newest];
    let mut later: Option<(f32, Vec3)> = None;
    for (time, place) in points.rev() {
        if time < oldest {
            // Its end moves on between two points.
            if let Some((next_time, next_place)) = later {
                let share = (oldest - time) / (next_time - time).max(1e-6);
                line.push(place.lerp(next_place, share.clamp(0.0, 1.0)));
            }
            break;
        }
        line.push(place);
        later = Some((time, place));
    }
    line.dedup_by(|a, b| a.distance_squared(*b) < 1e-8);
    line
}

#[cfg(test)]
mod tests {
    use super::{
        super::data::{
            Collision, Limit, Tail,
            tests::{plain, shape},
        },
        *,
    };

    const NOTHING: &Obstacles = &|_, _, _| None;

    fn cloud(system: System) -> Cloud {
        Cloud::with_dice(Arc::new(system), fastrand::Rng::with_seed(1))
    }

    fn run(cloud: &mut Cloud, seconds: f32, obstacles: &Obstacles) {
        const FRAME: f32 = 1.0 / 60.0;
        for _ in 0..(seconds / FRAME).round() as usize {
            cloud.run(FRAME, Vec3::NEG_Y * 10.0, obstacles);
        }
    }

    #[test]
    fn a_rate_gives_a_steady_stream_and_a_burst_comes_once() {
        let stream = System {
            rate: Value::always(30.0),
            bursts: vec![(0.0, Value::always(5.0))],
            seconds: 2.0,
            ..plain()
        };
        let mut cloud = cloud(stream);
        run(&mut cloud, 1.0, NOTHING);
        assert!((34..=35).contains(&cloud.particles.len()));
        run(&mut cloud, 3.0, NOTHING);
        assert!((64..=65).contains(&cloud.particles.len()));
        assert!(!cloud.is_over());
        run(&mut cloud, 9.0, NOTHING);
        assert!(cloud.is_over());
    }

    #[test]
    fn a_loop_goes_on_until_it_is_told_to_stop() {
        let mut cloud = cloud(System {
            rate: Value::always(20.0),
            bursts: Vec::new(),
            life: Value::always(0.5),
            loops: true,
            ..plain()
        });
        run(&mut cloud, 5.0, NOTHING);
        assert!((9..=11).contains(&cloud.particles.len()));
        cloud.emits = false;
        run(&mut cloud, 1.0, NOTHING);
        assert!(cloud.particles.is_empty() && !cloud.is_over());
    }

    #[test]
    fn a_system_with_a_past_is_in_full_swing_at_once() {
        let mut cloud = cloud(System {
            rate: Value::always(20.0),
            bursts: Vec::new(),
            life: Value::always(3.0),
            seconds: 5.0,
            loops: true,
            has_past: true,
            ..plain()
        });
        run(&mut cloud, 0.1, NOTHING);
        assert!((59..=61).contains(&cloud.particles.len()));
        run(&mut cloud, 1.0, NOTHING);
        assert!((59..=61).contains(&cloud.particles.len()));
    }

    #[test]
    fn a_delay_and_its_own_speed_move_the_start() {
        let mut cloud = cloud(System {
            delay: 1.0,
            speed: 2.0,
            life: Value::always(1.0),
            ..plain()
        });
        run(&mut cloud, 0.4, NOTHING);
        assert!(cloud.particles.is_empty());
        run(&mut cloud, 0.2, NOTHING);
        assert_eq!(cloud.particles.len(), 1);
        run(&mut cloud, 0.5, NOTHING);
        assert!(cloud.particles.is_empty());
    }

    #[test]
    fn gravity_pulls_and_a_limit_slows_down() {
        let mut falling = cloud(System {
            gravity: Value::always(2.0),
            ..plain()
        });
        run(&mut falling, 1.0, NOTHING);
        assert!((falling.particles[0].place.y + 10.0).abs() < 0.3);

        let limited = || {
            cloud(System {
                push: Value::always(100.0),
                limit: Some(Limit {
                    speed: Value::always(1.0),
                    dampen: 0.2,
                }),
                ..plain()
            })
        };
        let mut slowed = limited();
        run(&mut slowed, 2.0, NOTHING);
        let way = -slowed.particles[0].place.z;
        let expected = 2.0 + 99.0 / (-60.0 * 0.8_f32.ln());
        assert!((way - expected).abs() < 0.05, "{way} {expected}");
        // The same after a few long frames.
        let mut slowed = limited();
        for _ in 0..8 {
            slowed.run(0.25, Vec3::ZERO, NOTHING);
        }
        assert!((way + slowed.particles[0].place.z).abs() < 0.05);
    }

    #[test]
    fn particles_bounce_or_stay_where_they_hit() {
        let ground: &Obstacles = &|place, way, radius| {
            let distance = place.y - radius;
            (way.y < -distance).then(|| ((distance / -way.y).clamp(0.0, 1.0), Vec3::Y))
        };
        let falling = |dampen, bounce| {
            let mut above = shape(Outline::Cone);
            above.radius = 0.0;
            above.angle = 0.0;
            above.place = Vec3::Y * 3.0;
            cloud(System {
                gravity: Value::always(1.0),
                push: Value::always(4.0),
                collision: Some(Collision {
                    dampen,
                    bounce,
                    radius: 1.0,
                }),
                shape: Some(above),
                ..plain()
            })
        };
        let mut blood = falling(1.0, 0.0);
        run(&mut blood, 5.0, ground);
        let place = blood.particles[0].place;
        // It falls 2.5 m in 0.7 seconds, and its radius is half a metre.
        assert!(
            (place - Vec3::new(0.0, 0.5, -2.83)).length() < 0.1,
            "{place}"
        );
        // The thing that it lay on is gone.
        run(&mut blood, 0.5, NOTHING);
        let fallen = place - blood.particles[0].place;
        assert!(
            (fallen.y - 1.25).abs() < 0.1 && fallen.z.abs() < 1e-3,
            "{fallen}"
        );

        let mut stone = falling(0.0, 0.5);
        run(&mut stone, 0.75, ground);
        // Half of 7 metres per second, and then three frames of gravity.
        let speed = stone.particles[0].speed;
        assert!(
            (speed - Vec3::new(0.0, 3.0, -4.0)).length() < 0.05,
            "{speed}"
        );
    }

    #[test]
    fn every_shape_sends_its_particles_in_its_own_way() {
        let mut dice = fastrand::Rng::with_seed(2);
        let mut starts = |shape: Shape| -> Vec<(Vec3, Vec3)> {
            let starts = std::iter::repeat_with(|| shape.start(&mut dice));
            starts.take(200).collect()
        };
        for (place, direction) in starts(shape(Outline::Ball)) {
            assert!(place.length() <= 2.0 && direction.dot(place) > 0.0);
        }
        for (place, direction) in starts(shape(Outline::Cone)) {
            let expected = place / 2.0 * 30_f32.to_radians().tan() + Vec3::NEG_Z;
            assert!(place.z == 0.0 && direction.angle_between(expected) < 1e-3);
        }
        let mut ring = shape(Outline::Circle);
        ring.thickness = 0.1;
        ring.turn = Quat::from_rotation_x(TAU / 4.0);
        for (place, direction) in starts(ring) {
            assert!((1.79..=2.01).contains(&place.length()) && place.y.abs() < 1e-3);
            assert!(direction.angle_between(place) < 1e-2);
        }
        let mut block = shape(Outline::Box);
        block.scale = Vec3::new(10.0, 1.0, 4.0);
        block.place = Vec3::Y;
        for (place, direction) in starts(block) {
            assert!(
                ((place - Vec3::Y).abs() * 2.0)
                    .cmple(Vec3::new(10.0, 1.0, 4.0))
                    .all()
            );
            assert_eq!(direction, Vec3::NEG_Z);
        }
    }

    #[test]
    fn a_trail_is_as_long_as_its_time_allows() {
        let mut tracer = cloud(System {
            push: Value::always(500.0),
            trail: Some(Tail {
                share: Value::always(0.0025),
                step: 0.2,
                width: Value::always(1.0),
                material: 0,
            }),
            ..plain()
        });
        run(&mut tracer, 0.5, NOTHING);
        let particle = &tracer.particles[0];
        let line = particle.line(&tracer.system);
        assert_eq!(line[0], particle.place);
        // 0.025 seconds of 10 are one and a half frames.
        let length: f32 = line.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
        assert!((length - 12.5).abs() < 0.01, "{length}");
    }
}
