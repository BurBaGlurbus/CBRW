//! 1:1 Lights Out minigame (`level2` Dorm).
//!
//! Plays Steam's authentic `sharedassets2.assets` `Lights` power-down sound when the Freeze
//! countdown ends, then plunges the Dorm (`CrabStandardMaterial` + `GlobalAmbientLight` +
//! `DirectionalLight`) into flickering pitch-dark emergency lighting while players brawl with
//! melee weapons until the timer expires.

use crate::{
    game::state::{ActiveModeRules, GameplayAudio, MatchPhase, MatchState},
    map::{MapStandardBatch, standard::CrabStandardMaterial},
};
use bevy::prelude::*;
use fps_controller::settings::GameSettings;

/// Dim and flicker all Dorm lighting when Lights Out enters active gameplay.
#[allow(clippy::too_many_arguments)]
pub fn tick_lights_out(
    time: Res<Time>,
    mut commands: Commands,
    audio: Res<GameplayAudio>,
    settings: Res<GameSettings>,
    mut match_state: ResMut<MatchState>,
    mut global_ambient: ResMut<GlobalAmbientLight>,
    mut dir_lights: Query<&mut DirectionalLight>,
    mut std_mats: ResMut<Assets<CrabStandardMaterial>>,
    batches_q: Query<(&MapStandardBatch, &MeshMaterial3d<CrabStandardMaterial>)>,
) {
    let ActiveModeRules::LightsOut(mut lo) = match_state.rules.clone() else {
        return;
    };

    let dt = time.delta_secs().min(0.05);
    let playing = matches!(match_state.phase, MatchPhase::Playing { .. });

    if playing && !lo.lights_off {
        lo.lights_off = true;
        if !lo.triggered_sfx {
            lo.triggered_sfx = true;
            audio.play(
                &mut commands,
                "lights",
                0.85 * settings.master_volume(),
                settings.master_volume(),
            );
            match_state.push_alert(
                "LIGHTS OUT!",
                "Survive in the dark until the timer hits zero!",
                [0.45, 0.58, 1.0],
                2.8,
            );
            match_state.push_chat("The Dorm lights shut off!", [0.55, 0.68, 1.0]);
        }
    }

    let target_dim = if lo.lights_off && playing {
        lo.flicker_phase += dt * 7.5;
        // Subtle emergency flicker in near-pitch darkness
        let flick = (lo.flicker_phase.sin() * (lo.flicker_phase * 2.7).cos()).max(0.0);
        0.09 + flick * 0.045
    } else {
        1.0
    };
    lo.dim_factor += (target_dim - lo.dim_factor) * (dt * 4.5).clamp(0.0, 1.0);

    // Apply eerie cold blue-black darkness to every `CrabStandardMaterial` map batch
    let tint = Vec3::new(0.70, 0.80, 1.15);
    let cool_blend = 1.0 - lo.dim_factor;
    let color_scale = Vec3::ONE.lerp(tint, cool_blend) * lo.dim_factor;
    for (base, handle) in &batches_q {
        if let Some(mut mat) = std_mats.get_mut(&handle.0) {
            let amb = base.base_ambient * color_scale;
            let sun = base.base_sun * (lo.dim_factor * lo.dim_factor);
            mat.uniform.ambient_refl.x = amb.x;
            mat.uniform.ambient_refl.y = amb.y;
            mat.uniform.ambient_refl.z = amb.z;
            mat.uniform.sun_color_gamma.x = sun.x;
            mat.uniform.sun_color_gamma.y = sun.y;
            mat.uniform.sun_color_gamma.z = sun.z;
        }
    }

    // Also dim `GlobalAmbientLight` and `DirectionalLight` so StandardMaterial bots & weapons blend in the dark
    global_ambient.brightness = (1100.0 * lo.dim_factor).max(65.0);
    for mut dl in &mut dir_lights {
        dl.illuminance = (2600.0 * lo.dim_factor * lo.dim_factor).max(30.0);
    }

    match_state.rules = ActiveModeRules::LightsOut(lo);
}
