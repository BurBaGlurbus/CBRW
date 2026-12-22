import bevy_pbr::render::{
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

// The items' own camera ("GunCam") sees 60 degrees from top to bottom whatever the player has
// set, and the game empties the depth before it draws: 1 / tan(30°), and its near plane.
const ZOOM: f32 = 1.7320508;
const NEAR: f32 = 0.01;
// This share of the depth, in front of everything else, belongs to the hand.
const DEPTH: f32 = 0.1;

// An item stands in the light at its true place and only its picture is another one.
@vertex
fn vertex(packed: Vertex) -> VertexOutput {
    let vertex = decompress_vertex(packed, packed.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(packed.instance_index);
    var out: VertexOutput;
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local, vec4<f32>(vertex.position, 1.0));
    out.world_normal =
        mesh_functions::mesh_normal_local_to_world(vertex.normal, packed.instance_index);
@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local, vertex.tangent, packed.instance_index);
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = packed.instance_index;
    let clip = position_world_to_clip(out.world_position.xyz);
    let zoom = ZOOM / view.clip_from_view[1][1];
    out.position = vec4<f32>(clip.xy * zoom, (1.0 - DEPTH) * clip.w + DEPTH * NEAR, clip.w);
    return out;
}
