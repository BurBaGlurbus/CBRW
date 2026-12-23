import bevy_pbr::render::{
    forward_io::{Vertex, decompress_vertex},
    mesh_functions,
    skinning,
    view_transformations::{direction_world_to_view, position_view_to_clip, position_world_to_view},
};
import CBRW::light::finish::finish;

struct Outline {
    // As it is written. The opacity is a mark and not an opacity.
    color: vec4<f32>,
    // Metres on each side for every metre of distance.
    width: f32,
    // Instead of the depth of the mesh, or 0.
    depth: f32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> outline: Outline;

// The mesh grows along its normals, always by the same angle for the eye.
@vertex
fn vertex(packed: Vertex) -> @builtin(position) vec4<f32> {
    let vertex = decompress_vertex(packed, packed.instance_index);
@if(SKINNED)
    let world_from_local = skinning::skin_model(
        vertex.joint_indices, vertex.joint_weights, packed.instance_index);
@else
    let world_from_local = mesh_functions::get_world_from_local(packed.instance_index);
@if(SKINNED)
    let normal = skinning::skin_normals(world_from_local, vertex.normal);
@else
    let normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, packed.instance_index);
    let place = mesh_functions::mesh_position_local_to_world(
        world_from_local, vec4<f32>(vertex.position, 1.0));
    let seen = position_world_to_view(place.xyz);
    let grown = seen + normalize(direction_world_to_view(normal)) * -seen.z * outline.width;
    var clip = position_view_to_clip(grown);
    if outline.depth > 0.0 {
        clip.z = outline.depth * clip.w;
    }
    return clip;
}

@fragment
fn fragment() -> @location(0) vec4<f32> {
    let line = finish(vec4<f32>(outline.color.rgb, 1.0));
    return vec4<f32>(line.rgb, outline.color.a);
}
