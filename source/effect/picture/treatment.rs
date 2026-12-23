//! What is done with the picture of which camera. The player's settings say so, and which of the
//! original's cameras it stands for.

use super::profile::{CINEMATIC, GAME, Profile};
use crate::ui::{fade::Wait, shaders::Missing};
use bevy::{
    camera::Hdr,
    core_pipeline::{
        prepass::{MotionVectorPrepass, NoBackgroundMotionVectors},
        tonemapping::{DebandDither, Tonemapping},
    },
    ecs::query::QueryData,
    prelude::*,
    render::{
        render_resource::{TextureFormat, TextureUsages, WgpuFeatures},
        renderer::{RenderAdapter, RenderDevice},
    },
};
use fps_controller::{online::view::View, settings::GameSettings};

/// Which of the original's cameras it stands for.
///
/// The profile "GamePP" with its bloom, its occlusion and its motion blur is there for all of
/// them but the last: the object "Managers" brings it along from the menu into every scene
/// (`Object.DontDestroyOnLoad` in its `Awake` `0xDE02B0`).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(Treatment, Still)]
pub enum Lens {
    /// "Main Camera", through which the player sees the game. During the flight over a map before
    /// a round it stands for the map's own "MapCamera".
    Eyes,
    /// The cameras of the menu and the win screen, where the profile "LobbyPP" adds a depth of
    /// field.
    Stage,
    /// Shows colours as they were drawn. The original has nothing like it, only checks do.
    Bare,
    /// The camera of the window in which one thing is looked at ("Camera (1)" #296 of `level0`).
    /// It only has the profile "Cinematic", and the player's settings do not reach that.
    Showcase,
}

/// What is done with the picture of a camera.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Treatment {
    /// Whether there is a bloom.
    pub shines: bool,
    /// Whether the bloom is "Fancy" or "Fast". The original shows the fast one for "Off", too
    /// (`PPController.SetBloom` `0x12D0FF0` only compares with 2).
    pub is_fancy: bool,
    /// Whether gaps and corners get less light.
    pub has_occlusion: bool,
    /// Whether things that move are smeared.
    pub is_smeared: bool,
    /// Whether only one distance is sharp.
    pub is_focused: bool,
    /// Whether the edges are smoothed in the finished picture.
    pub is_smoothed: bool,
    /// `Camera.farClipPlane` of the original. Here nothing ends there, but some steps measure
    /// distances with it.
    pub far: f32,
    /// How strong all of it is.
    pub profile: &'static Profile,
}

impl Default for Treatment {
    fn default() -> Self {
        Self::of(Lens::Eyes, &GameSettings::default())
    }
}

/// `GameSettings.bloom` for "Fancy".
const FANCY: usize = 2;

impl Treatment {
    fn of(lens: Lens, settings: &GameSettings) -> Self {
        if lens == Lens::Showcase {
            return Self::SHOWCASE;
        }
        let is_stage = lens == Lens::Stage;
        let is_bare = lens == Lens::Bare;
        Self {
            shines: !is_bare,
            is_fancy: settings.bloom == FANCY,
            has_occlusion: settings.ambient_occlusion && !is_bare,
            is_smeared: settings.motion_blur && !is_bare,
            is_focused: is_stage,
            is_smoothed: is_stage,
            far: if is_stage { 1000.0 } else { 3000.0 },
            profile: &GAME,
        }
    }

    const SHOWCASE: Self = Self {
        shines: true,
        is_fancy: true,
        has_occlusion: true,
        is_smeared: true,
        is_focused: false,
        is_smoothed: false,
        far: 1000.0,
        profile: &CINEMATIC,
    };

    /// Of the "MapCamera", which every map has.
    fn of_flight(settings: &GameSettings) -> Self {
        Self {
            is_focused: false,
            ..Self::of(Lens::Stage, settings)
        }
    }
}

/// Some settings want other shaders for everything that is in the picture. The original waits for
/// them. Here things would vanish until the graphics card has them, so the last finished picture
/// stays that long.
#[derive(Component, Clone, Debug, Default)]
pub enum Still {
    #[default]
    Off,
    /// The picture of this frame is kept, and the next one brings the change.
    Keeps,
    /// The kept picture of this size is shown.
    Shows(UVec2, Wait),
}

