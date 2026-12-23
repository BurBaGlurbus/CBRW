//! What `standard.wesl` computes, once more: for tests, for the check of what the graphics card
//! makes of it (`preview.rs`), and for whoever needs a single number. Colours are as they are
//! written.

use super::{FADING, Fog, LitMaterial, Mix};
use bevy::prelude::*;
use std::f32::consts::PI;

/// What everything that is no metal reflects from the front.
const PLAIN_REFLECTION: f32 = 0.220_916_3;

/// The curve of sRGB, which goes on beyond white.
pub fn to_light(written: Vec3) -> Vec3 {
    written.max(Vec3::ZERO).map(|part| {
        if part <= 0.04045 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    })
}

pub fn to_written(light: Vec3) -> Vec3 {
    light.max(Vec3::ZERO).map(|part| {
        if part <= 0.003_130_8 {
            part * 12.92
        } else {
            1.055 * part.powf(1.0 / 2.4) - 0.055
        }
    })
}

/// The light that stands for what a surface adds to the picture, and the share that it takes away
/// from the light behind it. Only the interface needs this: Bevy mixes it with the finished picture
/// as light, and the original as written colours. The share is chosen so that the result is right
/// over black and over white, for greys exactly.
pub fn finish(written: Vec4) -> Vec4 {
    let added = written.truncate();
    let light = to_light(added);
    let over_white = to_light((added + 1.0 - written.w).min(Vec3::ONE));
    let share = 1.0 + light.min(Vec3::ONE) - over_white;
    light.extend(share.element_sum() / 3.0)
}

/// What reaches a place of a surface.
#[derive(Debug, Clone, Copy, Default)]
pub struct Arriving {
    pub ambient: Vec3,
    /// The sum of all lamps.
    pub lamps: Vec3,
    /// What shadows leave of the sun.
    pub sun: Vec3,
    /// How much of the white haze around the main menu. There is none anywhere else.
    pub haze: f32,
}

/// Ways from a place of a surface, all of length one.
#[derive(Debug, Clone, Copy)]
pub struct Ways {
    pub normal: Vec3,
    pub to_sun: Vec3,
    pub to_eye: Vec3,
}

impl Fog {
    /// How much one still sees of something so many metres in front of the eye.
    pub fn leaves(&self, depth: f32) -> f32 {
        (-(self.density * depth).powi(2)).exp()
    }
}

/// How much of a lamp arrives at so many metres, facing it.
pub fn fades(distance: f32, range: f32) -> f32 {
    1.0 / (1.0 + FADING * (distance / range).powi(2))
}

fn fifth(x: f32) -> f32 {
    x.powi(5)
}

/// Both parts of a sun's light, for a surface with this roughness: what comes out of it, and the
/// bright spot on it. `spread` is half of what is between the sun and the eye.
fn parts(roughness: f32, ways: &Ways) -> (f32, f32, f32) {
    let between = ways.to_sun + ways.to_eye;
    let half_way = between / between.length_squared().max(0.001).sqrt();
    let to_eye = ways.normal.dot(ways.to_eye).abs();
    let to_sun = ways.normal.dot(ways.to_sun).clamp(0.0, 1.0);
    let half_up = ways.normal.dot(half_way).clamp(0.0, 1.0);
    let spread = ways.to_sun.dot(half_way).clamp(0.0, 1.0);

    let edge = 2.0 * spread * spread * roughness - 0.5;
    let diffuse = (1.0 + edge * fifth(1.0 - to_sun)) * (1.0 + edge * fifth(1.0 - to_eye));

    let rough = (roughness * roughness).max(0.002);
    let seen = 0.5
        / (to_sun * (to_eye * (1.0 - rough) + rough)
            + to_eye * (to_sun * (1.0 - rough) + rough)
            + 1e-5);
    let square = rough * rough;
    let bend = (half_up * square - half_up) * half_up + 1.0;
    let spot = square / (PI * (bend * bend + 1e-7));
    let specular = (seen * spot * PI).max(1e-4).sqrt();
    (diffuse * to_sun, specular * to_sun, spread)
}

/// The spot that a sun of the brightness 1 leaves on something wholly rough without a colour, as
/// on walls of light.
pub fn gloss(ways: &Ways) -> f32 {
    let (_, spot, spread) = parts(1.0, ways);
    spot * PLAIN_REFLECTION.lerp(1.0, fifth(1.0 - spread))
}

