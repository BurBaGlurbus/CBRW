// What Unity's shader "Standard" makes of a surface in its forward pass, for colours as they are
// written. The formulas are those of the game's compiled programs (sharedassets0 #501, pass
// "FORWARD"); `formula.rs` has them again, with tests.

import bevy_pbr::render::{
    forward_io::{Vertex, decompress_vertex},
    mesh_bindings::mesh,
    mesh_functions,
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings::{lights, view},
    mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT,
    pbr_bindings,
    pbr_types,
    shadows::fetch_directional_shadow,
    view_transformations::position_world_to_clip,
};
import CBRW::light::finish::{finish, to_written};

@if(DISTANCE_FOG)
import bevy_pbr::render::mesh_view_bindings::fog;
@if(SKINNED)
import bevy_pbr::render::skinning;

// `Shine` in `mod.rs`.
struct Shine {
    // `_SpecColor` of the "Specular setup", which has no metal.
    specular: vec4<f32>,
    has_specular: u32,
    is_dull: u32,
    mix: u32,
    relief: f32,
    occlusion: f32,
    height: f32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> shine: Shine;
// How many lamps there are, and then three rows for each (`Lamp::rows` in `mod.rs`).
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<storage, read> lamps: array<vec4<f32>>;

// `Mix` in `mod.rs`.
const GLASS: u32 = 1u;
const VEIL: u32 = 3u;
const ADDED: u32 = 4u;

// The units of `mod.rs`: a sun of this many lux and an ambient light of this many nits are as bright
// as white is.
const SUN: f32 = 3135.6;
const AMBIENT: f32 = 998.0;

const PI: f32 = 3.1415927;
// What everything that is no metal reflects from the front.
const PLAIN_REFLECTION: f32 = 0.220916301;

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) place: vec4<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // The light of lamps, not as it is written.
    @location(3) lamps: vec3<f32>,
    @location(4) @interpolate(flat) instance: u32,
    @if(VERTEX_TANGENTS)
    @location(5) tangent: vec4<f32>,
    @if(VERTEX_COLORS)
    @location(6) color: vec4<f32>,
}

// No lamp is important enough for a light of its own at every pixel: the original computes them
// at the corners of a mesh, without shadows. Large walls hardly notice them.
fn light_of_lamps(place: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let end = 1u + 3u * u32(lamps[0].x);
    for (var row = 1u; row < end; row += 3u) {
        let way = lamps[row].xyz - place;
        let square = max(dot(way, way), 1e-6);
        let to_lamp = way * inverseSqrt(square);
        let facing = max(dot(normal, to_lamp), 0.0);
        let color = lamps[row + 1u];
        let back = lamps[row + 2u];
        let cone = saturate((dot(to_lamp, back.xyz) - color.a) * back.w);
        sum += color.rgb * facing * cone / (1.0 + square * lamps[row].w);
    }
    // Unity's short way from written colours to light.
    return sum * (sum * (sum * 0.305306011 + 0.682171111) + 0.012522878);
}

@if(IN_HAND)
// The items' own camera ("GunCam") sees 60 degrees from top to bottom whatever the player has
// set, and the game empties the depth before it draws: 1 / tan(30°), and its near plane.
const ZOOM: f32 = 1.7320508;
@if(IN_HAND)
const NEAR: f32 = 0.01;
@if(IN_HAND)
// This share of the depth, in front of everything else, belongs to the hand.
const DEPTH: f32 = 0.1;

@vertex
fn vertex(packed: Vertex) -> Corner {
    let instance = packed.instance_index;
    let vertex = decompress_vertex(packed, instance);
@if(SKINNED)
    let world_from_local =
        skinning::skin_model(vertex.joint_indices, vertex.joint_weights, instance);
@else
    let world_from_local = mesh_functions::get_world_from_local(instance);
    var out: Corner;
    out.place = mesh_functions::mesh_position_local_to_world(
        world_from_local, vec4<f32>(vertex.position, 1.0));
@if(SKINNED)
    out.normal = skinning::skin_normals(world_from_local, vertex.normal);
@else
    out.normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, instance);
@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_TANGENTS)
    out.tangent =
        mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, instance);
@if(VERTEX_COLORS)
    out.color = vertex.color;
    out.instance = instance;
    out.lamps = light_of_lamps(out.place.xyz, out.normal);

    let clip = position_world_to_clip(out.place.xyz);
@if(IN_HAND) {
    // An item stands in the light at its true place and only its picture is another one.
    let zoom = ZOOM / view.clip_from_view[1][1];
    out.position = vec4<f32>(clip.xy * zoom, (1.0 - DEPTH) * clip.w + DEPTH * NEAR, clip.w);
}
@if(!IN_HAND)
    out.position = clip;
    return out;
}

