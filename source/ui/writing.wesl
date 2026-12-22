import bevy_pbr::render::forward_io::VertexOutput;

// What all letters of a text have in common.
struct Look {
    // The distance at which a letter ends.
    edge: f32,
    // From 0, where nothing shows, to 1.
    opacity: f32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> look: Look;
// Pictures of all letters of a font. Each point tells how far the edge of a letter is.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var letters: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var letters_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var others: texture_2d<f32>;

// The distance grows by so much from one point of a picture to the next (one over twice
// `_GradientScale`).
const SLOPE = 1.0 / 12.0;
// So many pixels of the screen the edge of a letter is wide.
const SOFTNESS = 1.414;
// Places in the second picture are so far to the right.
const OTHERS = 2.0;

fn to_light(color: vec3<f32>) -> vec3<f32> {
    return pow(color, vec3<f32>(2.2));
}

// Colours come as the original writes them, and it mixes them like that. Light and strength are
// chosen so that the result is the same over black and over white.
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let right = dpdx(in.uv);
    let down = dpdy(in.uv);
    var distance: f32;
    var size: vec2<f32>;
    // Distances change so evenly that copies twice as sharp as usual do not flicker.
    if in.uv.x > 0.75 * OTHERS {
        let place = in.uv - vec2<f32>(OTHERS, 0.0);
        distance = textureSampleGrad(others, letters_sampler, place, 0.5 * right, 0.5 * down).r;
        size = vec2<f32>(textureDimensions(others));
    } else {
        distance = textureSampleGrad(letters, letters_sampler, in.uv, 0.5 * right, 0.5 * down).r;
        size = vec2<f32>(textureDimensions(letters));
    }
    // Points of the picture for each pixel of the screen.
    let points = sqrt(0.5 * (dot(right * size, right * size) + dot(down * size, down * size)));
    // However small a letter is, nothing shows beside it.
    let width = clamp(SOFTNESS * SLOPE * points, 0.001, 2.0 * look.edge);
    let cover = clamp((distance - look.edge) / width + 0.5, 0.0, 1.0);
    let alpha = cover * in.color.a * look.opacity;
    let light = to_light(in.color.rgb * alpha);
    let strength = 1.0 + light - to_light(in.color.rgb * alpha + 1.0 - alpha);
    return vec4<f32>(light, dot(strength, vec3<f32>(1.0 / 3.0)));
}
