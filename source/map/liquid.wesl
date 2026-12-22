import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals},
};

// deep_kind = (deep.r, deep.g, deep.b, kind: 0=water, 1=underwater, 2=lava, 3=milk)
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> deep_kind: vec4<f32>;
// shallow_pad = (shallow.r, shallow.g, shallow.b, fog_mode: 0=none, 1=linear, 2=exp, 3=exp2)
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> shallow_mode: vec4<f32>;
// far_density = (far.r, far.g, far.b, fog_density)
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> far_density: vec4<f32>;
// foam_start = (foam.r, foam.g, foam.b, fog_start)
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<uniform> foam_start: vec4<f32>;
// fog_color_end = (fog.r, fog.g, fog.b, fog_end)
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> fog_color_end: vec4<f32>;
// sun_dir = (dir.x, dir.y, dir.z, 0)
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<uniform> sun_dir: vec4<f32>;

fn hash2(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2(1.0, 0.0));
    let c = hash2(i + vec2(0.0, 1.0));
    let d = hash2(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < 3; i = i + 1) {
        v += amp * value_noise(q);
        q = q * 2.03 + vec2(17.1, 9.2);
        amp *= 0.5;
    }
    return v;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let wp = in.world_position.xyz;
    let to_cam = view.world_position - wp;
    let dist = length(to_cam);
    let V = to_cam / max(dist, 0.0001);
    let kind = i32(round(deep_kind.w));
    let t = globals.time;

    var col = deep_kind.rgb;
    var alpha = 1.0;

    if (kind == 0) {
        // Stylized Watertest: crisp turquoise-cyan waves, fresnel horizon sheen, subtle sun glint
        let uv1 = wp.xz * 0.11 + vec2(t * 0.35, t * 0.22);
        let uv2 = wp.xz * 0.18 - vec2(t * 0.28, -t * 0.31);
        let w1 = fbm(uv1);
        let w2 = fbm(uv2);
        let wave = (w1 + w2) * 0.5;
        let fresnel = pow(clamp(1.0 - max(dot(vec3(0.0, 1.0, 0.0), V), 0.0), 0.0, 1.0), 3.0);

        // Blend deep -> shallow with animated ripples, then toward _FarColor over distance
        let base_water = mix(deep_kind.rgb, clamp(shallow_mode.rgb, vec3(0.0), vec3(1.0)), wave * 0.38);
        let far_t = clamp(dist / 260.0, 0.0, 1.0);
        col = mix(base_water, far_density.rgb, far_t * 0.55);
        // Subtle crisp white/cyan wave crests
        let crest = smoothstep(0.68, 0.86, wave) * 0.16;
        col = mix(col, foam_start.rgb, crest);
        // Soft sky fresnel & subtle sun specular
        let L = normalize(-sun_dir.xyz);
        let H = normalize(L + V);
        let nw = normalize(vec3((w1 - 0.5) * 0.22, 1.0, (w2 - 0.5) * 0.22));
        let spec = pow(max(dot(nw, H), 0.0), 48.0) * 0.28;
        col += vec3(0.10, 0.20, 0.24) * fresnel + vec3(spec);
        alpha = 0.94;
    } else if (kind == 1) {
        // Underwater underside plane
        let w = fbm(wp.xz * 0.14 + vec2(t * 0.3, -t * 0.25));
        col = mix(deep_kind.rgb, shallow_mode.rgb, w * 0.5);
        alpha = 0.85;
    } else if (kind == 2) {
        // Lava: glowing molten orange-red magma with flowing bright veins & dark basalt ripples
        let n1 = fbm(wp.xz * 0.075 + vec2(t * 0.18, t * 0.11));
        let n2 = fbm(wp.xz * 0.14 - vec2(t * 0.13, -t * 0.16) + vec2(n1 * 1.4));
        let heat = smoothstep(0.28, 0.78, n2);
        let hot = mix(deep_kind.rgb, foam_start.rgb, heat * 0.55);
        // HDR self-emission (>1.0) so lava glows and triggers Crab Game's Bloom
        col = hot * (1.25 + heat * 0.65);
    } else {
        // Milk: smooth creamy swirling white liquid
        let w = fbm(wp.xz * 0.09 + vec2(t * 0.15, t * 0.12));
        col = mix(deep_kind.rgb, foam_start.rgb, 0.65 + w * 0.35);
    }

    // Apply matching Unity distance fog so liquid blends seamlessly into the horizon skybox!
    let fmode = i32(round(shallow_mode.w));
    var fog_factor = 0.0;
    if (fmode == 1) {
        let fstart = foam_start.w;
        let fend = max(fog_color_end.w, fstart + 10.0);
        fog_factor = clamp((dist - fstart) / (fend - fstart), 0.0, 1.0);
    } else if (fmode == 2) {
        fog_factor = 1.0 - exp(-far_density.w * dist);
    } else if (fmode == 3) {
        let x = far_density.w * dist;
        fog_factor = 1.0 - exp(-(x * x));
    }
    col = mix(col, fog_color_end.rgb, clamp(fog_factor, 0.0, 1.0));

    return vec4(col, alpha);
}
