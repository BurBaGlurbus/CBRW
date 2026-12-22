import bevy_pbr::{
    prepass::io::{Vertex, VertexOutput, decompress_vertex},
    render::view_transformations::position_world_to_clip,
};

// Shadow/prepass vertex shader for `Custom/Grass Geometry Shader 3` so cast grass shadows
// sway live in the wind and bend interactively around the player 1:1 with `grass.wesl`.
// Reads elapsed time from `fog_color.w` (material bind group) since shadow prepasses do not bind `globals`.

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> bottom_ambient: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> top_rad: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> wind_player: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<uniform> lod_sun_rg: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> sun_b_ambient: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<uniform> player_pos_fmode: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<uniform> fog_params: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<uniform> fog_color: vec4<f32>;

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    let v = decompress_vertex(vertex_in, vertex_in.instance_index);

    // Bit-for-bit identical vertex math shared with `grass.wesl` so DepthPrepass, NormalPrepass,
    // ShadowPrepass, and Forward rendering agree on every blade vertex.
    var pos = v.position;
@if(VERTEX_UVS_A)
    let t = v.uv.y;
@else
    let t = 0.0;
@if(VERTEX_UVS_B)
    let root_xz = v.uv_b;
@else
    let root_xz = pos.xz;
@if(VERTEX_COLORS)
    let blade_idx = v.color.a;
@else
    let blade_idx = 0.0;

    let root = vec3(root_xz.x, pos.y - t * 2.0, root_xz.y);
    let player_pos = player_pos_fmode.xyz;

    // 1. Exact camera/player distance LOD: blades = (1 - saturate((dist - _MinDist) / _MaxDist)) * 4.0
    let dist = length(root_xz - player_pos.xz);
    let min_dist = lod_sun_rg.x;
    let max_dist = max(lod_sun_rg.y, 0.001);
    let dist_fade = 1.0 - clamp((dist - min_dist) / max_dist, 0.0, 1.0);
    let visible_blades = dist_fade * 4.0;
    if (blade_idx >= visible_blades) {
        pos = root;
    } else {
        let lod_scale = clamp((visible_blades - blade_idx) * 2.5, 0.0, 1.0);
        pos = mix(root, pos, lod_scale);

        // 2. Exact Unity `_Time.x * _WindSpeed` multi-wave wind displacement (GS lines 66-77)
        let wt = (fog_color.w * 0.05) * wind_player.x;
        let wind_x = sin(wt + root_xz.x) + sin(wt + root_xz.y * 2.0) + sin(wt * 0.1 + root_xz.x);
        let wind_z = cos(wt + root_xz.x * 2.0) + cos(wt + root_xz.y);
        let wind = vec3(wind_x, 0.0, wind_z) * wind_player.y;

        // 3. Exact interactive player trample/bend (GS lines 78-87, 97-99)
        let p_radius = max(wind_player.z, 0.001);
        let p_strength = wind_player.w;
        let dis = length(player_pos - root);
        let rad_factor = 1.0 - clamp(dis / p_radius, 0.0, 1.0);
        let disp = clamp((root - player_pos) * rad_factor * p_strength, vec3(-0.8), vec3(0.8));

        if (t >= 0.999) {
            pos += wind + disp * vec3(1.5, 1.0, 1.5);
        } else if (t > 0.001) {
            pos += (wind + disp) * t;
        }
    }

    var out: VertexOutput;
    out.world_position = vec4(pos, 1.0);
    out.position = position_world_to_clip(pos);
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS)
    out.world_normal = v.normal;
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS)
    out.world_tangent = v.tangent;
@if(VERTEX_UVS_A)
    out.uv = v.uv;
@if(VERTEX_UVS_B)
    out.uv_b = v.uv_b;
@if(VERTEX_COLORS)
    out.color = v.color;
    return out;
}
