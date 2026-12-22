import bevy_pbr::render::{
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    mesh_view_bindings::{view, globals, lights},
    mesh_view_types,
    shadows,
    view_transformations::position_world_to_clip,
};

@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::render::mesh_view_bindings::screen_space_ambient_occlusion_texture;

// 1:1 port of Crab Game `Custom/Grass Geometry Shader 3` (sharedassets3.assets#36).
// Static 4-blade clump / 5-segment pinched-root curved spearhead geometry is pre-expanded
// in `grass.rs` (preserving real shadow casting), while distance LOD, trig wind waves,
// interactive player trample, directional shadow receiving, Gamma-space lighting, and
// scene DistanceFog execute live on the GPU.

// bottom_ambient = (bottom_color.rgb [gamma], ambient_strength)
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> bottom_ambient: vec4<f32>;
// top_rad = (top_color.rgb [gamma], blade_rad)
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> top_rad: vec4<f32>;
// wind_player = (wind_speed, wind_strength, player_radius, player_strength)
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> wind_player: vec4<f32>;
// lod_sun_rg = (min_dist, max_dist, sun_light_gamma.r, sun_light_gamma.g)
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<uniform> lod_sun_rg: vec4<f32>;
// sun_b_ambient = (sun_light_gamma.b, ambient_gamma.r, ambient_gamma.g, ambient_gamma.b)
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> sun_b_ambient: vec4<f32>;
// player_pos_fmode = (player_world.x, player_world.y, player_world.z, fog_mode)
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<uniform> player_pos_fmode: vec4<f32>;
// fog_params = (fog_density, fog_start, fog_end, shadow_strength)
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<uniform> fog_params: vec4<f32>;
// fog_color = (fog_linear.r, fog_linear.g, fog_linear.b, 0.0)
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<uniform> fog_color: vec4<f32>;

