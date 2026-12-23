import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{globals, lights, view},
};
import CBRW::light::finish::{finish, to_written};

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

// A sun of this many lux is as bright as white is (`light/mod.rs`).
const SUN: f32 = 3135.6;
// What everything that is no metal reflects from the front.
const PLAIN_REFLECTION: f32 = 0.2209163;

// The spot that the suns leave on something rough without a colour, as "Standard" has it. No shadow
// falls on what lets light through.
fn gloss(normal: vec3<f32>, to_eye: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var number = 0u; number < lights.n_directional_lights; number++) {
        let sun = &lights.directional_lights[number];
        let to_sun = (*sun).direction_to_light;
        let half_way = normalize(to_sun + to_eye);
        let facing = saturate(dot(normal, to_sun));
        let seen = 0.5 / (abs(dot(normal, to_eye)) + facing + 1e-5);
        let edge = pow(1.0 - saturate(dot(to_sun, half_way)), 5.0);
        sum += to_written((*sun).color.rgb / SUN) * sqrt(max(seen, 1e-4)) * facing
            * mix(PLAIN_REFLECTION, 1.0, edge);
    }
    return sum;
}

// Nothing is seen where one looks straight at the surface, and everything where one looks along
// it. Between the corners the original takes the direction of the surface as it comes, which is
// shorter than one, so that the large faces of a dome are less clear in their middle. Whatever is
// brighter than white only makes the bloom stronger.
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let to_eye = normalize(view.world_position - in.world_position.xyz);
    let aside = clamp(1.0 - dot(in.world_normal, to_eye), 0.0, 1.0);
    let alpha = aside * aside;
    let picture = textureSample(pattern, pattern_sampler, in.uv + globals.time * SPEED);
    let color = shield.color.rgb * dot(picture.rgb, GREY) + shield.rim.rgb * alpha
        + gloss(normalize(in.world_normal), to_eye);
    return finish(vec4<f32>(color * alpha, alpha));
}
