// The grass on the pictures of the depth and of the shadows. Everything else that casts a shadow is
// moved out of it (`source/shadow/caster.wesl`), but not the grass.

import bevy_pbr::{
    prepass::io::VertexOutput,
    render::view_transformations::position_world_to_clip,
};
import CBRW::map::grass_wind::{Blade, place_of};

@vertex
fn vertex(blade: Blade) -> VertexOutput {
    let place = place_of(blade);
    var out: VertexOutput;
    out.position = position_world_to_clip(place);
    out.world_position = vec4<f32>(place, 1.0);
@if(MOTION_VECTOR_PREPASS)
    // Only the way of the camera counts, as in the original, whose grass does not say how it moves.
    out.previous_world_position = out.world_position;
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = blade.instance;
    return out;
}