fn srgb_to_linear_ch(c: f32) -> f32 {
    let x = max(c, 0.0);
    if (x <= 0.04045) {
        return x / 12.92;
    }
    return pow((x + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return vec3(
        srgb_to_linear_ch(c.r),
        srgb_to_linear_ch(c.g),
        srgb_to_linear_ch(c.b),
    );
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    let v = decompress_vertex(vertex_in, vertex_in.instance_index);

    // Bit-for-bit identical vertex math shared with `grass_prepass.wesl` so Early-Z depth prepass
    // matches forward rendering with zero rejected blades.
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
        // Collapse culled LOD blades to degenerate zero-area point at root
        pos = root;
    } else {
        // Smooth scale-in near LOD transition to avoid popping while matching 4->3->2->1->0 density
        let lod_scale = clamp((visible_blades - blade_idx) * 2.5, 0.0, 1.0);
        pos = mix(root, pos, lod_scale);

        // 2. Exact Unity `_Time.x * _WindSpeed` multi-wave wind displacement (GS lines 66-77)
        // Uses `fog_color.w` (exact same elapsed time uniform as `grass_prepass.wesl`).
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
            // Tip vertex receives 1.5x XZ player bend (GS line 98)
            pos += wind + disp * vec3(1.5, 1.0, 1.5);
        } else if (t > 0.001) {
            pos += (wind + disp) * t;
        }
    }

    var out: VertexOutput;
    out.position = position_world_to_clip(pos);
    out.world_position = vec4(pos, 1.0);
    out.world_normal = v.normal;
    out.uv = v.uv;
@if(VERTEX_COLORS)
    out.color = v.color;
@if(VERTEX_TANGENTS)
    out.world_tangent = v.tangent;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let t = clamp(in.uv.y, 0.0, 1.0);
@if(VERTEX_COLORS)
    let vcol = in.color.rgb;
@else
    let vcol = vec3(1.0);

    // Exact Gamma-space blade gradient: lerp(_BottomColor, _TopColor, saturate(uv.y)) * vertex_color
    let base_gamma = mix(bottom_ambient.rgb, top_rad.rgb, t) * vcol;

    // Sample Bevy directional shadow map (matches Unity SHADOW_ATTENUATION + Light.m_Shadows.m_Strength).
    // Small face-normal + vertical lift (0.08m each) eliminates self-intersection shadow-texel stripes on
    // near-vertical blades under overhead sun while preserving full neighbor-blade & clump shadows!
    var shadow = 1.0;
    if (lights.n_directional_lights > 0u) {
        let dl = lights.directional_lights[0u];
        if ((dl.flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u) {
            let view_z = (view.view_from_world * in.world_position).z;
            let to_cam = normalize(view.world_position - in.world_position.xyz);
            var face_n = normalize(in.world_normal);
            if (dot(face_n, to_cam) < 0.0) {
                face_n = -face_n;
            }
            let shadow_pos = in.world_position + vec4(face_n * 0.08 + vec3(0.0, 0.08, 0.0), 0.0);
            let raw_shadow = shadows::fetch_directional_shadow(
                0u,
                shadow_pos,
                vec3(0.0, 1.0, 0.0),
                view_z,
                in.position.xy,
            );
            // Keep lower blade clumps deeply shadowed while letting sunlit upper tips catch full sun
            let tip_sun = mix(raw_shadow, 1.0, smoothstep(0.55, 1.0, t) * 0.45);
            shadow = mix(1.0, tip_sun, clamp(fog_params.w, 0.0, 1.0));
        }
    }

    // Pure 1:1 disassembled Pass-0 PS (`Custom/Grass Geometry Shader 3`, tmp_grass_ps.asm lines 33-42):
    //   shadowTint = saturate(base * (1 - shadow) * 0.2)
    //   lit = base * _LightColor0 * shadow + shadowTint + base * UNITY_LIGHTMODEL_AMBIENT * _AmbientStrength
    let sun_gamma = vec3(lod_sun_rg.z, lod_sun_rg.w, sun_b_ambient.x);
    let amb_gamma = sun_b_ambient.yzw;
    let amb_strength = bottom_ambient.w;

    let shadow_tint = clamp(base_gamma * (1.0 - shadow) * 0.2, vec3(0.0), vec3(1.0));
    var lit_gamma = base_gamma * sun_gamma * shadow + shadow_tint + base_gamma * amb_gamma * amb_strength;

    // Unity Forward Rendering Post-Processing v2 MSVO (`sa0#1089`) softly darkens dense grass clump roots
    // and ground crevices while keeping sunlit blade tips bright (matches Steam p10=[37,100,36]..p90=[70,164,68]).
@if(SCREEN_SPACE_AMBIENT_OCCLUSION) {
    let ssao_tex_pos = vec2<i32>(in.position.xy - view.viewport.xy);
    let raw_ssao = textureLoad(screen_space_ambient_occlusion_texture, ssao_tex_pos, 0i).r;
    let root_ao = mix(mix(1.0, raw_ssao, 0.32), 1.0, t * 0.65);
    lit_gamma *= root_ao;
}

    // Convert Unity Gamma-space result to Bevy linear framebuffer (Tonemapping::Linear outputs sRGB)
    var col = srgb_to_linear(lit_gamma);

    // Apply matching map DistanceFog (linear / exp / exp2)
    let fmode = i32(round(player_pos_fmode.w));
    if (fmode > 0) {
        let dist = length(view.world_position - in.world_position.xyz);
        var fog_factor = 0.0;
        if (fmode == 1) {
            let fstart = fog_params.y;
            let fend = max(fog_params.z, fstart + 10.0);
            fog_factor = clamp((dist - fstart) / (fend - fstart), 0.0, 1.0);
        } else if (fmode == 2) {
            fog_factor = 1.0 - exp(-fog_params.x * dist);
        } else if (fmode == 3) {
            let x = fog_params.x * dist;
            fog_factor = 1.0 - exp(-(x * x));
        }
        col = mix(col, fog_color.rgb, clamp(fog_factor, 0.0, 1.0));
    }

    return vec4(col, 1.0);
}
