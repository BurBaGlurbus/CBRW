import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{globals, view},
};
import CBRW::light::finish::finish;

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

// Nothing is seen where one looks straight at the surface, and everything where one looks along
// it. Whatever is brighter than white only makes the bloom stronger.
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let to_eye = normalize(view.world_position - in.world_position.xyz);
    let aside = clamp(1.0 - dot(normalize(in.world_normal), to_eye), 0.0, 1.0);
    let alpha = aside * aside;
    let picture = textureSample(pattern, pattern_sampler, in.uv + globals.time * SPEED);
    let color = shield.color.rgb * dot(picture.rgb, GREY) + shield.rim.rgb * alpha;
    return finish(vec4<f32>(color * alpha, alpha));
}