fn has(flag: u32) -> bool {
    return (pbr_bindings::material.flags & flag) != 0u;
}

// What the original does with the light at the end instead of a power of 1 / 2.4.
fn quickly_written(light: vec3<f32>) -> vec3<f32> {
    return max(1.055 * pow(max(light, vec3<f32>(0.0)), vec3<f32>(0.416666667)) - 0.055,
        vec3<f32>(0.0));
}

fn fifth(x: f32) -> f32 {
    return x * x * x * x * x;
}

struct Surface {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
    // One minus the smoothness.
    roughness: f32,
    normal: vec3<f32>,
}

// The light of a sun that reaches the eye: Disney's diffuse and GGX with Smith's approximation.
// Both are larger by pi than they are in physics.
fn shine_of(surface: Surface, sun: vec3<f32>, to_sun: vec3<f32>, to_eye: vec3<f32>) -> vec3<f32> {
    let between = to_sun + to_eye;
    let half_way = between * inverseSqrt(max(dot(between, between), 0.001));
    let to_eye_up = abs(dot(surface.normal, to_eye));
    let to_sun_up = saturate(dot(surface.normal, to_sun));
    let half_up = saturate(dot(surface.normal, half_way));
    let spread = saturate(dot(to_sun, half_way));

    let edge = 2.0 * spread * spread * surface.roughness - 0.5;
    let diffuse = (1.0 + edge * fifth(1.0 - to_sun_up)) * (1.0 + edge * fifth(1.0 - to_eye_up));

    let rough = max(surface.roughness * surface.roughness, 0.002);
    let seen = 0.5 / (to_sun_up * mix(to_eye_up, 1.0, rough)
        + to_eye_up * mix(to_sun_up, 1.0, rough) + 1e-5);
    let square = rough * rough;
    let bend = (half_up * square - half_up) * half_up + 1.0;
    let spot = square / (PI * (bend * bend + 1e-7));
    // Gamma space takes the root of it.
    var specular = sqrt(max(seen * spot * PI, 1e-4)) * to_sun_up;
    if (shine.is_dull != 0u || all(surface.specular == vec3<f32>(0.0))) {
        specular = 0.0;
    }
    let reflected = mix(surface.specular, vec3<f32>(1.0), fifth(1.0 - spread));
    return sun * (surface.diffuse * diffuse * to_sun_up + specular * reflected);
}

