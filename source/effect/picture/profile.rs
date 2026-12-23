//! How strong the steps are. The original keeps that in the profiles of its "Post Processing Stack
//! v2" (`sharedassets0.assets`). Whatever is not here is the same in both of them, or stands
//! beside the step.

/// The numbers of a profile as they stand in the files.
#[derive(Debug, PartialEq)]
pub struct Profile {
    /// `AmbientOcclusion.intensity` and `AmbientOcclusion.thicknessModifier`.
    pub occlusion: f32,
    pub thickness: f32,
    /// `Bloom.intensity`.
    pub bloom: f32,
    /// `MotionBlur.shutterAngle` in degrees, and `MotionBlur.sampleCount`.
    pub shutter: f32,
    pub samples: u32,
    /// `AutoExposure.minLuminance`, as a power of two. The original measures how bright a picture
    /// is and makes it darker by that, but at least by this much. No room is brighter than 1.74,
    /// so it is always exactly this much.
    pub darkest: Option<f32>,
    /// `ColorGrading.contrast`, from -100 to 100.
    pub contrast: f32,
}

/// "GamePP" (#901), which nearly all cameras have.
pub const GAME: Profile = Profile {
    occlusion: 0.37,
    thickness: 1.85,
    bloom: 1.0,
    shutter: 270.0,
    samples: 10,
    darkest: None,
    contrast: 0.0,
};

/// "Cinematic" (#900), in the window where one thing is looked at.
pub const CINEMATIC: Profile = Profile {
    occlusion: 0.85,
    thickness: 1.53,
    bloom: 1.3,
    shutter: 232.0,
    samples: 9,
    darkest: Some(0.8),
    contrast: 6.0,
};

/// What the shaders make of them.
impl Profile {
    /// How much of the bloom is added (`BloomRenderer.Render` `0x804870`).
    pub fn glow(&self) -> f32 {
        (0.1 * self.bloom).exp2() - 1.0
    }

    /// The share of the time between two pictures in which light falls on them.
    pub fn shutter_time(&self) -> f32 {
        self.shutter / 360.0
    }

    /// How many samples lie on either side of a pixel.
    pub fn steps(&self) -> f32 {
        (self.samples / 2) as f32
    }

    /// What all light is multiplied with.
    pub fn exposure(&self) -> f32 {
        self.darkest.map_or(1.0, |darkest| (-darkest).exp2())
    }

    /// How much steeper the way from dark to bright gets, 1 for no change.
    pub fn steepness(&self) -> f32 {
        1.0 + 0.01 * self.contrast
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{studio::Studio, treatment::Treatment},
        *,
    };
    use bevy::prelude::*;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn the_usual_profile_changes_no_light() {
        assert_eq!([GAME.exposure(), GAME.steepness()], [1.0, 1.0]);
        assert_eq!([GAME.steps(), GAME.shutter_time()], [5.0, 0.75]);
        assert!((GAME.glow() - 0.0717735).abs() < 1e-6);
        assert!((CINEMATIC.exposure() - 0.574_349).abs() < 1e-6);
        assert_eq!(CINEMATIC.steps(), 4.0);
    }

    fn light(written: f32) -> f32 {
        Color::srgb(written, written, written).to_linear().red
    }

    fn written(light: f32) -> f32 {
        Color::linear_rgb(light, light, light).to_srgba().red
    }

    /// With the numbers of `LogC`, which Unity grades in. Nothing gets darker than black.
    fn graded(light: f32) -> f32 {
        const MIDDLE: f32 = 0.413_588_4;
        let [a, b, c, d] = [5.555_556, 0.047_996, 0.244_161, 0.386_036];
        let color = c * (a * light + b).log10() + d;
        let color = MIDDLE + (color - MIDDLE) * 1.06;
        ((10_f32.powf((color - d) / c) - b) / a).max(0.0)
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn one_thing_is_shown_darker_and_with_more_contrast() {
        // Nothing brighter than this shines at first, and nothing below it.
        let greys: Vec<f32> = (0..128).map(|value| 0.85 * value as f32 / 127.0).collect();
        let picture: Vec<_> = greys.iter().map(|&grey| [grey, grey, grey, 1.0]).collect();
        let treatment = Treatment {
            has_occlusion: false,
            profile: &CINEMATIC,
            ..default()
        };
        let mut studio = Studio::new([16, 8], treatment);
        for (grey, pixel) in greys.iter().zip(studio.develop(&picture)) {
            let expected = written(graded(0.574_349 * light(*grey)));
            // It leaves in the 255 steps of the screen.
            let error = 255.0 * (expected - pixel[1]).abs();
            assert!(error < 0.8, "{grey} became {}, not {expected}", pixel[1]);
        }
    }

    /// A floor that a wall stands on, seen from close by.
    #[test]
    #[ignore = "needs a graphics card"]
    fn corners_get_as_dark_as_the_profile_says() {
        static TWICE: Profile = Profile {
            occlusion: 2.0 * GAME.occlusion,
            ..GAME
        };
        static THIN: Profile = Profile {
            thickness: 0.2 * GAME.thickness,
            ..GAME
        };
        const GREY: f32 = 0.8;
        // The picture leaves in the 255 steps of the screen, so each number may be wrong by half of
        // one of them.
        const STEP: f32 = 1.0 / (255.0 * GREY);
        let mut studio = Studio::new([240, 160], Treatment::default());
        let plane = Plane3d::default().mesh().size(40.0, 40.0);
        let wall = Quat::from_rotation_x(FRAC_PI_2);
        let wall = Transform::from_xyz(0.0, 0.0, -4.0).with_rotation(wall);
        studio.place(plane, Transform::from_xyz(0.0, -1.0, 0.0), GREY);
        studio.place(plane, wall, GREY);
        studio.aim(Transform::IDENTITY, default());
        let [once, twice, thin] = [&GAME, &TWICE, &THIN].map(|profile| {
            studio.treat(Treatment {
                profile,
                shines: false,
                ..default()
            });
            let greys = studio.look().into_iter().map(|pixel| pixel[1]);
            greys.map(|grey| 1.0 - grey / GREY).collect::<Vec<f32>>()
        });
        let darkest = once.iter().copied().fold(0.0, f32::max);
        assert!(darkest > 0.1, "{darkest}");
        for (once, twice) in once.iter().zip(twice) {
            // What was found at several sizes is multiplied.
            let error = 0.01 + 1.5 * STEP;
            let expected = 2.0 * once - once * once - error..2.0 * once + error;
            assert!(expected.contains(&twice), "{once}, {twice}");
        }
        // Whatever is nearer than a thin thing hides less.
        let change = once.iter().zip(thin).map(|(once, thin)| once - thin);
        let [least, most] = change.fold([0.0_f32; 2], |[least, most], change| {
            [least.min(change), most.max(change)]
        });
        println!("a thin thing makes it brighter by {least} to {most}");
        assert!(least > -0.01 && most > 0.02);
    }
}
