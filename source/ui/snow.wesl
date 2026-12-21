import bevy_pbr::render::{
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var snow_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var snow_sampler: sampler;
// params = (lifetime, force_y, noise_strength, noise_freq)
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> params: vec4<f32>;

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    let v = decompress_vertex(vertex_in, vertex_in.instance_index);
    let lifetime = params.x;
    let force_y = params.y;
    let noise_amp = params.z;
    let noise_freq = params.w;

    let t = fract(v.color.r + globals.time / lifetime);
    let age = t * lifetime;
    let seed = v.color.g;

    // Fade-in & fade-out size curve matching Unity Snow ParticleSystem (#1684).
    let size_curve = smoothstep(0.0, 0.12, t) * (1.0 - smoothstep(0.82, 1.0, t));
    let scale = max(v.normal.z * size_curve, 0.0001);

    // Smooth turbulence drift + downward gravity acceleration.
    let phase = age * noise_freq * 6.2831853;
    let drift = vec3(
        sin(seed + phase) * noise_amp,
        sin(seed * 1.37 + phase * 0.83) * noise_amp,
        cos(seed * 1.71 + phase * 0.91) * noise_amp,
    );
    let center = v.position + drift + vec3(0.0, 0.5 * force_y * age * age, 0.0);

    // Camera-facing billboard quad using view basis vectors.
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    let world_pos = center + (right * v.normal.x + up * v.normal.y) * scale;

    var out: VertexOutput;
    out.position = position_world_to_clip(world_pos);
    out.world_position = vec4(world_pos, 1.0);
    out.world_normal = vec3(0.0, 0.0, 1.0);
    out.uv = v.uv;
    out.color = vec4(1.0, 1.0, 1.0, 1.0);
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = textureSample(snow_tex, snow_sampler, in.uv);
    return vec4(c.rgb, c.a * 0.92);
}
