// Smooth edges for the finished picture: "SMAA: Enhanced Subpixel Morphological Antialiasing" by
// Jorge Jimenez, Jose I. Echevarria, Belen Masia, Fernando Navarro and Diego Gutierrez, with the
// quality "High" and the two tables of the original (shader
// "Hidden/PostProcessing/SubpixelMorphologicalAntialiasing", passes 2, 5 and 6).
//
// First, each pixel learns whether there is an edge to its left (red) and above it (green). Then
// the ends of these edges are searched. Their shape and length say how much of a pixel lies on
// the other side of the line that they stand for. Last, that much of the pixel on the other side
// is mixed in.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import CBRW::effect::picture::numbers::bilinear;

@group(0) @binding(2) var picture: texture_2d<f32>;
@group(0) @binding(2) var edges: texture_2d<f32>;
@group(0) @binding(3) var shares: texture_2d<f32>;
@group(0) @binding(3) var areas: texture_2d<f32>;
@group(0) @binding(4) var lengths: texture_2d<f32>;

// Colours that differ by less are no edge.
const THRESHOLD: f32 = 0.1;
// Nor are those beside which there is an edge that is stronger by this factor.
const CONTRAST: f32 = 2.0;
// Two pixels each.
const LONGEST: f32 = 16.0;
const LONGEST_DIAGONAL: f32 = 8.0;
// How much less is mixed at a corner.
const CORNER: f32 = 0.75;

fn color_at(pixel: vec2<i32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(picture)) - 1;
    return textureLoad(picture, clamp(pixel, vec2<i32>(0), last), 0).rgb;
}

fn difference(one: vec3<f32>, other: vec3<f32>) -> f32 {
    let by = abs(one - other);
    return max(by.r, max(by.g, by.b));
}

@fragment
fn find_edges(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(in.position.xy);
    let own = color_at(pixel);
    let left = color_at(pixel - vec2<i32>(1, 0));
    let above = color_at(pixel - vec2<i32>(0, 1));
    let steps = vec2<f32>(difference(own, left), difference(own, above));
    let found = vec2<f32>(steps >= vec2<f32>(THRESHOLD));
    if all(found == vec2<f32>(0.0)) {
        discard;
    }
    let right = difference(own, color_at(pixel + vec2<i32>(1, 0)));
    let below = difference(own, color_at(pixel + vec2<i32>(0, 1)));
    let before_left = difference(left, color_at(pixel - vec2<i32>(2, 0)));
    let before_above = difference(above, color_at(pixel - vec2<i32>(0, 2)));
    let strongest = max(
        max(max(steps.x, steps.y), max(right, below)),
        max(before_left, before_above),
    );
    return vec4<f32>(found * vec2<f32>(CONTRAST * steps >= vec2<f32>(strongest)), 0.0, 0.0);
}

// `place` is in pixels here. Between the pixels, the four around are mixed, so that one look tells
// about several of them.
fn edges_at(place: vec2<f32>) -> vec2<f32> {
    let size = vec2<f32>(textureDimensions(edges));
    return textureSampleLevel(edges, bilinear, place / size, 0.0).rg;
}

// How much two edges belong to one line, for its two ends: the distances to them, and which edges
// cross it there.
fn area_of(distances: vec2<f32>, crossings: vec2<f32>) -> vec2<f32> {
    let texel = 16.0 * round(4.0 * crossings) + distances + 0.5;
    return textureSampleLevel(areas, bilinear, texel / vec2<f32>(160.0, 560.0), 0.0).rg;
}

// The right half of the same table.
fn area_of_diagonal(distances: vec2<f32>, crossings: vec2<f32>) -> vec2<f32> {
    let texel = 20.0 * crossings + distances + vec2<f32>(80.5, 0.5);
    return textureSampleLevel(areas, bilinear, texel / vec2<f32>(160.0, 560.0), 0.0).rg;
}

// A look between three pixels at the same time: 1 or 0 for the red edge at 0.75 of a pixel.
fn separate(found: vec2<f32>) -> vec2<f32> {
    return round(vec2<f32>(found.r * abs(5.0 * found.r - 3.75), found.g));
}

struct End {
    // In pixels.
    distance: f32,
    // Below 0.9 if the line ends there. Otherwise it goes on, and nobody knows how it ends.
    goes_on: f32,
    last: vec2<f32>,
}