impl Still {
    /// One frame further. Returns whether the camera may change what it draws with.
    fn advance(&mut self, wants_change: bool, size: UVec2, seconds: f32, missing: usize) -> bool {
        match self {
            Self::Off if wants_change => {
                *self = Self::Keeps;
                false
            }
            Self::Off => false,
            Self::Keeps | Self::Shows(..) if wants_change => {
                *self = Self::Shows(size, Wait::default());
                true
            }
            Self::Keeps => {
                *self = Self::Off;
                false
            }
            Self::Shows(kept, wait) => {
                if *kept != size || wait.ends(seconds, missing) {
                    *self = Self::Off;
                }
                false
            }
        }
    }
}

/// How many samples per pixel the graphics card can draw with.
#[derive(Resource)]
pub struct Samples(Vec<u32>);

impl Samples {
    pub fn of(adapter: &RenderAdapter, device: &RenderDevice) -> Self {
        // Otherwise only these are allowed, whatever the card can do.
        const ALWAYS: [u32; 2] = [1, 4];
        let own = WgpuFeatures::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        let is_free = device.features().contains(own);
        let can = |format, count| {
            let features = adapter.get_texture_format_features(format);
            let is_known = features.flags.sample_count_supported(count);
            is_known && (is_free || ALWAYS.contains(&count))
        };
        let formats = [super::painter::PICTURE_FORMAT, TextureFormat::Depth32Float];
        let mut counts = vec![1, 2, 4, 8];
        counts.retain(|&count| formats.iter().all(|&format| can(format, count)));
        Self(counts)
    }

    pub fn counts(&self) -> impl Iterator<Item = u32> {
        self.0.iter().copied()
    }

    /// The next lower number, if it cannot have so many.
    fn at_most(&self, wanted: u32) -> Msaa {
        let known = self.counts().filter(|&count| count <= wanted);
        Msaa::from_samples(known.max().unwrap_or(1))
    }
}

pub fn find_samples(
    mut commands: Commands,
    adapter: Option<Res<RenderAdapter>>,
    device: Option<Res<RenderDevice>>,
) {
    if let (Some(adapter), Some(device)) = (adapter, device) {
        commands.insert_resource(Samples::of(&adapter, &device));
    }
}

/// Everything about a camera that has to do with its picture.
pub fn camera(lens: Lens) -> impl Bundle {
    (
        Camera3d {
            // Some steps want to know how far away things are.
            depth_texture_usages: (TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING)
                .into(),
            ..default()
        },
        Hdr,
        lens,
        // Until `follow` knows better, still before the first picture.
        Msaa::Off,
        // Bevy's own last steps. The original has nothing like them.
        Tonemapping::None,
        DebandDither::Disabled,
        // It would take the materials without a prepass for the sky.
        NoBackgroundMotionVectors,
    )
}

#[derive(QueryData)]
#[query_data(mutable)]
pub struct Eye {
    entity: Entity,
    lens: &'static Lens,
    camera: &'static Camera,
    treatment: &'static mut Treatment,
    msaa: &'static mut Msaa,
    still: Mut<'static, Still>,
    has_motion: Has<MotionVectorPrepass>,
}

