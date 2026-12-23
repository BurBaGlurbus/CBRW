// What moves is smeared along its way (`MotionBlurRenderer.Render` `0x8115B0`, shader
// "Hidden/PostProcessing/MotionBlur"), after "A Reconstruction Filter for Plausible Motion Blur"
// by Morgan McGuire, Padraic Hennessy, Michael Bukowski and Brian Osman. Each tile of the picture
// knows the longest way in it and around it, and each pixel collects along that way and its own.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import CBRW::effect::picture::numbers::{bilinear, numbers};

@group(0) @binding(2) var picture: texture_2d<f32>;
@group(0) @binding(2) var ways: texture_2d<f32>;
@if(IS_MULTISAMPLED) {
@group(0) @binding(2) var motion: texture_multisampled_2d<f32>;
@group(0) @binding(3) var depth: texture_depth_multisampled_2d;
}
@else {
@group(0) @binding(2) var motion: texture_2d<f32>;
@group(0) @binding(3) var depth: texture_depth_2d;
}
@group(0) @binding(3) var own_ways: texture_2d<f32>;
@group(0) @binding(4) var longest_ways: texture_2d<f32>;

// `MotionBlur.shutterAngle` 270 of 360 degrees, and `MotionBlur.sampleCount` 10, for two sides.
const SHUTTER: f32 = 0.75;
const MOST_STEPS: f32 = 5.0;
// The original keeps ways and depths with 10 bits.
const STEPS_OF_10_BITS: f32 = 1023.0;
// Less than one of these steps. Whatever is closer has a depth of 0.
const NEAREST: f32 = 1e-4;
// The things in the player's hand come first, whatever else is there (`hand.wesl`). They move
// with the camera.
const HAND: f32 = 0.9;
const TURN: f32 = 6.2831853;

// Half of the way since the last frame, in pixels. That is as far as the smear reaches to
// either side.
fn way_of(pixel: vec2<i32>, raw: f32, size: vec2<f32>) -> vec2<f32> {
    if raw >= HAND {
        return vec2<f32>(0.0);
    }
    var by = textureLoad(motion, pixel, 0).xy;
    if all(by == vec2<f32>(0.0)) {
        // The sky and a few materials do not write it. They stand still, and only the camera moves.
        let place = (vec2<f32>(pixel) + 0.5) / size;
        let here = vec2<f32>(2.0 * place.x - 1.0, 1.0 - 2.0 * place.y);
        let before = numbers.last_clip_from_clip * vec4<f32>(here, raw, 1.0);
        by = (here - before.xy / before.w) * vec2<f32>(0.5, -0.5);
    }
    return 0.5 * SHUTTER * by * size;
}

// No way is longer than this many pixels.
fn longest(size: vec2<f32>) -> f32 {
    return floor(0.05 * size.y);
}

@fragment
fn record(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(in.position.xy);
    let size = vec2<f32>(textureDimensions(depth));
    let raw = textureLoad(depth, pixel, 0);
    var way = way_of(pixel, raw, size) / longest(size);
    way /= max(1.0, length(way));
    let distance = numbers.near / max(raw * numbers.far, numbers.near);
    let kept = vec3<f32>(0.5 * way + 0.5, distance);
    return vec4<f32>(round(kept * STEPS_OF_10_BITS) / STEPS_OF_10_BITS, 0.0);
}

fn way_at(uv: vec2<f32>) -> vec2<f32> {
    return textureSampleLevel(ways, bilinear, uv, 0.0).xy;
}

fn longer(one: vec2<f32>, other: vec2<f32>) -> vec2<f32> {
    return select(one, other, dot(one, one) < dot(other, other));
}

// The longest way of four pixels. Half as wide and high.
@fragment
fn shrink(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(ways));
    var found = vec2<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let corner = vec2<f32>(vec2<i32>(i % 2, i / 2)) - 0.5;
        var way = way_at(in.uv + corner / size);
@if(IS_KEPT)
        way = (2.0 * way - 1.0) * longest(size);
        found = longer(found, way);
    }
    return vec4<f32>(found, 0.0, 0.0);
}

// The longest way in a tile.
@fragment
fn collect(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(ways));
    let count = i32(numbers.tile_width);
    var found = vec2<f32>(0.0);
    for (var y = 0; y < count; y++) {
        for (var x = 0; x < count; x++) {
            let step = vec2<f32>(vec2<i32>(x, y)) - 0.5 * f32(count - 1);
            found = longer(found, way_at(in.uv + step / size));
        }
    }
    return vec4<f32>(found, 0.0, 0.0);
}

// And in the tiles around it. The own one counts a little more.
@fragment
fn spread(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    const MORE: f32 = 1.01;
    let size = vec2<f32>(textureDimensions(ways));
    var found = MORE * way_at(in.uv);
    for (var i = 0; i < 9; i++) {
        let step = vec2<f32>(vec2<i32>(i % 3, i / 3) - 1);
        if i != 4 {
            found = longer(found, way_at(in.uv + step / size));
        }
    }
    return vec4<f32>(found / MORE, 0.0, 0.0);
}

fn noise_at(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(floor(pixel), vec2<f32>(0.06711056, 0.00583715))));
}

@fragment
fn smear(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(picture));
    let own = textureLoad(picture, vec2<i32>(in.position.xy), 0);
    // The borders between the tiles are torn.
    let angle = TURN * noise_at(in.position.xy + vec2<f32>(2.0 * size.x, 0.0));
    let jitter = 0.25 * vec2<f32>(cos(angle), sin(angle));
    let tiles = vec2<f32>(textureDimensions(longest_ways));
    let way = textureSampleLevel(longest_ways, bilinear, in.uv + jitter / tiles, 0.0).xy;
    let reach = length(way);
    if reach < 2.0 {
        return own;
    }
    let kept = textureLoad(own_ways, vec2<i32>(in.position.xy), 0).xyz;
    let most = longest(size);
    let own_way = (2.0 * kept.xy - 1.0) * most;
    let own_reach = max(length(own_way), 0.5);
    // Its own way, made as long as the longest one, unless it hardly moves itself.
    let other = select(way, own_way * reach / own_reach, reach < 2.0 * own_reach);
    let count = floor(min(MOST_STEPS, reach / 2.0));
    let step = 1.0 / count;
    let shift = (noise_at(in.position.xy) - 0.5) * step;
    var far_reach = max(length(own_way), 1.0);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 2 * i32(count); i++) {
        // From the outside inwards, on both sides. Every second pair follows the other way.
        let share = 1.0 - step * (0.5 + f32(i / 2));
        let along = select(way, other, i % 4 >= 2);
        let at = select(share, -share, i % 2 == 1) + shift;
        let uv = in.uv + at * along / size;
        let color = textureSampleLevel(picture, bilinear, uv, 0.0).rgb;
        let there = textureSampleLevel(own_ways, bilinear, uv, 0.0).xyz;
        let is_before = saturate((kept.z - there.z) * 20.0 / max(kept.z, NEAREST));
        let there_reach = length((2.0 * there.xy - 1.0) * most);
        let blur = mix(far_reach, there_reach, is_before);
        let weight = saturate(blur - reach * abs(at)) / blur * (1.2 - share);
        sum += weight * vec4<f32>(color, 1.0);
        far_reach = max(far_reach, blur);
    }
    sum += 1.2 / (far_reach * 2.0 * count) * vec4<f32>(own.rgb, 1.0);
    return vec4<f32>(sum.rgb / sum.a, own.a);
}