/// How bright the haze around the main menu is in a direction that goes so far up or down.
fn haze(up: f32, roughness: f32) -> f32 {
    let blur = roughness * (1.7 - 0.7 * roughness);
    let sharp = 1.0 - 0.93 * blur.powf(1.72);
    1.0 - 0.72 * (up * up * sharp + 0.19 * blur.powf(2.9)).sqrt()
}

/// What a surface shows of its surroundings. `left` is what it does not reflect.
fn mirrored(specular: Vec3, left: f32, roughness: f32, ways: &Ways) -> Vec3 {
    let facing = ways.normal.dot(ways.to_eye);
    let up = 2.0 * facing * ways.normal.y - ways.to_eye.y;
    let rough = (roughness * roughness).max(0.002);
    let edge = (2.0 - roughness - left).clamp(0.0, 1.0);
    let reflected = specular.lerp(Vec3::splat(edge), fifth(1.0 - facing.abs()));
    reflected * (1.0 - 0.28 * rough * roughness) * haze(up, roughness)
}

/// What a surface without textures adds to the picture, and the share that it takes away from what
/// is behind it. `fog` is there with the metres to the eye.
pub fn shown(
    material: &LitMaterial,
    arriving: &Arriving,
    ways: &Ways,
    fog: Option<(Fog, f32)>,
) -> Vec4 {
    let (base, shine) = (&material.base, &material.extension);
    let color = base.base_color.to_srgba().to_vec4();
    let (mut opacity, color) = (color.w, color.truncate());
    let is_solid = matches!(base.alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_));
    if base.unlit {
        return mixed(shine.mix, color, opacity);
    }

    let mut left = (1.0 - PLAIN_REFLECTION) * (1.0 - base.metallic);
    let mut specular = Vec3::splat(PLAIN_REFLECTION).lerp(color, base.metallic);
    let mut diffuse = color * left;
    if let Some(own) = shine.specular {
        left = 1.0 - own.max_element();
        specular = own;
        diffuse = color * (1.0 - own);
    }
    if shine.mix == Mix::Glass {
        diffuse *= opacity;
        opacity = 1.0 - left + opacity * left;
    }

    let lamps = arriving.lamps;
    let lamps = lamps * (lamps * (lamps * 0.305_306 + 0.682_171_1) + 0.012_522_878);
    let ambient = to_written(lamps + to_light(arriving.ambient));
    let (from_sun, spot, spread) = parts(base.perceptual_roughness, ways);
    let reflects = !shine.is_dull && specular != Vec3::ZERO;
    let spot = if reflects { spot } else { 0.0 };
    let reflected = specular.lerp(Vec3::ONE, fifth(1.0 - spread));
    let glow = Vec3::from(base.emissive.to_f32_array_no_alpha());
    let mirrored = arriving.haze * mirrored(specular, left, base.perceptual_roughness, ways);
    let result = diffuse * (ambient + arriving.sun * from_sun)
        + arriving.sun * spot * reflected
        + mirrored
        + glow;

    let mix = if is_solid { Mix::Solid } else { shine.mix };
    let result = match mix {
        Mix::Solid => result.extend(1.0),
        Mix::Glass => result.extend(opacity),
        _ => mixed(mix, result, opacity),
    };
    let Some((fog, depth)) = fog else {
        return result;
    };
    let share = match mix {
        Mix::Solid | Mix::Glass => 1.0,
        _ => opacity,
    };
    let seen = (fog.color * share).lerp(result.truncate(), fog.leaves(depth));
    seen.extend(result.w)
}

fn mixed(mix: Mix, color: Vec3, opacity: f32) -> Vec4 {
    let share = match mix {
        Mix::Solid | Mix::Glass | Mix::Blend => opacity,
        Mix::Veil => opacity * opacity,
        Mix::Add => 0.0,
    };
    (color * opacity).extend(share)
}

#[cfg(test)]
mod tests {
    use super::{super::lit, *};

    const FACING: Ways = Ways {
        normal: Vec3::Z,
        to_sun: Vec3::Z,
        to_eye: Vec3::Z,
    };
    /// The sun stands 60 degrees beside the way to the eye.
    const ASIDE: Ways = Ways {
        to_sun: Vec3::new(0.866_025_4, 0.0, 0.5),
        ..FACING
    };

