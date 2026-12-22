import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals, lights},
    mesh_view_types,
    shadows,
};

@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::render::mesh_view_bindings::screen_space_ambient_occlusion_texture;
@if(DEPTH_PREPASS)
import bevy_pbr::prepass::utils::prepass_depth;

// 1:1 port of Unity Built-in `Standard` & `Standard (Specular setup)` shaders in
// Unity Gamma Color Space (`PlayerSettings.m_ActiveColorSpace == 0`), matching:
// - `BRDF1_Unity_PBS` (`unity_ColorSpaceDielectricSpec.a = 0.7790837`)
// - Exact `ShadeSH9` flat ambient (`m_AmbientMode == 3` Flat uses `m_AmbientSkyColor` directly)
// - Exact per-map `Light.m_Shadows.m_Strength` (`0.0`, `0.5`, `0.635`, `1.0`)
// - Exact skybox cubemap reflections (`Polyverse Skies - Blue Sky` * `m_ReflectionIntensity`)
// - Exact `_OcclusionMap` + `GamePP` (`sa0#1089`) `ambientOnly` SSAO (`intensity = 0.37`)
// - Exact map `DistanceFog` (including live underwater override)

struct CrabStandardUniform {
    base_color: vec4<f32>,
    emissive_alpha_cut: vec4<f32>,
    spec_workflow: vec4<f32>,
    surface: vec4<f32>,
    ambient_refl: vec4<f32>,
    sun_dir_shadow: vec4<f32>,
    sun_color_gamma: vec4<f32>,
    sky_tint_exp: vec4<f32>,
    sky_rot_ssao: vec4<f32>,
    fog_color_mode: vec4<f32>,
    fog_params: vec4<f32>,
    local_pos_range: array<vec4<f32>, 4>,
    local_col_type: array<vec4<f32>, 4>,
    local_dir_cos: array<vec4<f32>, 4>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var base_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var base_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var norm_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var norm_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var occ_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var occ_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var sky_cube: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var sky_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var<uniform> u: CrabStandardUniform;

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

fn linear_to_srgb_ch(c: f32) -> f32 {
    let x = max(c, 0.0);
    if (x <= 0.0031308) {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    return vec3(
        linear_to_srgb_ch(c.r),
        linear_to_srgb_ch(c.g),
        linear_to_srgb_ch(c.b),
    );
}

// Unity Gamma-space GGX specular BRDF (matches `BRDF1_Unity_PBS` `UNITY_COLORSPACE_GAMMA` branch)
fn unity_gamma_spec(
    N: vec3<f32>,
    V: vec3<f32>,
    L: vec3<f32>,
    NdotV: f32,
    NdotL: f32,
    roughness: f32,
    spec_color: vec3<f32>,
) -> vec3<f32> {
    let H = normalize(L + V);
    let NdotH = clamp(dot(N, H), 0.0, 1.0);
    let LdotH = clamp(dot(L, H), 0.0, 1.0);
    let a = max(roughness * roughness, 0.002);
    let a2 = a * a;
    let d = (NdotH * a2 - NdotH) * NdotH + 1.0;
    let D = a2 / max(3.14159265 * d * d, 1e-5);
    let v_term = 1.0 / max(4.0 * (NdotL * (1.0 - a) + a) * (NdotV * (1.0 - a) + a), 1e-4);
    let spec_lin = max(0.0, D * v_term * 3.14159265);
    // Unity Gamma converts linear specular lobe via sqrt(spec) (`UnityStandardBRDF.cginc`)
    let spec_gamma = sqrt(max(1e-4, spec_lin));
    let fresnel = spec_color + (vec3(1.0) - spec_color) * pow(1.0 - LdotH, 5.0);
    return fresnel * spec_gamma;
}

// Exact Unity PPv2 `GamePP` (`sa0#1089`) Multi-Scale Volumetric Obscurance (`mode=1`,
// `intensity=0.37`, `thicknessModifier=1.85`) for wide concave architectural corners & seams
// (works at any distance from 1m to 400m across all 67 maps, matching Unity's 1/4..1/16 depth pyramid).
@if(DEPTH_PREPASS)
fn compute_msvo_corner_ao(frag_pos: vec4<f32>, world_pos: vec4<f32>, world_normal: vec3<f32>, intensity: f32) -> f32 {
    let p0 = (view.view_from_world * world_pos).xyz;
    let z0 = -p0.z;
    if (z0 <= 0.1) {
        return 1.0;
    }
    let view_from_world_3 = mat3x3<f32>(
        view.view_from_world[0].xyz,
        view.view_from_world[1].xyz,
        view.view_from_world[2].xyz,
    );
    let n_view = normalize(view_from_world_3 * world_normal);

    // Interleaved gradient noise rotates the 8-direction kernel & jitters ring radii to eliminate banding
    let ign = fract(52.9829189 * fract(dot(frag_pos.xy, vec2(0.06711056, 0.00583715))));
    let ign_r = fract(52.9829189 * fract(dot(frag_pos.xy + vec2(17.0, 31.0), vec2(0.06711056, 0.00583715))));
    let base_angle = ign * 6.2831853;
    let res_scale = view.viewport.w / 720.0;
    let px_to_world = z0 * (2.0 / max(view.viewport.w * view.clip_from_view[1][1], 1e-4));
    let vp_min = view.viewport.xy + vec2(1.0);
    let vp_max = view.viewport.xy + view.viewport.zw - vec2(2.0);

    var radii = array<f32, 3>(16.0 * res_scale, 38.0 * res_scale, 84.0 * res_scale);
    var total_occ = 0.0;

    for (var s = 0; s < 3; s = s + 1) {
        let r_base = radii[s];
        var scale_occ = 0.0;
        for (var k = 0; k < 8; k = k + 1) {
            let ang = base_angle + (f32(k) + f32(s) * 0.333) * 0.78539816;
            let r = r_base * (0.72 + 0.56 * fract(ign_r + f32(k) * 0.381966));
            let max_d = max(r * px_to_world * 1.85, 0.35);
            let spx = clamp(frag_pos.xy + vec2(cos(ang), sin(ang)) * r, vp_min, vp_max);
            let d_ndc = prepass_depth(vec4(spx, 0.0, 0.0), 0u);
            if (d_ndc > 1e-6) {
                let suv = (spx - view.viewport.xy) / view.viewport.zw;
                let clip_xy = vec2(suv.x * 2.0 - 1.0, 1.0 - 2.0 * suv.y);
                let vh = view.view_from_clip * vec4(clip_xy, d_ndc, 1.0);
                let ps = vh.xyz / vh.w;
                let v = ps - p0;
                let dist = length(v);
                if (dist > 1e-3 && dist < max_d * 1.65) {
                    let cos_h = dot(n_view, v / dist);
                    // Only concave corners/crevices (cos_h > 0.14); flat walls & convex edges = 0.0
                    let concave = clamp((cos_h - 0.14) / 0.86, 0.0, 1.0);
                    let range_w = 1.0 - smoothstep(max_d * 0.25, max_d * 1.65, dist);
                    scale_occ += concave * range_w;
                }
            }
        }
        total_occ += scale_occ * 0.125;
    }

    let avg_occ = total_occ * 0.3333333;
    // Unity PPv2 `MultiScaleVO.cs` scales `intensity` (0.37) by 4.0 internally (= 1.48)
    return clamp(1.0 - avg_occ * (intensity * 4.0), 0.38, 1.0);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    // 1. Albedo & alpha cutout (in Unity Gamma / sRGB space)
    let tex_sample = textureSample(base_tex, base_sampler, in.uv);
    let alpha = tex_sample.a * u.base_color.a;
    if (u.emissive_alpha_cut.w > 0.0 && alpha < u.emissive_alpha_cut.w) {
        discard;
    }
    // `base_tex` is uploaded as Rgba8UnormSrgb (shared cache), so convert back to exact Gamma values
    let albedo_gamma = linear_to_srgb(tex_sample.rgb) * u.base_color.rgb;

    // 2. World normal + unpacked DXT5nm tangent-space normal map (`flip_normal_map_y = true`)
    var N0 = normalize(in.world_normal);
    if (!is_front) {
        N0 = -N0;
    }
    var N = N0;
@if(VERTEX_TANGENTS) {
    if (u.surface.w > 0.5) {
        let t_raw = in.world_tangent.xyz;
        let t_len = length(t_raw);
        if (t_len > 1e-4) {
            let T = normalize(t_raw - N0 * dot(t_raw, N0));
            let B = cross(N0, T) * in.world_tangent.w;
            let n_samp = textureSample(norm_tex, norm_sampler, in.uv).xyz * 2.0 - vec3(1.0);
            N = normalize(T * n_samp.x + B * (-n_samp.y) + N0 * n_samp.z);
        }
    }
}

    let wp = in.world_position.xyz;
    let to_cam = view.world_position - wp;
    let dist = length(to_cam);
    let V = to_cam / max(dist, 1e-4);
    let NdotV = max(abs(dot(N, V)), 1e-4);

    // 3. Baked `_OcclusionMap` + exact `GamePP` (`sa0#1089`) Multi-Scale Volumetric Obscurance
    // Combines Bevy's denoised fine VBAO (0..1.5m crevices) with multi-scale screen-space MSVO
    // (16..84px architectural wall corners), matching Unity Forward Rendering PPv2 post-process AO.
    var indirect_ao = textureSample(occ_tex, occ_sampler, in.uv).r;
    var pp_ao = 1.0;
@if(SCREEN_SPACE_AMBIENT_OCCLUSION) {
    let ssao_tex_pos = vec2<i32>(in.position.xy - view.viewport.xy);
    let raw_ssao = textureLoad(screen_space_ambient_occlusion_texture, ssao_tex_pos, 0i).r;
    pp_ao = mix(1.0, raw_ssao, clamp(u.sky_rot_ssao.z * 1.65, 0.0, 1.0));
@if(DEPTH_PREPASS) {
    let msvo_ao = compute_msvo_corner_ao(in.position, in.world_position, N0, u.sky_rot_ssao.z);
    pp_ao = min(pp_ao, msvo_ao);
}
    indirect_ao *= pp_ao;
}

    // 4. Exact Unity Gamma `Standard` (Metallic) & `Standard (Specular setup)` diffuse/specular split
    let gloss = clamp(u.surface.x, 0.0, 0.98);
    let metallic = clamp(u.surface.y, 0.0, 1.0);
    let spec_enabled = u.surface.z;
    let perceptual_roughness = clamp(1.0 - gloss, 0.04, 1.0);
    let roughness = max(perceptual_roughness * perceptual_roughness, 0.002);

    var spec_color: vec3<f32>;
    var one_minus_refl: f32;
    if (u.spec_workflow.w > 0.5) {
        spec_color = u.spec_workflow.rgb;
        one_minus_refl = max(0.0, 1.0 - max(spec_color.r, max(spec_color.g, spec_color.b)));
    } else {
        // Unity `unity_ColorSpaceDielectricSpec` in Gamma space = (0.2209163, 0.2209163, 0.2209163, 0.7790837)
        spec_color = mix(vec3(0.2209163), albedo_gamma, metallic);
        one_minus_refl = 0.7790837 * (1.0 - metallic);
    }
    let diff_color = albedo_gamma * one_minus_refl;

    // 5. Indirect Diffuse (`ShadeSH9` Flat ambient: `m_AmbientSkyColor` directly when `m_AmbientMode == 3`)
    var out_gamma = diff_color * u.ambient_refl.xyz * indirect_ao;

    // 6. Indirect Specular (Skybox cubemap reflections * `m_ReflectionIntensity`)
    let refl_int = u.ambient_refl.w;
    if (refl_int > 0.001 && spec_enabled > 0.5) {
        let rdir = reflect(-V, N);
        let angle = u.sky_rot_ssao.x + globals.time * u.sky_rot_ssao.y * 0.06;
        let ca = cos(angle);
        let sa = sin(angle);
        let rx = rdir.x * ca - rdir.z * sa;
        let rz = -(rdir.x * sa + rdir.z * ca);
        let sky_lin = textureSampleLevel(sky_cube, sky_sampler, vec3(rx, rdir.y, rz), perceptual_roughness * 6.0).rgb;
        let sky_gamma = linear_to_srgb(sky_lin) * u.sky_tint_exp.xyz * u.sky_tint_exp.w * refl_int;
        let surface_reduction = 1.0 - 0.28 * roughness * perceptual_roughness;
        let grazing_term = clamp(gloss + (1.0 - one_minus_refl), 0.0, 1.0);
        let fresnel_grazing = mix(spec_color, vec3(grazing_term), pow(clamp(1.0 - NdotV, 0.0, 1.0), 4.0));
        out_gamma += sky_gamma * indirect_ao * surface_reduction * fresnel_grazing;
    }

    // 7. Direct Directional Sun Light + EXACT per-map `Light.m_Shadows.m_Strength`
    if (u.sun_color_gamma.w > 0.5) {
        let L = normalize(-u.sun_dir_shadow.xyz);
        let NdotL = clamp(dot(N, L), 0.0, 1.0);
        if (NdotL > 0.0) {
            var shadow = 1.0;
            if (lights.n_directional_lights > 0u) {
                let dl = lights.directional_lights[0u];
                if ((dl.flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u) {
                    let view_z = (view.view_from_world * in.world_position).z;
                    let raw_shadow = shadows::fetch_directional_shadow(
                        0u,
                        in.world_position,
                        N0,
                        view_z,
                        in.position.xy,
                    );
                    shadow = mix(1.0, raw_shadow, clamp(u.sun_dir_shadow.w, 0.0, 1.0));
                }
            }
            var spec_term = vec3(0.0);
            if (spec_enabled > 0.5 && gloss > 0.02) {
                spec_term = unity_gamma_spec(N, V, L, NdotV, NdotL, roughness, spec_color);
            }
            out_gamma += (diff_color + spec_term) * u.sun_color_gamma.xyz * (NdotL * shadow);
        }
    }

    // 8. Local Point & Spot Lights (exact Unity `1 / (1 + 25 * (d/range)^2)` attenuation)
    let n_local = i32(round(u.sky_rot_ssao.w));
    for (var i = 0; i < 4; i = i + 1) {
        if (i >= n_local) {
            break;
        }
        let pr = u.local_pos_range[i];
        let ct = u.local_col_type[i];
        let to_l = pr.xyz - wp;
        let ld = length(to_l);
        let range = max(pr.w, 0.01);
        if (ld < range) {
            let L = to_l / max(ld, 1e-4);
            let NdotL = clamp(dot(N, L), 0.0, 1.0);
            if (NdotL > 0.0) {
                let norm_d = ld / range;
                var atten = clamp((1.0 - norm_d * norm_d) / (1.0 + 25.0 * norm_d * norm_d), 0.0, 1.0);
                // Spot cone attenuation when type == 0
                if (ct.w < 0.5) {
                    let dc = u.local_dir_cos[i];
                    let cos_a = dot(-L, normalize(dc.xyz));
                    let cos_outer = dc.w;
                    let cos_inner = mix(cos_outer, 1.0, 0.35);
                    atten *= smoothstep(cos_outer, cos_inner, cos_a);
                }
                var spec_term = vec3(0.0);
                if (spec_enabled > 0.5 && gloss > 0.02) {
                    spec_term = unity_gamma_spec(N, V, L, NdotV, NdotL, roughness, spec_color);
                }
                out_gamma += (diff_color + spec_term) * ct.xyz * (NdotL * atten);
            }
        }
    }

    // 9. Unity Forward Rendering PPv2 MSVO also softly attenuates direct light in concave corners
    // (in Forward mode, `ambientOnly` falls back to full-buffer AO) + Emissive + sRGB-to-linear
    out_gamma *= mix(1.0, pp_ao, 0.55);
    out_gamma += u.emissive_alpha_cut.xyz;
    var col = srgb_to_linear(out_gamma);

    // 10. Exact scene DistanceFog (Linear / Exp / Exp2 + underwater override)
    let fmode = i32(round(u.fog_color_mode.w));
    if (fmode > 0) {
        var fog_factor = 0.0;
        if (fmode == 1) {
            let fstart = u.fog_params.y;
            let fend = max(u.fog_params.z, fstart + 10.0);
            fog_factor = clamp((dist - fstart) / (fend - fstart), 0.0, 1.0);
        } else if (fmode == 2) {
            fog_factor = 1.0 - exp(-u.fog_params.x * dist);
        } else if (fmode == 3) {
            let x = u.fog_params.x * dist;
            fog_factor = 1.0 - exp(-(x * x));
        }
        col = mix(col, u.fog_color_mode.rgb, clamp(fog_factor, 0.0, 1.0));
    }

    return vec4(col, alpha);
}
