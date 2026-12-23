// Makes a small picture of the occlusion twice as large ("MultiScaleVOUpsample"). It is softened
// before, but not across the edge of a thing, and each pixel takes most from the places that are
// as far away as itself.

@group(0) @binding(1) var nearest: sampler;
@group(0) @binding(2) var small_distances: texture_2d<f32>;
@group(0) @binding(3) var small_openness: texture_2d<f32>;
@group(0) @binding(4) var distances: texture_2d<f32>;
@group(0) @binding(5) var enlarged: texture_storage_2d<r32float, write>;
// What was found at this size. The openness of all sizes is multiplied.
@if(HAS_OWN)
@group(0) @binding(6) var openness: texture_2d<f32>;

// `AmbientOcclusion.blurTolerance` -4.6 and `upsampleTolerance` -12 as powers of ten. The third
// one, `noiseFilterTolerance` 0, makes 1 out of both together.
const BLUR_TOLERANCE: f32 = 2.5118864e-5;
const TOLERANCE: f32 = 1e-12;
const CALM: f32 = 1.0;
// The width at which the tolerance for the blur was set.
const WIDTH: f32 = 1920.0;

// What the 64 invocations of a group share: 16 by 16 texels of the small picture. Those around
// which the group writes begin at the second.
const ROW: u32 = 16;
const MARGIN: u32 = 2;
// Between the 8 by 8 corners of the texels that a group writes around are so many texels.
const COLUMNS: u32 = 9;
// 1 / distance.
var<workgroup> nearness: array<f32, 256>;
var<workgroup> open: array<f32, 256>;
var<workgroup> soft_rows: array<f32, 256>;
var<workgroup> soft: array<f32, 256>;

// Each invocation fetches four of them.
fn fetch(corner: vec2<u32>, own: vec2<u32>) {
    let size = vec2<f32>(textureDimensions(small_openness));
    let place = (vec2<f32>(corner + own) - 2.0) / size;
    let near = 1.0 / textureGather(0, small_distances, nearest, place);
    let around = textureGather(0, small_openness, nearest, place);
    let first = 2 * (own.y * ROW + own.x);
    let places = first + vec4<u32>(ROW, ROW + 1, 1, 0);
    for (var i = 0u; i < 4; i++) {
        nearness[places[i]] = near[i];
        open[places[i]] = around[i];
    }
}

// Whether the slope goes on between the five texels around `at`: on the first side, in the middle
// and on the last side.
fn find_slopes(at: u32, step: u32) -> vec3<bool> {
    let least = WIDTH / f32(textureDimensions(small_openness).x);
    let first = nearness[at - 2 * step];
    let before = nearness[at - step];
    let after = nearness[at + step];
    let last = nearness[at + 2 * step];
    let rises = vec4<f32>(before - first, nearness[at] - before, after - nearness[at], last - after);
    let lengths = rises * rises + least;
    let products = rises.xyz * rises.yzw + least;
    let tolerance = 1.0 - BLUR_TOLERANCE * least;
    return products * products > lengths.xyz * lengths.yzw * tolerance * tolerance;
}

// The mean of five texels. Those behind an edge are replaced by the last one before it.
fn soften(first: f32, before: f32, own: f32, after: f32, last: f32, goes_on: vec3<bool>) -> f32 {
    let near_before = select(own, before, goes_on.x || goes_on.y);
    let far_before = select(near_before, first, goes_on.x);
    let near_after = select(own, after, goes_on.y || goes_on.z);
    let far_after = select(near_after, last, goes_on.z);
    return ((far_before + far_after) / 2.0 + near_before + own + near_after) / 4.0;
}

fn soften_row(at: u32) {
    soft_rows[at] = soften(open[at - 2], open[at - 1], open[at], open[at + 1], open[at + 2],
        find_slopes(at, 1));
}

fn soften_column(at: u32) {
    soft[at] = soften(soft_rows[at - 2 * ROW], soft_rows[at - ROW], soft_rows[at],
        soft_rows[at + ROW], soft_rows[at + 2 * ROW], find_slopes(at, ROW));
}

// The four texels around a pixel, beginning with the one that it lies in.
fn blend(own: f32, distance: f32, distances: vec4<f32>, around: vec4<f32>) -> f32 {
    let weights = vec4<f32>(9.0, 3.0, 1.0, 3.0) / (abs(distance - distances) + TOLERANCE);
    return own * (dot(weights, around) + CALM) / (dot(weights, vec4<f32>(1.0)) + CALM);
}

// Nothing happens outside of the picture.
fn put(corner: vec2<u32>, x: i32, y: i32, value: f32) {
    textureStore(enlarged, 2 * vec2<i32>(corner) + vec2<i32>(x, y), vec4<f32>(value));
}

// Each invocation writes the four pixels around the corner between four texels.
@compute @workgroup_size(8, 8, 1)
fn enlarge(
    @builtin(global_invocation_id) corner: vec3<u32>,
    @builtin(local_invocation_id) own: vec3<u32>,
    @builtin(local_invocation_index) index: u32,
) {
    fetch(corner.xy, own.xy);
    workgroupBarrier();
    for (var i = index; i < COLUMNS * (COLUMNS + 2 * MARGIN); i += 64) {
        soften_row(i / COLUMNS * ROW + i % COLUMNS + MARGIN);
    }
    workgroupBarrier();
    for (var i = index; i < COLUMNS * COLUMNS; i += 64) {
        soften_column((i / COLUMNS + MARGIN) * ROW + i % COLUMNS + MARGIN);
    }
    workgroupBarrier();
    // Beginning at the lower left, as `textureGather` does.
    let at = (own.y + MARGIN) * ROW + own.x + MARGIN;
    let around = vec4<f32>(soft[at + ROW], soft[at + ROW + 1], soft[at + 1], soft[at]);
    let small = 1.0 / vec4<f32>(nearness[at + ROW], nearness[at + ROW + 1], nearness[at + 1],
        nearness[at]);
    let place = 2.0 * vec2<f32>(corner.xy) / vec2<f32>(textureDimensions(distances));
    let large = textureGather(0, distances, nearest, place);
    @if(HAS_OWN)
    let found = textureGather(0, openness, nearest, place);
    @if(!HAS_OWN)
    let found = vec4<f32>(1.0);
    put(corner.xy, -1, 0, blend(found.x, large.x, small, around));
    put(corner.xy, 0, 0, blend(found.y, large.y, small.yzwx, around.yzwx));
    put(corner.xy, 0, -1, blend(found.z, large.z, small.zwxy, around.zwxy));
    put(corner.xy, -1, -1, blend(found.w, large.w, small.wxyz, around.wxyz));
}
