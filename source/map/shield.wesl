import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{globals, view},
};

// Colours are as the original writes them.
struct Shield {
    color: vec4<f32>,
    rim: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> shield: Shield;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var pattern: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var pattern_sampler: sampler;

// Pictures per second.
const SPEED = vec2<f32>(0.1, -0.1);
const GREY = vec3<f32>(0.299, 0.587, 0.114);

// Whatever is brighter than white only makes the bloom stronger.
fn to_light(color: vec3<f32>) -> vec3<f32> {
    let one = vec3<f32>(1.0);
    return pow(min(color, one), vec3<f32>(2.2)) + max(color - one, vec3<f32>(0.0));
}

// Nothing is seen where one looks straight at the surface, and everything where one looks along
// it. The original mixes the colours as they are written; light and strength are chosen so that
// the result is the same over black and over white.
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let to_eye = normalize(view.world_position - in.world_position.xyz);
    let aside = clamp(1.0 - dot(normalize(in.world_normal), to_eye), 0.0, 1.0);
    let alpha = aside * aside;
    let picture = textureSample(pattern, pattern_sampler, in.uv + globals.time * SPEED);
    let color = shield.color.rgb * dot(picture.rgb, GREY) + shield.rim.rgb * alpha;
    let light = to_light(color * alpha);
    let over_white = to_light(min(color * alpha + 1.0 - alpha, vec3<f32>(1.0)));
    let strength = 1.0 + min(light, vec3<f32>(1.0)) - over_white;
    return vec4<f32>(light, dot(strength, vec3<f32>(1.0 / 3.0)));
}
