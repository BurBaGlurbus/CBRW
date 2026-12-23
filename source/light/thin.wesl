// The shadow of a surface that lets light through: solid, but with holes in it. The original lets
// each group of four by four pixels of the shadow map have so many of them as the opacity says
// (pass "SHADOWCASTER" of the game's shader "Standard"), and the soft edges of the shadow blur
// them.

import bevy_pbr::{
    prepass::io::VertexOutput,
    render::{pbr_bindings, pbr_types},
};
import CBRW::light::shine::{GLASS, PLAIN_REFLECTION, shine};

// The engine draws the pattern when it starts (`UnityPlayer.dll` `0x6AD280`). It has 16 steps. In
// the lower half these numbers say which pixels come first, and the upper half is the same with
// solid and open pixels in the place of each other. The nines are never solid in the lower one.
fn is_open(opacity: f32, pixel: vec2<f32>) -> bool {
    var order = array<u32, 16>(
        0u, 9u, 3u, 9u,
        9u, 4u, 9u, 7u,
        2u, 9u, 1u, 9u,
        9u, 6u, 9u, 5u,
    );
    let step = u32(saturate(opacity) * 15.0);
    let at = vec2<u32>(pixel) % 4u;
    let number = order[at.y * 4u + at.x];
    if (step < 8u) {
        return number >= step;
    }
    return number < 15u - step;
}

@fragment
fn fragment(in: VertexOutput) {
    let flags = pbr_bindings::material.flags;
    // Nothing of the original that shines by itself casts a shadow: these shaders have no pass
    // for it.
    if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u) {
        discard;
    }
    var opacity = pbr_bindings::material.base_color.a;
@if(VERTEX_UVS_A)
    if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT) != 0u) {
        let uv = (pbr_bindings::material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
        opacity *= textureSample(
            pbr_bindings::base_color_texture, pbr_bindings::base_color_sampler, uv).a;
    }
    if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS)
        == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_MASK) {
        if (opacity < pbr_bindings::material.alpha_cutoff) {
            discard;
        }
        return;
    }
    // Glass keeps its reflections, and they do not go through.
    if (shine.mix == GLASS) {
        let left = (1.0 - PLAIN_REFLECTION) * (1.0 - pbr_bindings::material.metallic);
        opacity = 1.0 - left + opacity * left;
    }
    if (is_open(opacity, in.position.xy)) {
        discard;
    }
}
