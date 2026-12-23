// The first and the last steps.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import CBRW::effect::picture::{
    bloom::larger,
    colours::{to_light, to_written},
    numbers::{bilinear, numbers},
};

@group(0) @binding(2) var picture: texture_2d<f32>;
@group(0) @binding(3) var noises: texture_2d_array<f32>;
@group(0) @binding(4) var bloom: texture_2d<f32>;
@group(0) @binding(5) var dirt: texture_2d<f32>;

// `LogC` of ARRI: a light in it is `C * log10(A * light + B) + D`. Grading happens there.
const LOG_A: f32 = 5.555556;
const LOG_B: f32 = 0.047996;
// The colour that no contrast changes (`ACEScc_MIDGRAY` 0.4135884), brought back from there by
// `10^((0.4135884 - D) / C)`, with `C` 0.244161 and `D` 0.386036.
const MIDDLE: f32 = 1.29672;

fn color_at(pixel: vec4<f32>) -> vec4<f32> {
    return textureLoad(picture, vec2<i32>(pixel.xy), 0);
}

@fragment
fn copy(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return color_at(in.position);
}

// Only as long as the materials write light.
@fragment
fn write(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let color = color_at(in.position);
    return vec4<f32>(to_written(color.rgb), color.a);
}

// The lens is dirty where light from elsewhere falls on it (`Bloom.dirtTexture`, with intensity
// 1). The dirt keeps its shape and reaches over the edges of the picture.
fn dirt_at(uv: vec2<f32>) -> vec3<f32> {
    let screen = vec2<f32>(textureDimensions(picture));
    let own = vec2<f32>(textureDimensions(dirt));
    let wider = (screen.x * own.y) / (screen.y * own.x);
    let share = min(vec2<f32>(wider, 1.0 / wider), vec2<f32>(1.0));
    return textureSampleLevel(dirt, bilinear, (uv - 0.5) * share + 0.5, 0.0).rgb;
}

// `ColorGrading` without a tonemapper: a straight line through the middle of the logarithm, which
// is a power of the light itself. Black stays black.
fn graded(light: vec3<f32>) -> vec3<f32> {
    if numbers.steepness == 1.0 {
        return light;
    }
    let steeper = pow((LOG_A * light + LOG_B) / MIDDLE, vec3<f32>(numbers.steepness));
    return max((MIDDLE * steeper - LOG_B) / LOG_A, vec3<f32>(0.0));
}

// The only place at which the original computes with light: the bloom is made of written colours,
// but added as light (shader "Hidden/PostProcessing/Uber").
fn with_bloom(written: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let glow = numbers.glow * larger(bloom, uv);
    return to_written(graded(numbers.exposure * to_light(written) + glow * (1.0 + dirt_at(uv))));
}

// Noise hides the steps between the colours that the screen can show (`Dithering.Render`
// `0x80D3A0`). It moves a colour by less than one of these steps, and mostly by far less.
fn with_noise(written: vec3<f32>, pixel: vec4<f32>) -> vec3<f32> {
    let place = (vec2<u32>(pixel.xy) + numbers.noise_start) % textureDimensions(noises);
    let layer = numbers.noise_layer % textureNumLayers(noises);
    let noise = 2.0 * textureLoad(noises, place, layer, 0).r - 1.0;
    return written + sign(noise) * (1.0 - sqrt(1.0 - abs(noise))) / 255.0;
}

// The original's picture ends here in the 8 bits of the screen.
fn finished(written: vec3<f32>, pixel: vec4<f32>) -> vec4<f32> {
    let seen = clamp(with_noise(written, pixel), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(to_light(seen), 1.0);
}

// Something else comes between the bloom and the end.
@fragment
fn shine(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let color = color_at(in.position);
    return vec4<f32>(with_bloom(color.rgb, in.uv), color.a);
}

@fragment
fn finish(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return finished(color_at(in.position).rgb, in.position);
}

@fragment
fn shine_and_finish(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return finished(with_bloom(color_at(in.position).rgb, in.uv), in.position);
}