/// `PPController` and `CurrentSettings.UpdateAntiAliasing` (`0x104F2D0`) do this whenever a
/// setting changes.
pub fn follow(
    mut commands: Commands,
    settings: Res<GameSettings>,
    samples: Option<Res<Samples>>,
    view: Option<Res<View>>,
    missing: Option<Res<Missing>>,
    time: Res<Time<Real>>,
    mut eyes: Query<Eye>,
) {
    let is_flight = matches!(view.as_deref(), Some(View::Overview { .. }));
    let missing = missing.map_or(0, |missing| missing.count());
    let usual = samples.map_or(Msaa::Off, |samples| samples.at_most(settings.aa_samples()));
    for mut eye in &mut eyes {
        let treatment = match eye.lens {
            Lens::Eyes if is_flight => Treatment::of_flight(&settings),
            &lens => Treatment::of(lens, &settings),
        };
        eye.treatment.set_if_neq(treatment);
        let msaa = match eye.lens {
            // The original draws this one into a texture with one sample.
            Lens::Showcase => Msaa::Off,
            Lens::Eyes | Lens::Stage | Lens::Bare => usual,
        };
        let wants_change = *eye.msaa != msaa || eye.has_motion != treatment.is_smeared;
        let size = eye.camera.physical_target_size().unwrap_or_default();
        let is_new = eye.still.is_added();
        let still = eye.still.bypass_change_detection();
        let may_change = still.advance(wants_change, size, time.delta_secs(), missing);
        if !(wants_change && (may_change || is_new)) {
            continue;
        }
        if is_new {
            *still = Still::Off;
        }
        eye.msaa.set_if_neq(msaa);
        let mut camera = commands.entity(eye.entity);
        if treatment.is_smeared {
            camera.insert(MotionVectorPrepass);
        } else {
            camera.remove::<MotionVectorPrepass>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn the_last_picture_stays_until_the_shaders_are_there() {
        let size = UVec2::new(16, 9);
        let mut still = Still::Off;
        assert!(!still.advance(false, size, 0.01, 0));
        // First the picture is kept, and only the next frame brings the change.
        assert!(!still.advance(true, size, 0.01, 0));
        assert!(matches!(still, Still::Keeps));
        assert!(still.advance(true, size, 0.01, 0));
        for missing in [0, 5, 3, 0, 0] {
            still.advance(false, size, 0.01, missing);
            assert!(matches!(still, Still::Shows(..)), "{missing}");
        }
        still.advance(false, size, 0.01, 0);
        assert!(matches!(still, Still::Off));
    }

    #[test]
    fn a_kept_picture_does_not_outlive_its_window() {
        let mut still = Still::Shows(UVec2::new(16, 9), Wait::default());
        still.advance(false, UVec2::new(32, 18), 0.01, 7);
        assert!(matches!(still, Still::Off));
    }

    #[test]
    fn a_card_takes_the_next_lower_number_of_samples() {
        let samples = Samples(vec![1, 4]);
        let found = [0, 2, 4, 8].map(|wanted| samples.at_most(wanted));
        assert_eq!(found, [Msaa::Off, Msaa::Off, Msaa::Sample4, Msaa::Sample4]);
    }

    /// `PPController` only knows "GamePP".
    #[test]
    fn the_settings_do_not_reach_the_window_with_one_thing() {
        let mut world = World::new();
        world.insert_resource(Samples(vec![1, 2, 4, 8]));
        world.init_resource::<Time<Real>>();
        world.insert_resource(GameSettings {
            anti_aliasing: 3,
            ambient_occlusion: false,
            motion_blur: false,
            ..default()
        });
        let eyes = [Lens::Eyes, Lens::Showcase];
        let eyes = eyes.map(|lens| world.spawn((Camera::default(), lens, Msaa::Off)).id());
        world.run_system_once(follow).unwrap();
        let found = eyes.map(|eye| {
            let treatment = world.get::<Treatment>(eye).unwrap();
            let has_motion = world.entity(eye).contains::<MotionVectorPrepass>();
            let msaa = *world.get::<Msaa>(eye).unwrap();
            (treatment.has_occlusion, has_motion, msaa)
        });
        let expected = [(false, false, Msaa::Sample8), (true, true, Msaa::Off)];
        assert_eq!(found, expected);
    }

    #[test]
    fn only_the_stage_has_a_depth_of_field() {
        let settings = GameSettings::default();
        let eyes = Treatment::of(Lens::Eyes, &settings);
        let stage = Treatment::of(Lens::Stage, &settings);
        let flight = Treatment::of_flight(&settings);
        assert_eq!(
            [eyes, stage, flight].map(|it| (it.is_focused, it.is_smoothed, it.far)),
            [
                (false, false, 3000.0),
                (true, true, 1000.0),
                (false, true, 1000.0)
            ],
        );
        // "GamePP" comes along everywhere.
        assert!(
            [eyes, stage, flight]
                .iter()
                .all(|it| it.shines && it.has_occlusion && it.is_fancy)
        );
    }

    #[test]
    fn a_bloom_that_is_off_still_shines() {
        let mut settings = GameSettings::default();
        let shown = [0, 1, 2].map(|bloom| {
            settings.bloom = bloom;
            let treatment = Treatment::of(Lens::Eyes, &settings);
            (treatment.shines, treatment.is_fancy)
        });
        assert_eq!(shown, [(true, false), (true, false), (true, true)]);
    }

    #[test]
    fn nothing_changes_a_bare_picture() {
        let settings = GameSettings {
            motion_blur: true,
            ..default()
        };
        let bare = Treatment::of(Lens::Bare, &settings);
        assert!(!bare.shines && !bare.has_occlusion && !bare.is_smeared);
        assert!(!bare.is_focused && !bare.is_smoothed);
    }
}
