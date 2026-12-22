import bevy_pbr::render::{
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var sky_cube: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var sky_sampler: sampler;
// tint_exposure = (tint.r, tint.g, tint.b, exposure)
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> tint_exposure: vec4<f32>;
// fog_color_int = (fog.r, fog.g, fog.b, fog_intensity)
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<uniform> fog_color_int: vec4<f32>;
// params = (rotation_rad, rotation_speed, fog_height, fog_smoothness)
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> params: vec4<f32>;
// extra = (fog_fill, 0, 0, 0)
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<uniform> extra: vec4<f32>;

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    let v = decompress_vertex(vertex_in, vertex_in.instance_index);
    // Keep skybox sphere centered around the camera at far distance
    let world_pos = view.world_position + v.position * 950.0;
    var out: VertexOutput;
    out.position = position_world_to_clip(world_pos);
    // Push depth to far plane (reverse-Z in Bevy: 0.0 is far plane; keep tiny epsilon > 0 so it never clips)
    out.position.z = 0.00001 * out.position.w;
    out.world_position = vec4(v.position, 1.0);
    out.world_normal = normalize(v.position);
    out.uv = v.uv;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let dir = normalize(in.world_position.xyz);
    let angle = params.x + globals.time * params.y * 0.06;
    let ca = cos(angle);
    let sa = sin(angle);
    // Rotate cubemap direction around Y (matches BOXOPHOBIC Skybox Cubemap Extended _RotationSpeed)
    // Mirror Z to match Crab Game's Z-mirrored Unity scene coordinates
    let rx = dir.x * ca - dir.z * sa;
    let rz = -(dir.x * sa + dir.z * ca);
    let sample_dir = vec3(rx, dir.y, rz);

    // Unity Skybox/Cubemap formula: tex * linear(2.0 * _TintColor) * _Exposure
    let raw = textureSample(sky_cube, sky_sampler, sample_dir).rgb;
    let sky_rgb = raw * tint_exposure.rgb * tint_exposure.w;

    // Exact BOXOPHOBIC/Skybox Cubemap Extended vertical fog horizon blend (`_FogHeight` maps over lower 0..0.5 hemisphere)
    let fog_intensity = fog_color_int.w;
    let fog_height = max(params.z, 0.001);
    let fog_smooth = max(params.w, 0.005);
    let fog_fill = extra.x;
    let h = max(dir.y, 0.0) * 2.0;
    let grad = 1.0 - smoothstep(max(0.0, fog_height - fog_smooth), fog_height + fog_smooth, h);
    let fog_t = clamp(fog_intensity * max(grad, fog_fill), 0.0, 1.0);

    // Match Bevy EV100 camera exposure so unlit skybox luminance matches lit world & DistanceFog seamlessly
    let final_rgb = mix(sky_rgb, fog_color_int.rgb, fog_t);
    return vec4(final_rgb, 1.0);
}
