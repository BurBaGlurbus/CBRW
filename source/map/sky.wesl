import bevy_pbr::render::mesh_view_bindings::{globals, view};
import bevy_render::color_operations::srgb_to_linear_rgb;

// The shader "Skybox/Cubemap Extended" with fog and rotation, worked out from the compiled one
// (sharedassets0 #519). Colours are as the original writes them.
struct Sky {
    tint: vec3<f32>,
    // Radians per second.
    speed: f32,
    fog_color: vec3<f32>,
    fog_height: f32,
    fog_power: f32,
    fog_fill: f32,
    fog_intensity: f32,
    // When the map came into the world, on the clock of the shaders.
    start: f32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> sky: Sky;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var picture: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var picture_sampler: sampler;

// The original takes the angle in degrees away from 1 in radians.
const FIRST_ANGLE = 1.0;

struct Corner {
    @builtin(position) place: vec4<f32>,
    @location(0) direction: vec3<f32>,
}

// The corners of one triangle that is larger than the screen. It is as far away as anything can
// be, so that everything else hides it.
@vertex
fn vertex(@location(0) corner: vec3<f32>) -> Corner {
    let ahead = view.view_from_clip * vec4(corner.xy, 1.0, 1.0);
    let direction = view.world_from_view * vec4(ahead.xyz / ahead.w, 0.0);
    return Corner(vec4(corner.xy, 0.0, 1.0), direction.xyz);
}

@fragment
fn fragment(in: Corner) -> @location(0) vec4<f32> {
    // The picture is made for Unity's world, whose z goes the other way.
    let way = normalize(in.direction) * vec3(1.0, 1.0, -1.0);
    let angle = FIRST_ANGLE - sky.speed * (globals.time - sky.start);
    let side = cos(angle);
    let front = sin(angle);
    let turned = vec3(way.x * side + way.z * front, way.y, way.z * side - way.x * front);
    let color = textureSample(picture, picture_sampler, turned).rgb * sky.tint;

    let above = min(pow(abs(way.y) / sky.fog_height, sky.fog_power), 1.0);
    let clear = mix(1.0, above * (1.0 - sky.fog_fill), sky.fog_intensity);
    let written = mix(sky.fog_color, color, clear);
    return vec4(srgb_to_linear_rgb(written), 1.0);
}
