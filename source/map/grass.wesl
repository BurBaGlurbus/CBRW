// The grass as "Custom/Grass Geometry Shader 3" draws it. A blade is as bright on both sides,
// wherever the sun stands: only shadows count, and even they are not quite dark.

import bevy_pbr::render::{
    mesh_view_bindings::lights,
    mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT,
    view_transformations::position_world_to_clip,
};
import CBRW::map::grass_wind::{Blade, grass, place_of};
import CBRW::shadow::sun::unfaded_shadow;

// A sun of this many lux is as bright as white is.
const SUN: f32 = 3135.6;
// What shines out of a shadow.
const DUSK: f32 = 0.2;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) place: vec3<f32>,
    @location(1) up: f32,
}

@vertex
fn vertex(blade: Blade) -> Corner {
    let place = place_of(blade);
    return Corner(position_world_to_clip(place), place, blade.step.y);
}

// How much of the sun arrives. Shadows do not fade out on the grass.
fn sun_at(place: vec3<f32>) -> f32 {
    let sun = &lights.directional_lights[0];
    if (lights.n_directional_lights == 0u
        || ((*sun).flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) == 0u) {
        return 1.0;
    }
    // The strength of the shadow travels where other colours keep their opacity.
    let strength = (*sun).color.a / SUN;
    return mix(1.0 - strength, 1.0, unfaded_shadow(0u, place));
}

fn to_light(written: vec3<f32>) -> vec3<f32> {
    let curve = pow((written + 0.055) / 1.055, vec3<f32>(2.4));
    return select(curve, written / 12.92, written <= vec3<f32>(0.04045));
}

@fragment
fn fragment(corner: Corner) -> @location(0) vec4<f32> {
    let color = mix(grass.bottom, grass.top, corner.up);
    let sun = sun_at(corner.place);
    let written = color * (grass.sun * sun + grass.sky) + saturate(color * DUSK * (1.0 - sun));
    return vec4<f32>(to_light(written), 1.0);
}
