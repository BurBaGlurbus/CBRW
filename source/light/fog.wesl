// The fog of the original (`Fog` in `mod.rs`). It hides what is far ahead, and not what is far to
// the side.

import bevy_pbr::render::mesh_view_bindings::view;
import CBRW::light::finish::to_written;

@if(DISTANCE_FOG)
import bevy_pbr::render::mesh_view_bindings::fog;

// Metres in front of the eye.
fn depth_of(place: vec4<f32>) -> f32 {
    let turned = view.view_from_world;
    return -dot(vec4<f32>(turned[0].z, turned[1].z, turned[2].z, turned[3].z), place);
}

// How much fog leaves of something. It gets thicker with the square of the distance.
fn left_by_fog(place: vec4<f32>, density: f32) -> f32 {
    let thickness = max(depth_of(place), 0.0) * density;
    return exp(-thickness * thickness);
}

// The colour of a surface that covers this `share` of the picture, when fog leaves only `left`.
fn behind_fog(color: vec3<f32>, share: f32, left: f32) -> vec3<f32> {
@if(DISTANCE_FOG)
    return mix(to_written(fog.base_color.rgb) * share, color, mix(1.0, left, fog.base_color.a));
@if(!DISTANCE_FOG)
    return color;
}

fn in_fog(color: vec3<f32>, share: f32, place: vec4<f32>) -> vec3<f32> {
@if(DISTANCE_FOG)
    return behind_fog(color, share, left_by_fog(place, fog.be.x));
@if(!DISTANCE_FOG)
    return color;
}