    fn surface(color: Vec3, gloss: f32, metallic: f32) -> LitMaterial {
        lit(StandardMaterial {
            base_color: Color::srgb_from_array(color.to_array()),
            perceptual_roughness: 1.0 - gloss,
            metallic,
            ..default()
        })
    }

    fn day(ambient: f32, sun: f32) -> Arriving {
        Arriving {
            ambient: Vec3::splat(ambient),
            sun: Vec3::splat(sun),
            ..default()
        }
    }

    fn near(found: Vec4, expected: [f32; 4]) {
        let expected = Vec4::from(expected);
        let error = (found - expected).abs().max_element();
        assert!(error < 1e-4, "{found} instead of {expected}");
    }

    /// Worked out by hand: what is not reflected (0.779084) of both lights, and half of the sun's
    /// reflection (0.220916), because a wholly rough surface shows a spot of a quarter's root.
    #[test]
    fn a_white_wall_is_as_bright_as_the_sum_of_its_lights() {
        let white = surface(Vec3::ONE, 0.0, 0.0);
        let bright = 0.779_084 * 0.9 + 0.5 * 0.4 * 0.220_916;
        near(
            shown(&white, &day(0.5, 0.4), &FACING, None),
            [bright, bright, bright, 1.0],
        );
        // The shade only misses the sun.
        let shade = 0.779_084 * 0.5;
        near(
            shown(&white, &day(0.5, 0.0), &FACING, None),
            [shade, shade, shade, 1.0],
        );
        // Rough things are a little brighter from aside than the slope alone would make them:
        // 0.5 * (1 + 0.5^5), and a spot of 0.5 * (1/3)^0.5.
        let aside = 0.779_084 * 0.515_625 + 0.288_673 * 0.220_950;
        near(
            shown(&white, &day(0.0, 1.0), &ASIDE, None),
            [aside, aside, aside, 1.0],
        );
    }

    /// The same spot as on a white wall, for whatever has only this.
    #[test]
    fn a_wall_of_light_has_the_gloss_of_a_rough_surface() {
        assert!((gloss(&FACING) - 0.5 * 0.220_916).abs() < 1e-4);
        assert!((gloss(&ASIDE) - 0.288_673 * 0.220_950).abs() < 1e-4);
        // Nothing where it looks away from the sun.
        let away = Ways {
            to_sun: Vec3::NEG_Z,
            ..FACING
        };
        assert_eq!(gloss(&away), 0.0);
    }

    /// Metal has no colour of its own but gives one to what it reflects. With half the smoothness
    /// the spot is twice as bright as the sun.
    #[test]
    fn metal_only_reflects() {
        let gold = surface(Vec3::new(0.8, 0.6, 0.2), 0.5, 1.0);
        near(
            shown(&gold, &day(0.9, 0.4), &FACING, None),
            [0.64, 0.48, 0.16, 1.0],
        );
        let mut dull = gold.clone();
        dull.extension.is_dull = true;
        near(
            shown(&dull, &day(0.9, 0.4), &FACING, None),
            [0.0, 0.0, 0.0, 1.0],
        );
        // The "Specular setup" says itself what it reflects.
        let mut own = surface(Vec3::ONE, 0.5, 0.0);
        own.extension.specular = Some(Vec3::new(0.5, 0.25, 0.0));
        near(
            shown(&own, &day(0.5, 0.0), &FACING, None),
            [0.25, 0.375, 0.5, 1.0],
        );
        near(
            shown(&own, &day(0.0, 0.2), &FACING, None),
            [0.3, 0.25, 0.2, 1.0],
        );
    }

    /// Unity's own picture has 0.6353 straight above for a wholly rough surface, 0.6819 straight
    /// ahead, and 0.9469 and 0.3058 for one with a roughness of 0.168.
    #[test]
    fn surfaces_of_the_main_menu_show_a_white_haze() {
        for (up, roughness, expected) in [
            (1.0, 1.0, 0.6353),
            (0.0, 1.0, 0.6819),
            (0.0, 0.168, 0.9469),
            (-1.0, 0.168, 0.3058),
        ] {
            let found = haze(up, roughness);
            assert!((found - expected).abs() < 0.01, "{found} at {up}");
        }
        let mut arriving = day(0.0, 0.0);
        arriving.haze = 1.0;
        // 0.220916 of the haze straight ahead (1 - 0.72 * 0.19^0.5), and roughness takes 0.28.
        let black = surface(Vec3::ZERO, 0.0, 0.0);
        let shown_by_rough = 0.220_916 * 0.72 * 0.686_159;
        near(
            shown(&black, &arriving, &FACING, None),
            [shown_by_rough, shown_by_rough, shown_by_rough, 1.0],
        );
        // A mirror shows it as it is, in its own colour.
        let gold = surface(Vec3::new(0.8, 0.6, 0.2), 1.0, 1.0);
        near(shown(&gold, &arriving, &FACING, None), [0.8, 0.6, 0.2, 1.0]);
        // From aside everything mirrors more: the cosine is a half, so 1 / 32 of the way to all.
        let from_aside = Ways {
            to_eye: Vec3::new(0.866_025_4, 0.0, 0.5),
            ..FACING
        };
        let wet = surface(Vec3::ZERO, 1.0, 0.0);
        let more = 0.220_916 + 0.779_084 / 32.0;
        near(
            shown(&wet, &arriving, &from_aside, None),
            [more, more, more, 1.0],
        );
    }

