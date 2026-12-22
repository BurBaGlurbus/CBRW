//! Camera shake, as the game does it.
//!
//! Crab Game uses the MilkShake library: a `Shaker` component sits on the
//! `Shake` object (`Camera -> Recoil -> Shake -> Main Camera`) and each frame
//! sets its local position and Euler angles to the sum of its running
//! `ShakeInstance`s. The game's shake component (`obf_11107`) starts instances
//! from four presets saved in `sharedassets2.assets`.
//!
//! `perlin_noise` is Unity's `Mathf.PerlinNoise`, read out of `UnityPlayer.dll`
//! (improved Perlin noise with z = 0 on |x|, |y|, then `(n + 0.69) / 1.483`).

use bevy::prelude::*;

/// Ken Perlin's permutation table (the one in `UnityPlayer.dll`).
const PERM: [u8; 256] = [
    151, 160, 137, 91, 90, 15, 131, 13, 201, 95, 96, 53, 194, 233, 7, 225, 140, 36, 103, 30, 69,
    142, 8, 99, 37, 240, 21, 10, 23, 190, 6, 148, 247, 120, 234, 75, 0, 26, 197, 62, 94, 252, 219,
    203, 117, 35, 11, 32, 57, 177, 33, 88, 237, 149, 56, 87, 174, 20, 125, 136, 171, 168, 68, 175,
    74, 165, 71, 134, 139, 48, 27, 166, 77, 146, 158, 231, 83, 111, 229, 122, 60, 211, 133, 230,
    220, 105, 92, 41, 55, 46, 245, 40, 244, 102, 143, 54, 65, 25, 63, 161, 1, 216, 80, 73, 209, 76,
    132, 187, 208, 89, 18, 169, 200, 196, 135, 130, 116, 188, 159, 86, 164, 100, 109, 198, 173,
    186, 3, 64, 52, 217, 226, 250, 124, 123, 5, 202, 38, 147, 118, 126, 255, 82, 85, 212, 207, 206,
    59, 227, 47, 16, 58, 17, 182, 189, 28, 42, 223, 183, 170, 213, 119, 248, 152, 2, 44, 154, 163,
    70, 221, 153, 101, 155, 167, 43, 172, 9, 129, 22, 39, 253, 19, 98, 108, 110, 79, 113, 224, 232,
    178, 185, 112, 104, 218, 246, 97, 228, 251, 34, 242, 193, 238, 210, 144, 12, 191, 179, 162,
    241, 81, 51, 145, 235, 249, 14, 239, 107, 49, 192, 214, 31, 181, 199, 106, 157, 184, 84, 204,
    176, 115, 121, 50, 45, 127, 4, 150, 254, 138, 236, 205, 93, 222, 114, 67, 29, 24, 72, 243, 141,
    128, 195, 78, 66, 215, 61, 156, 180,
];

fn p(i: usize) -> usize {
    PERM[i & 255] as usize
}

/// Improved-noise gradient with z = 0.
fn grad(hash: usize, x: f32, y: f32) -> f32 {
    let h = hash & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 {
        y
    } else if h == 12 || h == 14 {
        x
    } else {
        0.0
    };
    let u = if h & 1 != 0 { -u } else { u };
    let v = if h & 2 != 0 { -v } else { v };
    u + v
}

fn fade(t: f32) -> f32 {
    let t = t.min(1.0);
    (t * 6.0 - 15.0) * t + 10.0
}

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    (b - a) * t + a
}

