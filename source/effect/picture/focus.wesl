// Only what is as far away as the menu's figure is sharp (`DepthOfFieldRenderer.Render`
// `0x80C240`, shader "Hidden/PostProcessing/DepthOfField" with the kernel "Medium"). A thin lens
// turns a point elsewhere into a disc.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import CBRW::effect::picture::{
    colours::{to_light, to_written},
    numbers::{bilinear, numbers},
};

@group(0) @binding(2) var picture: texture_2d<f32>;
@if(IS_MULTISAMPLED)
@group(0) @binding(3) var depth: texture_depth_multisampled_2d;
@if(!IS_MULTISAMPLED)
@group(0) @binding(3) var depth: texture_depth_2d;
@group(0) @binding(3) var discs: texture_2d<f32>;

// The profile "LobbyPP": `focusDistance`, `focalLength` in metres and `aperture`.
const FOCUS: f32 = 12.8;
const LENS: f32 = 0.046;
const APERTURE: f32 = 0.5;
// How high the film is, for a picture that is 1080 pixels high.
const FILM: f32 = 0.024 / 1080.0;
// The radius of the largest disc of this kernel, in pixels.
const LARGEST: f32 = 10.0;

fn size_of(source: texture_2d<f32>) -> vec2<f32> {
    return vec2<f32>(textureDimensions(source));
}

// Radii are parts of the picture's height. In front of the sharp things they are negative.
fn largest_radius() -> f32 {
    return min(0.05, LARGEST / size_of(picture).y);
}

// Adds the radius of the disc to each pixel, as a number from 0 to 1.
@fragment
fn measure(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(in.position.xy);
    let height = size_of(picture).y;
    // The original's sky ends at the far plane.
    let raw = max(textureLoad(depth, pixel, 0), numbers.near / numbers.far);
    let behind = 1.0 - FOCUS * raw / numbers.near;
    let radius = LENS * LENS / (APERTURE * (FOCUS - LENS) * FILM * height * 2.0) * behind;
    let share = saturate(0.5 * radius / largest_radius() + 0.5);
    return vec4<f32>(textureLoad(picture, pixel, 0).rgb, share);
}

// Half as wide and high. Of four pixels, those with a large disc and without a bright light count
// most, and the largest disc is taken. From here on, the colours are light.
@fragment
fn shrink(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = 1.0 / size_of(picture);
    var sum = vec4<f32>(0.0);
    var nearest = 1.0;
    var farthest = -1.0;
    for (var i = 0; i < 4; i++) {
        let corner = vec2<f32>(vec2<i32>(i % 2, i / 2)) - 0.5;
        let found = textureSampleLevel(picture, bilinear, in.uv + corner * pixel, 0.0);
        let disc = 2.0 * found.a - 1.0;
        let share = abs(disc) / (max(found.r, max(found.g, found.b)) + 1.0);
        sum += share * vec4<f32>(found.rgb, 1.0);
        nearest = min(nearest, disc);
        farthest = max(farthest, disc);
    }
    let disc = select(farthest, nearest, farthest < -nearest) * largest_radius();
    let color = sum.rgb / max(sum.a, 1e-4) * smoothstep(0.0, 2.0 * pixel.y, abs(disc));
    return vec4<f32>(to_light(color), disc);
}

const TURN: f32 = 6.2831853;

// One in the middle, 7 at 8/15 of the radius and 14 at the whole.
fn place_in_disc(i: i32) -> vec2<f32> {
    if i == 0 {
        return vec2<f32>(0.0);
    }
    let is_outside = i > 7;
    let angle = select(f32(i - 1) / 7.0, f32(i - 8) / 14.0, is_outside) * TURN;
    return select(0.5333333, 1.0, is_outside) * vec2<f32>(cos(angle), sin(angle));
}

// Every pixel collects from those whose discs reach it. What lies in front covers the rest.
@fragment
fn blur(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let size = size_of(picture);
    let margin = 2.0 / size.y;
    let own = textureSampleLevel(picture, bilinear, in.uv, 0.0).a;
    // The picture is half as high as the one that the radius was worked out for.
    let largest = min(0.05, LARGEST / (2.0 * size.y));
    var behind = vec4<f32>(0.0);
    var before = vec4<f32>(0.0);
    for (var i = 0; i < 22; i++) {
        let place = largest * place_in_disc(i);
        let away = length(place);
        let offset = place * vec2<f32>(size.y / size.x, 1.0);
        let found = textureSampleLevel(picture, bilinear, in.uv + offset, 0.0);
        let color = vec4<f32>(found.rgb, 1.0);
        let reach = max(min(own, found.a), 0.0);
        behind += saturate((reach - away + margin) / margin) * color;
        let is_before = f32(-found.a >= 1.0 / size.y);
        before += saturate((-found.a - away + margin) / margin) * is_before * color;
    }
    let far = behind.rgb / select(behind.a, 1.0, behind.a == 0.0);
    let near = before.rgb / select(before.a, 1.0, before.a == 0.0);
    let cover = min(before.a * 3.1415927 / 22.0, 1.0);
    return vec4<f32>(mix(far, near, cover), cover);
}

@fragment
fn soften(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = 1.0 / size_of(picture);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let corner = vec2<f32>(vec2<i32>(i % 2, i / 2)) - 0.5;
        sum += textureSampleLevel(picture, bilinear, in.uv + corner * pixel, 0.0);
    }
    return sum / 4.0;
}

// Puts the discs over the sharp picture.
@fragment
fn combine(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let sharp = textureLoad(picture, vec2<i32>(in.position.xy), 0);
    let blurred = textureSampleLevel(discs, bilinear, in.uv, 0.0);
    let pixel = 1.0 / size_of(picture).y;
    let disc = 2.0 * (sharp.a - 0.5) * largest_radius();
    let behind = smoothstep(2.0 * pixel, 4.0 * pixel, disc);
    let share = behind + blurred.a - behind * blurred.a;
    return vec4<f32>(to_written(mix(to_light(sharp.rgb), blurred.rgb, share)), 1.0);
}
