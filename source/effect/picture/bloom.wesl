// Whatever is brighter than white shines onto its surroundings (`BloomRenderer.Render`
// `0x804870`, shader "Hidden/PostProcessing/Bloom"). The picture gets smaller and smaller, and on
// the way back all sizes are added up. Colours stay as they are written.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import CBRW::effect::picture::numbers::{bilinear, numbers};

@group(0) @binding(2) var source: texture_2d<f32>;
@group(0) @binding(3) var level: texture_2d<f32>;

// `Bloom.threshold` and `Bloom.softKnee` of both profiles.
const THRESHOLD: f32 = 1.0;
const KNEE: f32 = THRESHOLD * 0.5 + 1e-5;
// The brightest number that the picture can hold.
const BRIGHTEST: f32 = 65504.0;

fn tap(source: texture_2d<f32>, uv: vec2<f32>, offset: vec2<f32>) -> vec3<f32> {
    let pixel = 1.0 / vec2<f32>(textureDimensions(source));
    return textureSampleLevel(source, bilinear, uv + offset * pixel, 0.0).rgb;
}

// The mean of the corners of a square. Its sides are twice as long as `reach`.
fn corners(source: texture_2d<f32>, uv: vec2<f32>, reach: f32) -> vec3<f32> {
    return 0.25 * (tap(source, uv, vec2<f32>(-reach, -reach))
        + tap(source, uv, vec2<f32>(reach, -reach))
        + tap(source, uv, vec2<f32>(-reach, reach))
        + tap(source, uv, vec2<f32>(reach, reach)));
}

// The mean of the middles of its sides.
fn sides(source: texture_2d<f32>, uv: vec2<f32>, reach: f32) -> vec3<f32> {
    return 0.25 * (tap(source, uv, vec2<f32>(0.0, -reach))
        + tap(source, uv, vec2<f32>(-reach, 0.0))
        + tap(source, uv, vec2<f32>(reach, 0.0))
        + tap(source, uv, vec2<f32>(0.0, reach)));
}

fn middle(source: texture_2d<f32>, uv: vec2<f32>) -> vec3<f32> {
    return tap(source, uv, vec2<f32>(0.0));
}

// Half as wide and high. The fine way has one square of half the size, and four that share their
// corners and sides, so that a small light does not flicker when it moves.
fn smaller(source: texture_2d<f32>, uv: vec2<f32>) -> vec3<f32> {
@if(IS_FAST)
    return corners(source, uv, 1.0);
@else
    return 0.5 * corners(source, uv, 0.5) + 0.125 * corners(source, uv, 1.0)
        + 0.25 * sides(source, uv, 1.0) + 0.125 * middle(source, uv);
}

// Larger again. The places lie further apart than the pixels, by a factor with which the bloom is
// as wide on every screen.
fn larger(source: texture_2d<f32>, uv: vec2<f32>) -> vec3<f32> {
    let reach = numbers.bloom_reach;
@if(IS_FAST)
    return corners(source, uv, 0.5 * reach);
@else
    return 0.25 * middle(source, uv) + 0.5 * sides(source, uv, reach)
        + 0.25 * corners(source, uv, reach);
}

@fragment
fn shrink(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(smaller(source, in.uv), 1.0);
}

// Only what is brighter than the threshold is left, and what comes close to it fades in. The
// exposure counts here as well, although these are colours as they are written.
@fragment
fn select_bright(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let seen = numbers.exposure * smaller(source, in.uv);
    let color = clamp(seen, vec3<f32>(0.0), vec3<f32>(BRIGHTEST));
    let brightness = max(color.r, max(color.g, color.b));
    let soft = clamp(brightness - (THRESHOLD - KNEE), 0.0, 2.0 * KNEE);
    let share = max(soft * soft * 0.25 / KNEE, brightness - THRESHOLD);
    return vec4<f32>(color * share / max(brightness, 1e-4), 1.0);
}

@fragment
fn grow(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let own = textureSampleLevel(level, bilinear, in.uv, 0.0).rgb;
    return vec4<f32>(own + larger(source, in.uv), 1.0);
}