    #[test]
    fn lamps_add_their_light_to_the_ambient_one() {
        let white = surface(Vec3::ONE, 0.0, 0.0);
        // At half its range a lamp has 4 / 29 of its brightness.
        assert!((fades(5.0, 10.0) - 4.0 / 29.0).abs() < 1e-6);
        let mut arriving = day(0.5, 0.0);
        arriving.lamps = Vec3::splat(0.5);
        // As light these are 0.214041 and 0.214968, and both together 0.686504 as it is written.
        let both = 0.779_084 * 0.686_504;
        near(
            shown(&white, &arriving, &FACING, None),
            [both, both, both, 1.0],
        );
    }

    #[test]
    fn fog_gets_thicker_with_the_square_of_the_distance() {
        let fog = Fog {
            color: Vec3::new(0.5, 0.75, 1.0),
            density: 0.01,
        };
        let black = surface(Vec3::ZERO, 0.0, 0.0);
        // Half of the white fog of this depth covers the surface.
        let depth = 100.0 * 2.0_f32.ln().sqrt();
        near(
            shown(&black, &day(0.5, 0.0), &FACING, Some((fog, depth))),
            [0.25, 0.375, 0.5, 1.0],
        );
        let mut half = black.clone();
        half.base.base_color.set_alpha(0.5);
        half.base.alpha_mode = AlphaMode::Premultiplied;
        half.extension.mix = Mix::Blend;
        near(
            shown(&half, &day(0.5, 0.0), &FACING, Some((fog, depth))),
            [0.125, 0.1875, 0.25, 0.5],
        );
    }

    /// Clear glass still takes away what it reflects, and shows the sun.
    #[test]
    fn glass_keeps_its_reflections() {
        let mut glass = surface(Vec3::ONE, 0.0, 0.0);
        glass.base.base_color.set_alpha(0.0);
        glass.base.alpha_mode = AlphaMode::Premultiplied;
        glass.extension.mix = Mix::Glass;
        let spot = 0.5 * 0.4 * 0.220_916;
        near(
            shown(&glass, &day(0.5, 0.4), &FACING, None),
            [spot, spot, spot, 0.220_916],
        );
        glass.base.base_color.set_alpha(0.5);
        let share = 0.220_916 + 0.5 * 0.779_084;
        near(
            shown(&glass, &day(0.5, 0.0), &FACING, None),
            [0.194_771, 0.194_771, 0.194_771, share],
        );
    }

    #[test]
    fn the_interface_mixes_light_like_written_colours() {
        for (shade, opacity) in [(1.0, 0.5), (0.3, 0.8), (0.0, 0.4), (0.7, 1.0)] {
            for mix in [Mix::Blend, Mix::Veil, Mix::Add] {
                let written = mixed(mix, Vec3::splat(shade), opacity);
                let light = finish(written);
                for behind in [0.0, 1.0] {
                    let expected = (written.x + behind * (1.0 - written.w)).min(1.0);
                    let found = light.x + to_light(Vec3::splat(behind)).x * (1.0 - light.w);
                    let found = to_written(Vec3::splat(found)).x.min(1.0);
                    assert!(
                        (found - expected).abs() < 1e-3,
                        "{written} over {behind}: {found}"
                    );
                }
            }
        }
        for number in 0..=30 {
            let written = Vec3::splat(number as f32 / 10.0);
            assert!(
                (to_written(to_light(written)) - written)
                    .abs()
                    .max_element()
                    < 1e-5
            );
        }
    }
}
