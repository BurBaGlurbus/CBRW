// Draws what casts a shadow onto the pictures of a sun, a little smaller than it is and farther
// away, so that nothing stands in its own shadow. The original does nothing about that where the
// shadow falls.

import bevy_pbr::{
    prepass::io::{Vertex, VertexOutput, decompress_vertex},
    render::{
        mesh_functions,
        mesh_view_bindings::view,
        view_transformations::position_world_to_clip,
    },
};

@if(SKINNED)
import bevy_pbr::render::skinning;

// Metres (`mod.rs`).
const PUSH: f32 = 0.05;

@vertex
fn vertex(packed: Vertex) -> VertexOutput {
    let instance = packed.instance_index;
    let vertex = decompress_vertex(packed, instance);
    let mesh_from_local = mesh_functions::get_world_from_local(instance);
@if(SKINNED)
    let world_from_local =
        skinning::skin_model(vertex.joint_indices, vertex.joint_weights, instance);
@else
    let world_from_local = mesh_from_local;
@if(SKINNED)
    let normal = skinning::skin_normals(world_from_local, vertex.normal);
@else
    let normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, instance);

    var out: VertexOutput;
    let place = mesh_functions::mesh_position_local_to_world(
        world_from_local, vec4<f32>(vertex.position, 1.0));
    // The view is that of the sun, and its first axis is as long as the way inwards.
    let to_sun = view.world_from_view[2].xyz;
    let inset = length(view.world_from_view[0].xyz);
    let facing = dot(normal, to_sun);
    let across = sqrt(max(1.0 - facing * facing, 0.0));
    let moved = place.xyz - normal * inset * across - to_sun * PUSH;
    out.position = position_world_to_clip(moved);
    out.world_position = vec4<f32>(moved, 1.0);
    out.world_normal = normal;
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;
@if(VERTEX_COLORS)
    out.color = vertex.color;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = instance;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither =
        mesh_functions::get_visibility_range_dither_level(instance, mesh_from_local[3]);
    return out;
}
