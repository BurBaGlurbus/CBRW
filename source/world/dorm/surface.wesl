import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing, calculate_view, calculate_tbn_mikktspace},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var height_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var height_sampler: sampler;
struct Relief {
    // Height scale, snow, tile and masonry (+1 dark marble, -1 brick).
    params: vec4<f32>,
    // Light from the door and the ceiling lamps: 1, or 0 while they are out.
    spill: f32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> relief: Relief;

// Squared distance to a finite luminous strip, in world space.
fn strip(delta: vec3<f32>, half_extent: vec3<f32>) -> f32 {
    let d = max(abs(delta) - half_extent, vec3(0.0));
    return dot(d,d);
}

@fragment
fn fragment(vertex: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    let params = relief.params;
    var surface = vertex;
    let basis = calculate_tbn_mikktspace(vertex.world_normal,vertex.world_tangent);
    let eye = transpose(basis) * calculate_view(vertex.world_position,false);
    // The source material stores height in green. Bound the offset at grazing angles.
    let height = textureSample(height_map,height_sampler,vertex.uv).g;
    surface.uv += (height - 0.5) * params.x * eye.xy / (abs(eye.z) + 0.42);
    var input = pbr_input_from_standard_material(surface,front);
    // The recessed entrance returns diffuse light to the snow. Taper its
    // contribution at grazing angles, where the base BRDF already brightens.
    let bay = (abs(vertex.world_position.xz) - vec2(23.0, 23.0)) / vec2(14.0, 11.0);
    let bounce = exp(-dot(bay,bay)) * (1.0-smoothstep(-15.0, -4.0, vertex.world_position.z));
    input.material.base_color *= vec4(vec3(1.0 + 0.23*params.y*bounce*smoothstep(0.1,0.42,abs(eye.z))),1.0);
    let p = vertex.world_position.xyz;
    let mirrored = vec3(abs(p.x),p.y,p.z);
    let header = strip(p - vec3(0.0,-4.75,-46.0), vec3(5.5,0.0,0.0));
    let jamb = strip(mirrored - vec3(6.75,-11.0,-46.0), vec3(0.0,5.0,0.0));
    let ceiling = strip(mirrored - vec3(9.6,29.0,1.5), vec3(0.0,0.0,6.5));
    let spill = relief.spill * (0.21*exp(-min(header,jamb)/8.0) + params.z*0.17*exp(-ceiling/40.0));
    input.material.emissive += vec4(vec3(0.82,0.97,1.0)*spill,0.0);
    // The side ramps sit directly underneath the recessed arch.
    let wing = max(params.w,0.0) * smoothstep(7.9,8.1,abs(p.x)) * (1.0-smoothstep(-30.0,-29.0,p.z));
    // The mortar grooves also shade direct light at subpixel scales.
    let mortar = max(-params.w,0.0) * max(0.77-height,0.0);
    input.material.base_color *= vec4(vec3(1.0-0.54*wing-0.85*mortar),1.0);
    var result: FragmentOutput;
    result.color = main_pass_post_lighting_processing(input,apply_pbr_lighting(input));
    return result;
}