/// `Mathf.PerlinNoise(x, y)`. Roughly 0..1; mirrored around 0 on both axes.
pub fn perlin_noise(x: f32, y: f32) -> f32 {
    let x = x.abs();
    let y = y.abs();
    let xi = x as i32;
    let yi = y as i32;
    let xf = x - xi as f32;
    let yf = y - yi as f32;
    let xi = (xi & 255) as usize;
    let yi = (yi & 255) as usize;
    let fx = xf.min(1.0);
    let fy = yf.min(1.0);
    let u = fade(fx) * (fx * fx * fx);
    let v = fade(fy) * (fy * fy * fy);
    let a = p(xi) + yi;
    let b = p(xi + 1) + yi;
    let (aa, ab, ba, bb) = (p(a), p(a + 1), p(b), p(b + 1));
    let x1 = lerp(u, grad(p(aa), xf, yf), grad(p(ba), xf - 1.0, yf));
    let x2 = lerp(
        u,
        grad(p(ab), xf, yf - 1.0),
        grad(p(bb), xf - 1.0, yf - 1.0),
    );
    (lerp(v, x1, x2) + 0.69) / 1.483
}

/// `ShakeInstance.getNoise`: Perlin mapped to about -1..1.
fn noise(x: f32, y: f32) -> f32 {
    let n = perlin_noise(x, y);
    (n - 0.5) + (n - 0.5)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShakeType {
    /// Fades in, then straight back out.
    OneShot,
    /// Fades in and holds until stopped.
    Sustained,
}

/// MilkShake `ShakePreset` / `ShakeParameters`. Influences are in Unity's axes
/// (position in metres, rotation as Euler degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShakePreset {
    pub shake_type: ShakeType,
    pub strength: f32,
    pub roughness: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub position_influence: Vec3,
    pub rotation_influence: Vec3,
}

