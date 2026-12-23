//! What is done with the picture of which camera. The player's settings say so, and which of the
//! original's cameras it stands for.

use super::MATERIALS_WRITE_LIGHT;
use bevy::{
    camera::Hdr,
    core_pipeline::tonemapping::{DebandDither, Tonemapping},
    prelude::*,
    render::render_resource::TextureUsages,
};
use fps_controller::settings::GameSettings;

/// Which of the original's cameras it stands for.
///
/// The profile "GamePP" with its bloom and its occlusion is there for all of them: the object
/// "Managers" brings it along from the menu into every scene (`Object.DontDestroyOnLoad` in its
/// `Awake` `0xDE02B0`).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(Treatment)]
pub enum Lens {
    /// "Main Camera", through which the player sees the game.
    Eyes,
    /// The cameras of the menu and the win screen.
    Stage,
}

/// What is done with the picture of a camera.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Treatment {
    /// [`MATERIALS_WRITE_LIGHT`], except in tests.
    pub holds_light: bool,
    /// Whether the bloom is "Fancy" or "Fast". The original shows the fast one for "Off", too
    /// (`PPController.SetBloom` `0x12D0FF0` only compares with 2).
    pub is_fancy: bool,
    /// Whether gaps and corners get less light.
    pub has_occlusion: bool,
    /// `Camera.farClipPlane` of the original. Here nothing ends there, but some steps measure
    /// distances with it.
    pub far: f32,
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
        let is_stage = lens == Lens::Stage;
        Self {
            holds_light: MATERIALS_WRITE_LIGHT,
            is_fancy: settings.bloom == FANCY,
            has_occlusion: settings.ambient_occlusion,
            far: if is_stage { 1000.0 } else { 3000.0 },
        }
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
        Msaa::Off,
        // Bevy's own last steps. The original has nothing like them.
        Tonemapping::None,
        DebandDither::Disabled,
    )
}

/// `PPController` does this whenever a setting changes.
pub fn follow(settings: Res<GameSettings>, mut eyes: Query<(&Lens, &mut Treatment)>) {
    for (&lens, mut treatment) in &mut eyes {
        treatment.set_if_neq(Treatment::of(lens, &settings));
    }
}
