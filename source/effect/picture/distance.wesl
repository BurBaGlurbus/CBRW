// How far away everything is, in smaller and smaller pictures. The occlusion looks at each of them
// in the form of 16 tiles, one for each place in a square of 4 by 4 pixels, so that neighbours in
// a tile are 4 pixels apart ("MultiScaleVODownsample1" and "MultiScaleVODownsample2").
//
// Unity's pictures begin with the lowest row. All pictures of the occlusion do that here too,
// because the tiles go on where the number of rows does not divide by 64, and that shows.

import CBRW::effect::picture::numbers::numbers;

@if(IS_MULTISAMPLED)
@group(0) @binding(2) var depth: texture_depth_multisampled_2d;
@if(!IS_MULTISAMPLED)
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(2) var source: texture_2d<f32>;
// Half as wide and high as the source, and a quarter.
@group(0) @binding(3) var half: texture_storage_2d<r32float, write>;
@group(0) @binding(4) var half_tiles: texture_storage_2d_array<r32float, write>;
@group(0) @binding(5) var quarter: texture_storage_2d<r32float, write>;
@group(0) @binding(6) var quarter_tiles: texture_storage_2d_array<r32float, write>;
@group(0) @binding(7) var whole: texture_storage_2d<r32float, write>;

// Nothing can hide the sky, and the sky hides nothing.
const SKY: f32 = 1e5;
// The things in the player's hand come first, whatever else is there (`hand.wesl`). A camera of
// its own draws them over the finished picture in the original, so that they have no occlusion.
const HAND: f32 = 0.9;

// In parts of the original's far plane.
fn distance_at(pixel: vec2<u32>) -> f32 {
    let size = textureDimensions(depth);
    if any(pixel >= size) {
        return SKY;
    }
    // Of a pixel with several samples, the first one counts.
    let raw = textureLoad(depth, vec2<u32>(pixel.x, size.y - 1 - pixel.y), 0);
    if raw <= 0.0 || raw >= HAND {
        return SKY;
    }
    return numbers.near / (raw * numbers.far);
}

fn tile_of(texel: vec2<u32>) -> u32 {
    let place = texel % 4;
    return place.y * 4 + place.x;
}

fn deal_out(texel: vec2<u32>, distance: f32) {
    let value = vec4<f32>(distance);
    textureStore(half, texel, value);
    textureStore(half_tiles, texel / 4, tile_of(texel), value);
    if all(texel % 2 == vec2<u32>(0)) {
        let texel = texel / 2;
        textureStore(quarter, texel, value);
        textureStore(quarter_tiles, texel / 4, tile_of(texel), value);
    }
}

@compute @workgroup_size(8, 8, 1)
fn measure(@builtin(global_invocation_id) texel: vec3<u32>) {
    for (var y = 0u; y < 2; y++) {
        for (var x = 0u; x < 2; x++) {
            let pixel = 2 * texel.xy + vec2<u32>(x, y);
            textureStore(whole, pixel, vec4<f32>(distance_at(pixel)));
        }
    }
    deal_out(texel.xy, distance_at(2 * texel.xy));
}

@compute @workgroup_size(8, 8, 1)
fn shrink(@builtin(global_invocation_id) texel: vec3<u32>) {
    let place = 2 * texel.xy;
    // Direct3D reads 0 outside of a picture, so there the tiles go on right before the eye. At
    // 1440 rows this makes the upper edge of the picture up to 5 % darker.
    var distance = 0.0;
    if all(place < textureDimensions(source)) {
        distance = textureLoad(source, place, 0).r;
    }
    deal_out(texel.xy, distance);
}
