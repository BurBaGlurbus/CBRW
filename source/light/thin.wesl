// The shadow of a surface that lets light through: solid, but with holes in it (pass
// "SHADOWCASTER" of the game's shader "Standard").

import bevy_pbr::{prepass::io::VertexOutput, render::pbr_types};
import CBRW::light::{
    holes::is_open,
    shine::{GLASS, PLAIN_REFLECTION, base_of, color_at, shine_of},
};

@fragment
fn fragment(in: VertexOutput) {
    let material = base_of(in.instance_index);
    let flags = material.flags;
    // Nothing of the original that shines by itself casts a shadow: these shaders have no pass
    // for it.
    if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u) {
        discard;
    }
    var opacity = material.base_color.a;
@if(VERTEX_UVS_A)
    if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT) != 0u) {
        let uv = (material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
        opacity *= color_at(in.instance_index, uv).a;
    }
    if ((flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS)
        == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_MASK) {
        if (opacity < material.alpha_cutoff) {
            discard;
        }
        return;
    }
    // Glass keeps its reflections, and they do not go through.
    if (shine_of(in.instance_index).mix == GLASS) {
        let left = (1.0 - PLAIN_REFLECTION) * (1.0 - material.metallic);
        opacity = 1.0 - left + opacity * left;
    }
    if (is_open(opacity, in.position.xy)) {
        discard;
    }
}