// Along the diagonal from the lower left to the upper right.
fn follow_rising(place: vec2<f32>, direction: vec2<f32>) -> End {
    var end = End(-1.0, 1.0, vec2<f32>(0.0));
    while end.distance < LONGEST_DIAGONAL - 1.0 && end.goes_on > 0.9 {
        end.distance += 1.0;
        end.last = edges_at(place + (end.distance + 1.0) * direction);
        end.goes_on = (end.last.x + end.last.y) / 2.0;
    }
    return end;
}

// Along the other one. Both edges of a step lie in different pixels there.
fn follow_falling(place: vec2<f32>, direction: vec2<f32>) -> End {
    var end = End(-1.0, 1.0, vec2<f32>(0.0));
    let between = place + vec2<f32>(0.25, 0.0);
    while end.distance < LONGEST_DIAGONAL - 1.0 && end.goes_on > 0.9 {
        end.distance += 1.0;
        end.last = separate(edges_at(between + (end.distance + 1.0) * direction));
        end.goes_on = (end.last.x + end.last.y) / 2.0;
    }
    return end;
}

fn rising_shares(place: vec2<f32>, own: vec2<f32>) -> vec2<f32> {
    var one = End(0.0, 0.0, vec2<f32>(0.0));
    if own.r > 0.0 {
        one = follow_rising(place, vec2<f32>(-1.0, 1.0));
        one.distance += f32(one.last.g > 0.9);
    }
    let other = follow_rising(place, vec2<f32>(1.0, -1.0));
    if one.distance + other.distance <= 2.0 {
        return vec2<f32>(0.0);
    }
    let left = place + vec2<f32>(0.25 - one.distance, one.distance) - vec2<f32>(1.0, 0.0);
    let right = place + vec2<f32>(other.distance, -0.25 - other.distance) + vec2<f32>(1.0, 0.0);
    let at_left = separate(edges_at(left));
    let at_right = separate(edges_at(right));
    var crossings = 2.0 * vec2<f32>(at_left.g, at_right.g) + vec2<f32>(at_left.r, at_right.r);
    let is_open = vec2<f32>(one.goes_on, other.goes_on) >= vec2<f32>(0.9);
    crossings = select(crossings, vec2<f32>(0.0), is_open);
    return area_of_diagonal(vec2<f32>(one.distance, other.distance), crossings);
}

fn falling_shares(place: vec2<f32>) -> vec2<f32> {
    let one = follow_falling(place, vec2<f32>(-1.0, -1.0));
    var other = End(0.0, 0.0, vec2<f32>(0.0));
    if edges_at(place + vec2<f32>(1.0, 0.0)).r > 0.0 {
        other = follow_falling(place, vec2<f32>(1.0, 1.0));
        other.distance += f32(other.last.g > 0.9);
    }
    if one.distance + other.distance <= 2.0 {
        return vec2<f32>(0.0);
    }
    let left = place - one.distance;
    let at_right = edges_at(place + other.distance + vec2<f32>(1.0, 0.0));
    var crossings = 2.0 * vec2<f32>(edges_at(left - vec2<f32>(1.0, 0.0)).g, at_right.g)
        + vec2<f32>(edges_at(left - vec2<f32>(0.0, 1.0)).r, at_right.r);
    let is_open = vec2<f32>(one.goes_on, other.goes_on) >= vec2<f32>(0.9);
    crossings = select(crossings, vec2<f32>(0.0), is_open);
    return area_of_diagonal(vec2<f32>(one.distance, other.distance), crossings).gr;
}

// How many pixels before the last look the line has ended. `half` is 0.5 for the way back.
fn overshoot(last: vec2<f32>, half: f32) -> f32 {
    let texel = vec2<f32>(32.0, -32.0) * last + vec2<f32>(66.0 * half + 0.5, 32.5);
    let found = textureSampleLevel(lengths, bilinear, texel / vec2<f32>(64.0, 16.0), 0.0).r;
    return 3.25 - 255.0 / 127.0 * found;
}

// Where the edge ends that `along` leads to, two pixels at a time. `is_level` says that it lies
// above the pixels, not to their left.
fn find_end(start: vec2<f32>, along: vec2<f32>, is_level: bool, half: f32) -> f32 {
    var place = start;
    // The edge that is followed comes second, one that crosses it first.
    var last = vec2<f32>(0.0, 1.0);
    for (var step = 0.0; step < LONGEST; step += 1.0) {
        if last.g <= 0.8281 || last.r != 0.0 {
            break;
        }
        let found = edges_at(place);
        last = select(found.gr, found, is_level);
        place += 2.0 * along;
    }
    let end = place - overshoot(last, half) * along;
    return select(end.y, end.x, is_level);
}