impl ShakePreset {
    /// `pushPreset` ("Push"): used by `PushShake` from `PushPlayer` / `BouncePlayer`.
    pub const PUSH: Self = Self {
        shake_type: ShakeType::OneShot,
        strength: 1.0,
        roughness: 8.0,
        fade_in: 0.02,
        fade_out: 0.45,
        position_influence: Vec3::splat(0.2),
        rotation_influence: Vec3::new(15.0, 1.0, 1.0),
    };
    /// `damagePreset` ("Damage"): `DamageShake(d)` uses it with strength scale clamp(2d, 0.2, 1).
    pub const DAMAGE: Self = Self {
        shake_type: ShakeType::OneShot,
        strength: 0.8,
        roughness: 8.0,
        fade_in: 0.05,
        fade_out: 0.45,
        position_influence: Vec3::splat(1.0),
        rotation_influence: Vec3::splat(2.0),
    };
    /// `gunPreset` ("GunShake"): `GunShake(s)` multiplies its strength scale by s.
    pub const GUN: Self = Self {
        shake_type: ShakeType::OneShot,
        strength: 0.4,
        roughness: 8.0,
        fade_in: 0.05,
        fade_out: 0.2,
        position_influence: Vec3::new(1.0, 1.0, 0.0),
        rotation_influence: Vec3::splat(5.0),
    };
    /// `heavyShake` ("HeavyShake"): also what the crab does.
    pub const HEAVY: Self = Self {
        shake_type: ShakeType::OneShot,
        strength: 1.5,
        roughness: 7.0,
        fade_in: 0.05,
        fade_out: 1.5,
        position_influence: Vec3::new(1.0, 1.0, 0.5),
        rotation_influence: Vec3::splat(1.0),
    };
    /// "MediumShake": blocks that land.
    pub const MEDIUM: Self = Self {
        shake_type: ShakeType::OneShot,
        strength: 1.0,
        roughness: 9.0,
        fade_in: 0.05,
        fade_out: 1.0,
        position_influence: Vec3::new(1.0, 1.0, 0.5),
        rotation_influence: Vec3::splat(1.0),
    };
    /// `menuCamera` ("MenuShake", sharedassets0 #904): sustained drift on the Main Menu camera.
    pub const MENU: Self = Self {
        shake_type: ShakeType::Sustained,
        strength: 0.5,
        roughness: 0.1,
        fade_in: 2.0,
        fade_out: 2.0,
        position_influence: Vec3::new(1.0, 1.0, 0.25),
        rotation_influence: Vec3::ZERO,
    };
    /// "TrainShake" (sharedassets25 #51): the ride of Toxic Train.
    pub const TRAIN: Self = Self {
        shake_type: ShakeType::Sustained,
        strength: 0.12,
        roughness: 5.0,
        fade_in: 2.0,
        fade_out: 2.0,
        position_influence: Vec3::splat(1.0),
        rotation_influence: Vec3::new(0.5, 0.5, 0.0),
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShakeState {
    FadingIn,
    Sustained,
    FadingOut,
    Stopped,
}

/// MilkShake `ShakeInstance` (pausing is left out; the game never pauses shakes).
#[derive(Clone, Debug)]
pub struct ShakeInstance {
    pub params: ShakePreset,
    pub strength_scale: f32,
    pub roughness_scale: f32,
    pub remove_when_stopped: bool,
    pub state: ShakeState,
    base_seed: i32,
    seed1: f32,
    seed2: f32,
    seed3: f32,
    noise_timer: f32,
    fade_timer: f32,
    fade_in_time: f32,
    fade_out_time: f32,
}

impl ShakeInstance {
    /// `ShakeInstance(IShakeParameters, int? seed)`.
    pub fn new(params: ShakePreset, seed: i32) -> Self {
        let s = seed as f32;
        Self {
            params,
            strength_scale: 1.0,
            roughness_scale: 1.0,
            remove_when_stopped: false,
            state: ShakeState::FadingIn,
            base_seed: seed,
            seed1: s * 0.5,
            seed2: s / 3.0,
            seed3: s * 0.25,
            noise_timer: s,
            fade_timer: 0.0,
            fade_in_time: params.fade_in,
            fade_out_time: params.fade_out,
        }
    }

    /// `Stop(fadeOutTime, removeWhenStopped)`.
    pub fn stop(&mut self, fade_out_time: f32, remove_when_stopped: bool) {
        self.fade_out_time = fade_out_time;
        self.remove_when_stopped = remove_when_stopped;
        self.state = ShakeState::FadingOut;
    }

    fn scale(&self) -> f32 {
        self.params.strength * self.fade_timer * self.strength_scale
    }

    fn position_shake(&self) -> Vec3 {
        let (t, b) = (self.noise_timer, self.base_seed as f32);
        let k = self.scale();
        let i = self.params.position_influence;
        Vec3::new(
            k * noise(self.seed1 + t, b) * i.x,
            k * noise(b, t) * i.y,
            k * noise(t + self.seed3, b + t) * i.z,
        )
    }

    fn rotation_shake(&self) -> Vec3 {
        let (t, b) = (self.noise_timer, self.base_seed as f32);
        let k = self.scale();
        let i = self.params.rotation_influence;
        Vec3::new(
            k * noise(t - b, self.seed3) * i.x,
            k * noise(b, self.seed2 + t) * i.y,
            k * noise(b + t, t + self.seed1) * i.z,
        )
    }

    /// `UpdateShake(deltaTime)`: returns (position, Euler degrees) in Unity axes,
    /// sampled before this frame's timers advance.
    pub fn update(&mut self, dt: f32) -> (Vec3, Vec3) {
        let pos = self.position_shake();
        let rot = self.rotation_shake();

        let fade = self.fade_timer;
        self.noise_timer += fade * self.params.roughness * self.roughness_scale * dt;
        match self.state {
            ShakeState::FadingIn => {
                self.fade_timer = if self.fade_in_time > 0.0 {
                    dt / self.fade_in_time + fade
                } else {
                    1.0
                };
            }
            ShakeState::FadingOut => {
                self.fade_timer = if self.fade_out_time > 0.0 {
                    fade - dt / self.fade_out_time
                } else {
                    0.0
                };
            }
            _ => {}
        }
        self.fade_timer = self.fade_timer.clamp(0.0, 1.0);
        if self.fade_timer == 1.0 {
            match self.params.shake_type {
                ShakeType::Sustained => self.state = ShakeState::Sustained,
                ShakeType::OneShot => {
                    self.fade_out_time = self.params.fade_out;
                    self.remove_when_stopped = true;
                    self.state = ShakeState::FadingOut;
                }
            }
        } else if self.fade_timer == 0.0 {
            self.state = ShakeState::Stopped;
        }
        (pos, rot)
    }
}

/// MilkShake `Shaker`: the running shakes of one camera.
#[derive(Clone, Debug)]
pub struct Shaker {
    pub instances: Vec<ShakeInstance>,
    rng: u32,
}

impl Default for Shaker {
    fn default() -> Self {
        Self {
            instances: Vec::new(),
            rng: 0x9E37_79B9,
        }
    }
}

impl Shaker {
    /// `Shake(preset, seed = null)`: seed is `Random.Range(-10000, 10000)`.
    pub fn shake(&mut self, preset: ShakePreset) -> &mut ShakeInstance {
        // xorshift32 stands in for UnityEngine.Random.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        let seed = (self.rng % 20000) as i32 - 10000;
        self.instances.push(ShakeInstance::new(preset, seed));
        self.instances.last_mut().unwrap()
    }

    /// `Shaker.Update`: drops finished one-shots and sums the rest. Returns the
    /// `Shake` object's local position and Euler angles (Unity axes, degrees).
    pub fn update(&mut self, dt: f32) -> (Vec3, Vec3) {
        let mut pos = Vec3::ZERO;
        let mut rot = Vec3::ZERO;
        self.instances
            .retain(|s| !(s.state == ShakeState::Stopped && s.remove_when_stopped));
        for s in &mut self.instances {
            let (p, r) = s.update(dt);
            pos += p;
            rot += r;
        }
        (pos, rot)
    }

    /// The summed shake as a Bevy local offset and rotation (Z mirrored;
    /// Unity Euler order Z, X, Y).
    pub fn update_bevy(&mut self, dt: f32) -> (Vec3, Quat) {
        let (p, r) = self.update(dt);
        let pos = Vec3::new(p.x, p.y, -p.z);
        let rot = Quat::from_euler(
            EulerRot::YXZ,
            -r.y.to_radians(),
            -r.x.to_radians(),
            r.z.to_radians(),
        );
        (pos, rot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perlin_matches_unity_shape() {
        // Integer lattice points are exactly 0.69 / 1.483 in Unity.
        assert!((perlin_noise(0.0, 0.0) - 0.69 / 1.483).abs() < 1e-6);
        assert!((perlin_noise(3.0, 7.0) - 0.69 / 1.483).abs() < 1e-6);
        // Mirrored around zero.
        assert_eq!(perlin_noise(-1.3, 2.7), perlin_noise(1.3, 2.7));
        for i in 0..1000 {
            let v = perlin_noise(i as f32 * 0.137, i as f32 * 0.071);
            assert!((-0.1..=1.1).contains(&v));
        }
    }

    #[test]
    fn push_shake_fades_out() {
        let mut s = Shaker::default();
        s.shake(ShakePreset::PUSH);
        let mut t = 0.0;
        while !s.instances.is_empty() {
            s.update(1.0 / 60.0);
            t += 1.0 / 60.0;
            assert!(t < 1.0);
        }
        // 0.02 s in + 0.45 s out, sampled at 60 fps.
        assert!(t > 0.45 && t < 0.6, "{t}");
    }

    #[test]
    fn menu_shake_sustains_and_stops() {
        let mut s = Shaker::default();
        s.shake(ShakePreset::MENU);
        for _ in 0..150 {
            s.update(1.0 / 60.0);
        }
        assert_eq!(s.instances.len(), 1);
        assert_eq!(s.instances[0].state, ShakeState::Sustained);
        // CameraShakeWrap.StopShake (0xBCF9D0) fades out over 0.3 s and removes when stopped.
        s.instances[0].stop(0.3, true);
        let mut t = 0.0;
        while !s.instances.is_empty() {
            s.update(1.0 / 60.0);
            t += 1.0 / 60.0;
            assert!(t < 1.0);
        }
        assert!(t > 0.28 && t < 0.4, "{t}");
    }
}
