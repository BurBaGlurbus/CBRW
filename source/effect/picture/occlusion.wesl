// How open each place of the picture is: gaps and corners get less light. Each place looks at 36
// others within a ball around itself, always at two on opposite sides ("Multi-Scale Volumetric
// Obscurance" of Microsoft's MiniEngine, which the original's "MultiScaleVORender" follows).

import CBRW::effect::picture::numbers::numbers;

@group(0) @binding(1) var nearest: sampler;
@group(0) @binding(2) var tiles: texture_2d_array<f32>;
@group(0) @binding(3) var openness: texture_storage_2d<r32float, write>;

// `AmbientOcclusion.intensity` and `AmbientOcclusion.thicknessModifier` of the profile "GamePP".
const INTENSITY: f32 = 0.37;
const THICKNESS: f32 = 1.85;
// How far the ball reaches, in pixels of a tile.
const RADIUS: f32 = 5.0;

// What the 64 invocations of a group share: 16 rows of 16 distances out of one tile. Those that
// the group looks from begin at the fourth.
const ROW: u32 = 16;
const MARGIN: u32 = 4;
var<workgroup> distances: array<f32, 256>;

// Each invocation fetches four of them.
fn fetch(corner: vec2<u32>, tile: u32, own: vec2<u32>) {
    let size = vec2<f32>(textureDimensions(tiles));
    let place = (vec2<f32>(corner + own) - 3.0) / size;
    let around = textureGather(0, tiles, nearest, place, tile);
    let first = 2 * (own.y * ROW + own.x);
    distances[first] = around.w;
    distances[first + 1] = around.z;
    distances[first + ROW] = around.x;
    distances[first + ROW + 1] = around.y;
}

// Around which of the shared distances it lies. `flatness` is its own distance from the eye divided
// by how deep it is at the two places.
struct Ball {
    middle: u32,
    flatness: f32,
}

// 1 if both places are on a level with the middle. What lies far in front of the ball does not
// belong to the same thing. It hides nothing, and the place on the other side counts instead.
fn openness_between(ball: Ball, step: u32) -> f32 {
    let around = vec2<f32>(distances[ball.middle + step], distances[ball.middle - step]);
    let behind = (around / distances[ball.middle] - 1.0) * ball.flatness + 0.5;
    let is_other = saturate(-behind / THICKNESS);
    let open = clamp(behind, is_other.yx, vec2<f32>(1.0));
    return saturate(open.x + open.y - is_other.x * is_other.y);
}

// The openness between the places that are `x` and `y` steps away to all sides, and how much it
// counts. `count` balls fit between the middle and the eye.
fn ring(middle: u32, x: u32, y: u32, count: f32) -> vec2<f32> {
    let depth = sqrt(1.0 - f32(x * x + y * y) / (RADIUS * RADIUS));
    let ball = Ball(middle, count / depth);
    if x == 0 {
        let open = openness_between(ball, y) + openness_between(ball, y * ROW);
        return depth * 2.0 * vec2<f32>(open, 2.0);
    }
    let open = openness_between(ball, y * ROW + x) + openness_between(ball, y * ROW - x);
    if x == y {
        return depth * 2.0 * vec2<f32>(open, 2.0);
    }
    let other = openness_between(ball, x * ROW + y) + openness_between(ball, x * ROW - y);
    return depth * 2.0 * vec2<f32>(open + other, 4.0);
}

@compute @workgroup_size(8, 8, 1)
fn look_around(
    @builtin(global_invocation_id) texel: vec3<u32>,
    @builtin(local_invocation_id) own: vec3<u32>,
) {
    fetch(texel.xy, texel.z, own.xy);
    workgroupBarrier();
    let middle = (own.y + MARGIN) * ROW + own.x + MARGIN;
    let count = f32(textureDimensions(tiles).x) / (4.0 * RADIUS * numbers.half_width);
    let sum = ring(middle, 0, 2, count) + ring(middle, 0, 4, count) + ring(middle, 1, 1, count)
        + ring(middle, 2, 2, count) + ring(middle, 3, 3, count) + ring(middle, 1, 3, count)
        + ring(middle, 2, 4, count);
    let open = mix(1.0, sum.x / sum.y, INTENSITY);
    let pixel = 4 * texel.xy + vec2<u32>(texel.z % 4, texel.z / 4);
    textureStore(openness, pixel, vec4<f32>(open));
}
