// How the blades of the grass bend. `grass.rs` has grown them.

import bevy_pbr::render::{
    mesh_functions::get_world_from_local,
    mesh_view_bindings::view,
};

// `Numbers` in `grass.rs`.
struct Grass {
    bottom: vec3<f32>,
    full_until: f32,
    top: vec3<f32>,
    thinning: f32,
    sun: vec3<f32>,
    wind_strength: f32,
    sky: vec3<f32>,
    push: f32,
    player: vec3<f32>,
    reach: f32,
    wind: f32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> grass: Grass;

struct Blade {
    @builtin(instance_index) instance: u32,
    // Where the corner is while nothing moves it.
    @location(0) corner: vec3<f32>,
    @location(1) tuft: vec3<f32>,
    // The number of the blade in its tuft, and how far up the blade the corner is.
    @location(2) step: vec2<f32>,
}

const BLADES: f32 = 4.0;
const PUSHED: vec3<f32> = vec3<f32>(0.8);
const PUSHED_TIP: vec3<f32> = vec3<f32>(1.5, 1.0, 1.5);

// The waves run through the grass in Unity's axes, where z points the other way.
fn wind_at(tuft: vec3<f32>) -> vec3<f32> {
    let x = tuft.x;
    let z = -tuft.z;
    let t = grass.wind;
    let right = sin(t + x) + sin(t + 2.0 * z) + sin(0.1 * t + x);
    let ahead = cos(t + 2.0 * x) + cos(t + z);
    return vec3<f32>(right, 0.0, -ahead) * grass.wind_strength;
}

// Where a corner is in the world.
fn place_of(blade: Blade) -> vec3<f32> {
    let world_from_local = get_world_from_local(blade.instance);
    let foot = (world_from_local * vec4<f32>(blade.tuft, 1.0)).xyz;

    // The farther away the player's eye is, the fewer blades there are. Shadows follow it too.
    let way = distance(foot, view.lod_view_world_position);
    let left = 1.0 - saturate((way - grass.full_until) / grass.thinning);
    if (blade.step.x >= left * BLADES) {
        // Nothing is drawn of a blade whose corners are all in one place.
        return foot;
    }

    let aside = foot - grass.player;
    let nearness = 1.0 - saturate(length(aside) / grass.reach);
    let push = clamp(aside * nearness * grass.push, -PUSHED, PUSHED);
    let up = blade.step.y;
    let bent = push * select(vec3<f32>(1.0), PUSHED_TIP, up == 1.0) + wind_at(blade.tuft);
    return (world_from_local * vec4<f32>(blade.corner, 1.0)).xyz + bent * up;
}
