// How much of a sun arrives at a place, as in the original: which picture of the shadows counts,
// how soft their edges are and how they fade out. `cascade.rs` says what is on the pictures.

import bevy_pbr::render::mesh_view_bindings::{
    directional_shadow_textures,
    directional_shadow_textures_comparison_sampler,
    lights,
    view,
};

const PI: f32 = 3.1415927;
// `cascade.rs`
const SPHERE_AHEAD: f32 = 0.4;
const MARGIN: f32 = 10.0;
const IN_FRONT: f32 = 30.0;
// Shadows get lighter on the last fifth of their way.
const FADING: f32 = 0.2;

// 1 where the whole sun arrives and 0 in the shadow. The strength of the shadow does not count yet:
// `mix(1.0 - strength, 1.0, sun_shadow(...))`.
//
// Only for lights and meshes with shadows. The original has none on whatever lets light through.
fn sun_shadow(number: u32, place: vec3<f32>) -> f32 {
    let sun = &lights.directional_lights[number];
    let lightness = fading(place, (*sun).cascades[(*sun).num_cascades - 1u].far_bound);
    if (lightness >= 1.0) {
        return 1.0;
    }
    return mix(unfaded_shadow(number, place), 1.0, lightness);
}

// The same up to the edge of the last picture. Fading is not part of the pictures, and the grass
// does nothing about it.
fn unfaded_shadow(number: u32, place: vec3<f32>) -> f32 {
    let sun = &lights.directional_lights[number];
    let size = f32(textureDimensions(directional_shadow_textures).x);
    let margin = select(0.0, MARGIN, (*sun).num_cascades > 1u);
    // The first sphere with the place in it.
    for (var i = 0u; i < (*sun).num_cascades; i++) {
        let picture = &(*sun).cascades[i];
        let seen = ((*picture).clip_from_world * vec4<f32>(place, 1.0)).xyz;
        // Back into metres from the middle of the sphere.
        let half_side = (*picture).texel_size * size * 0.5;
        let radius = half_side * size / (size + margin);
        let depth = 2.2 * radius + IN_FRONT;
        let off = vec3<f32>(seen.xy * half_side, seen.z * depth - 1.1 * radius);
        if (dot(off, off) < radius * radius) {
            let spot = vec2<f32>(0.5 + 0.5 * seen.x, 0.5 - 0.5 * seen.y);
            let layer = i32((*sun).depth_texture_base_index + i);
            // Things get smaller by less than half a texel for sharp shadows (`mod.rs`).
            if ((*sun).shadow_normal_bias > 1.0) {
                return soft(spot * size, size, layer, seen.z);
            }
            return look(spot, layer, seen.z);
        }
    }
    return 1.0;
}

// The shadows end in a sphere in front of the camera, and the farthest point of it straight ahead
// is `reach` metres away.
fn fading(place: vec3<f32>, reach: f32) -> f32 {
    let fov = 2.0 * atan(1.0 / view.clip_from_view[1][1]);
    let middle = SPHERE_AHEAD * saturate(1.0 - fov / PI) * reach;
    let ahead = -view.world_from_view[2].xyz;
    let away = distance(place, view.world_position + ahead * middle);
    let way = FADING * reach;
    return saturate((away - (reach - middle)) / way + 1.0);
}

// The graphics card compares four texels and mixes the answers.
fn look(spot: vec2<f32>, layer: i32, depth: f32) -> f32 {
    return textureSampleCompareLevel(
        directional_shadow_textures,
        directional_shadow_textures_comparison_sampler,
        spot,
        layer,
        depth,
    );
}

// Eight texels in a row under a tent that is seven texels wide. They are taken in pairs, because
// one look between two of them brings both.
struct Tent {
    weights: vec4<f32>,
    // Texels from the edge next to the middle of the tent.
    places: vec4<f32>,
}

// `aside` is how far the middle of the tent is from the next edge between texels, half a texel at
// the most. Each weight is the area of the tent over a texel; all of it is 3.5 * 3.5.
fn tent(aside: f32) -> Tent {
    let left = min(aside, 0.0);
    let right = max(aside, 0.0);
    let begin = 0.5 - aside;
    let end = 0.5 + aside;
    let first = vec4<f32>(0.5 * begin * begin, 2.0 - aside, 3.0 + aside - right * right, 1.0 + aside);
    let second = vec4<f32>(1.0 - aside, 3.0 - aside - left * left, 2.0 + aside, 0.5 * end * end);
    let both = first + second;
    return Tent(both / 12.25, second / both + vec4<f32>(-3.5, -1.5, 0.5, 2.5));
}

fn soft(place: vec2<f32>, size: f32, layer: i32, depth: f32) -> f32 {
    let edge = floor(place + 0.5);
    let across = tent(place.x - edge.x);
    let down = tent(place.y - edge.y);
    var sum = 0.0;
    for (var row = 0; row < 4; row++) {
        for (var column = 0; column < 4; column++) {
            let spot = (edge + vec2<f32>(across.places[column], down.places[row])) / size;
            sum += across.weights[column] * down.weights[row] * look(spot, layer, depth);
        }
    }
    return sum;
}