fn near_corner(distances: vec2<f32>, crossings: vec4<f32>) -> vec2<f32> {
    let is_nearer = vec2<f32>(distances <= distances.yx);
    let less = CORNER * is_nearer / (is_nearer.x + is_nearer.y);
    let ends = vec2<f32>(dot(less, crossings.xy), dot(less, crossings.zw));
    return saturate(1.0 - ends);
}

// For the edge above the pixel.
fn level_shares(place: vec2<f32>) -> vec2<f32> {
    let start = place + vec2<f32>(-0.25, -0.125);
    let left = find_end(start, vec2<f32>(-1.0, 0.0), true, 0.0);
    let right = find_end(place + vec2<f32>(1.25, -0.125), vec2<f32>(1.0, 0.0), true, 0.5);
    let distances = abs(round(vec2<f32>(left, right) - place.x));
    let height = place.y - 0.25;
    let crossings = vec2<f32>(edges_at(vec2<f32>(left, height)).r,
        edges_at(vec2<f32>(right + 1.0, height)).r);
    let below = vec2<f32>(edges_at(vec2<f32>(left, place.y + 1.0)).r,
        edges_at(vec2<f32>(right + 1.0, place.y + 1.0)).r);
    let above = vec2<f32>(edges_at(vec2<f32>(left, place.y - 2.0)).r,
        edges_at(vec2<f32>(right + 1.0, place.y - 2.0)).r);
    return area_of(sqrt(distances), crossings) * near_corner(distances, vec4<f32>(below, above));
}

// For the edge to its left.
fn upright_shares(place: vec2<f32>) -> vec2<f32> {
    let start = place + vec2<f32>(-0.125, -0.25);
    let top = find_end(start, vec2<f32>(0.0, -1.0), false, 0.0);
    let bottom = find_end(place + vec2<f32>(-0.125, 1.25), vec2<f32>(0.0, 1.0), false, 0.5);
    let distances = abs(round(vec2<f32>(top, bottom) - place.y));
    let side = place.x - 0.25;
    let crossings = vec2<f32>(edges_at(vec2<f32>(side, top)).g,
        edges_at(vec2<f32>(side, bottom + 1.0)).g);
    let right = vec2<f32>(edges_at(vec2<f32>(place.x + 1.0, top)).g,
        edges_at(vec2<f32>(place.x + 1.0, bottom + 1.0)).g);
    let left = vec2<f32>(edges_at(vec2<f32>(place.x - 2.0, top)).g,
        edges_at(vec2<f32>(place.x - 2.0, bottom + 1.0)).g);
    return area_of(sqrt(distances), crossings) * near_corner(distances, vec4<f32>(right, left));
}

@fragment
fn find_shares(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let place = in.position.xy;
    let own = textureLoad(edges, vec2<i32>(place), 0).rg;
    var level = vec2<f32>(0.0);
    var is_diagonal = false;
    if own.g > 0.0 {
        level = rising_shares(place, own) + falling_shares(place);
        is_diagonal = level.x != -level.y;
        if !is_diagonal {
            level = level_shares(place);
        }
    }
    var upright = vec2<f32>(0.0);
    if own.r > 0.0 && !is_diagonal {
        upright = upright_shares(place);
    }
    return vec4<f32>(level, upright);
}

@fragment
fn mix_neighbours(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(in.position.xy);
    let last = vec2<i32>(textureDimensions(shares)) - 1;
    let own = textureLoad(shares, pixel, 0);
    // To the right, below, to the left and above.
    let to_right = textureLoad(shares, min(pixel + vec2<i32>(1, 0), last), 0).a;
    let to_below = textureLoad(shares, min(pixel + vec2<i32>(0, 1), last), 0).g;
    let around = vec4<f32>(to_right, to_below, own.b, own.r);
    if dot(around, vec4<f32>(1.0)) < 1e-5 {
        return textureLoad(picture, pixel, 0);
    }
    let is_level = max(around.x, around.z) > max(around.y, around.w);
    let mixed = select(around.yw, around.xz, is_level);
    let along = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), is_level);
    let size = vec2<f32>(textureDimensions(picture));
    let one = (in.position.xy + mixed.x * along) / size;
    let other = (in.position.xy - mixed.y * along) / size;
    return (mixed.x * textureSampleLevel(picture, bilinear, one, 0.0)
        + mixed.y * textureSampleLevel(picture, bilinear, other, 0.0)) / (mixed.x + mixed.y);
}