// How much of a sun arrives. Another way to look into the shadow map only has to replace the call
// in here.
fn sun_arriving(number: u32, corner: Corner) -> f32 {
    let sun = &lights.directional_lights[number];
    let is_shaded = ((*sun).flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u
        && (mesh[corner.instance].flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u;
    if (!is_shaded) {
        return 1.0;
    }
    let arriving = fetch_directional_shadow(
        number, corner.place, normalize(corner.normal), -depth_of(corner.place), corner.position.xy);
    // The strength of the shadow travels where other colours keep their opacity.
    let strength = (*sun).color.a / SUN;
    return mix(1.0 - strength, 1.0, arriving);
}

// Metres in front of the eye.
fn depth_of(place: vec4<f32>) -> f32 {
    let turned = view.view_from_world;
    return -dot(vec4<f32>(turned[0].z, turned[1].z, turned[2].z, turned[3].z), place);
}

// Fog that gets thicker with the square of the distance. `share` is how much of the picture the
// surface covers.
fn in_fog(color: vec3<f32>, share: f32, place: vec4<f32>) -> vec3<f32> {
@if(DISTANCE_FOG) {
    let thickness = depth_of(place) * fog.be.x;
    let left = mix(1.0, exp(-thickness * thickness), fog.base_color.a);
    return mix(to_written(fog.base_color.rgb) * share, color, left);
}
@if(!DISTANCE_FOG)
    return color;
}

@fragment
fn fragment(corner: Corner) -> @location(0) vec4<f32> {
    let to_eye = normalize(view.world_position - corner.place.xyz);
    var uv = (pbr_bindings::material.uv_transform * vec3<f32>(corner.uv, 1.0)).xy;
    var normal = corner.normal;

@if(VERTEX_TANGENTS) {
    let right = corner.tangent.xyz;
    // Unity's textures begin at the bottom.
    let up = -corner.tangent.w * cross(corner.normal, right);
    if (has(pbr_types::STANDARD_MATERIAL_FLAGS_DEPTH_MAP_BIT)) {
        // The texture slides along with the look as if it lay deeper or higher.
        let look = normalize(
            vec3<f32>(dot(right, to_eye), dot(up, to_eye), dot(corner.normal, to_eye)));
        let height = textureSample(
            pbr_bindings::depth_map_texture, pbr_bindings::depth_map_sampler, uv).r;
        uv += (height - 0.5) * shine.height * look.xy / (look.z + 0.42);
    }
@if(STANDARD_MATERIAL_NORMAL_MAP) {
    let lean = shine.relief * (2.0 * textureSample(
        pbr_bindings::normal_map_texture, pbr_bindings::normal_map_sampler, uv).rg - 1.0);
    let ahead = sqrt(1.0 - min(dot(lean, lean), 1.0));
    normal = right * lean.x + up * lean.y + corner.normal * ahead;
}
}
    normal = normalize(normal);

    var color = vec4<f32>(
        to_written(pbr_bindings::material.base_color.rgb), pbr_bindings::material.base_color.a);
    if (has(pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT)) {
        // Colour textures are not turned into light, so they are filtered like in the original.
        color *= textureSample(
            pbr_bindings::base_color_texture, pbr_bindings::base_color_sampler, uv);
    }
    if (has(pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT)) {
@if(VERTEX_COLORS)
        color *= corner.color;
        return finish(mixed(color));
    }
    if (is_mask() && color.a < pbr_bindings::material.alpha_cutoff) {
        discard;
    }

    var gloss = 1.0 - pbr_bindings::material.perceptual_roughness;
    var metal = pbr_bindings::material.metallic;
    if (has(pbr_types::STANDARD_MATERIAL_FLAGS_METALLIC_ROUGHNESS_TEXTURE_BIT)) {
        let sheen = textureSample(pbr_bindings::metallic_roughness_texture,
            pbr_bindings::metallic_roughness_sampler, uv);
        metal = sheen.r;
        gloss *= sheen.a;
    }
    var open = 1.0;
    if (has(pbr_types::STANDARD_MATERIAL_FLAGS_OCCLUSION_TEXTURE_BIT)) {
        open = mix(1.0, textureSample(
            pbr_bindings::occlusion_texture, pbr_bindings::occlusion_sampler, uv).r,
            shine.occlusion);
    }

    var surface: Surface;
    surface.normal = normal;
    surface.roughness = 1.0 - gloss;
    // What is not reflected goes into the surface and comes out coloured.
    var left = (1.0 - PLAIN_REFLECTION) * (1.0 - metal);
    surface.specular = mix(vec3<f32>(PLAIN_REFLECTION), color.rgb, metal);
    surface.diffuse = color.rgb * left;
    if (shine.has_specular != 0u) {
        let specular = shine.specular.rgb;
        left = 1.0 - max(max(specular.r, specular.g), specular.b);
        surface.specular = specular;
        surface.diffuse = color.rgb * (vec3<f32>(1.0) - specular);
    }
    // Glass lets the light in it through, but not what it reflects.
    if (shine.mix == GLASS) {
        surface.diffuse *= color.a;
        color.a = 1.0 - left + color.a * left;
    }

    // Lamps and the ambient light are added up as light, and everything else as it is written.
    let ambient = quickly_written(corner.lamps + lights.ambient_color.rgb / AMBIENT);
    var result = surface.diffuse * ambient * open;
    for (var number = 0u; number < lights.n_directional_lights; number++) {
        let sun = &lights.directional_lights[number];
        let arriving = to_written((*sun).color.rgb / SUN) * sun_arriving(number, corner);
        result += shine_of(surface, arriving, (*sun).direction_to_light, to_eye);
    }
    result += pbr_bindings::material.emissive.rgb;

    let solid = is_solid();
    if (solid || shine.mix == GLASS) {
        let share = select(color.a, 1.0, solid);
        return finish(vec4<f32>(in_fog(result, 1.0, corner.place), share));
    }
    let covered = mixed(vec4<f32>(result, color.a));
    return finish(vec4<f32>(in_fog(covered.rgb, color.a, corner.place), covered.a));
}

fn alpha_mode() -> u32 {
    return pbr_bindings::material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS;
}

fn is_mask() -> bool {
    return alpha_mode() == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_MASK;
}

fn is_solid() -> bool {
    return is_mask() || alpha_mode() == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_OPAQUE;
}

// What a colour with an opacity adds to the picture, and the share of the picture that it takes
// away.
fn mixed(color: vec4<f32>) -> vec4<f32> {
    let added = color.rgb * color.a;
    switch shine.mix {
        case VEIL: { return vec4<f32>(added, color.a * color.a); }
        case ADDED: { return vec4<f32>(added, 0.0); }
        default: { return vec4<f32>(added, color.a); }
    }
}
