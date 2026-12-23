// Water, lava and milk, as the game's program of "Stylized/Water" computes them (sharedassets6
// #22). Light does not touch them. They show what is below them, and the deeper that is, the more
// of their own colour.

import bevy_pbr::render::{
    forward_io::{Vertex, decompress_vertex},
    mesh_functions,
    mesh_view_bindings::{globals, view},
    view_transformations::{depth_ndc_to_view_z, position_world_to_clip},
};
import CBRW::light::{
    finish::{finish, read_back},
    fog::{behind_fog, depth_of, left_by_fog},
};

@if(VIEW_TRANSMISSION_TEXTURE)
import bevy_pbr::render::mesh_view_bindings::view_transmission_texture;
@if(DEPTH_PREPASS)
import bevy_pbr::prepass::utils::prepass_depth;

// `Liquid` in `water.rs`.
struct Liquid {
    deep: vec3<f32>,
    depth_density: f32,
    far: vec3<f32>,
    distance_density: f32,
    shallow: vec3<f32>,
    foam: f32,
    edge: vec3<f32>,
    edge_depth: f32,
    waves: array<vec4<f32>, 2>,
    foam_size: f32,
    foam_speed: f32,
    foam_shift: f32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> liquid: Liquid;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var foam: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var foam_sampler: sampler;
// The second number is the density of the fog (`table` in `light/mod.rs`).
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<storage, read> lamps: array<vec4<f32>>;

// Metres that a sea is deep where there is no ground.
const BOTTOMLESS: f32 = 1e5;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) place: vec4<f32>,
    // How much the fog leaves of it.
    @location(1) left: f32,
}

// Only the corners of a mesh go up and down.
@vertex
fn vertex(packed: Vertex) -> Corner {
    let instance = packed.instance_index;
    let vertex = decompress_vertex(packed, instance);
    var out: Corner;
    out.place = mesh_functions::mesh_position_local_to_world(
        mesh_functions::get_world_from_local(instance), vec4<f32>(vertex.position, 1.0));
    let ground = out.place.xz;
    for (var number = 0u; number < 2u; number++) {
        let wave = liquid.waves[number];
        out.place.y += wave.w * sin(wave.z * globals.time + dot(ground, wave.xy));
    }
    out.position = position_world_to_clip(out.place.xyz);
    // Other surfaces have their fog at every pixel. The corners of a sea are hundreds of metres
    // apart, and it gets thicker in a straight line between them.
    out.left = left_by_fog(out.place, lamps[0].y);
    return out;
}

// The picture without the water, and how many metres of water are in front of it.
fn what_is_below(corner: Corner) -> vec4<f32> {
    var picture = vec3<f32>(0.0);
@if(VIEW_TRANSMISSION_TEXTURE)
    picture = read_back(
        textureLoad(view_transmission_texture, vec2<i32>(corner.position.xy), 0).rgb);
    var depth = BOTTOMLESS;
@if(DEPTH_PREPASS)
    depth = min(-depth_ndc_to_view_z(max(prepass_depth(corner.position, 0u), 1e-7)), BOTTOMLESS);
    return vec4<f32>(picture, abs(depth - depth_of(corner.place)));
}

// The mean of a texture that runs in four directions at once.
fn foam_at(place: vec3<f32>) -> vec3<f32> {
    // Unity's z is the other way round.
    let at = vec2<f32>(place.x, -place.z) / liquid.foam_size + vec2<f32>(0.0, liquid.foam_shift);
    let way = sqrt(0.5) * liquid.foam_speed * globals.time;
    let sum = textureSample(foam, foam_sampler, at + vec2<f32>(0.418, 0.355) - way)
        + textureSample(foam, foam_sampler, at + vec2<f32>(0.865, 0.148) + vec2<f32>(-way, way))
        + textureSample(foam, foam_sampler, at + way)
        + textureSample(foam, foam_sampler, at + vec2<f32>(0.651, 0.752) + vec2<f32>(way, -way));
    return sum.rgb / 4.0;
}

@fragment
fn fragment(corner: Corner) -> @location(0) vec4<f32> {
    let below = what_is_below(corner);
    let near = exp(-distance(view.world_position, corner.place.xyz) * liquid.distance_density);
    let clear = exp(-below.a * liquid.depth_density);
    var color = mix(liquid.deep, below.rgb * liquid.shallow, clear);
    color = mix(liquid.far, color, near);
    color += foam_at(corner.place.xyz) * near * liquid.foam;
    // Where it is flat, for example around whatever stands in it.
    color += round(exp(-below.a / liquid.edge_depth)) * liquid.edge;
    return finish(vec4<f32>(behind_fog(color, 1.0, saturate(corner.left)), 1.0));
}
