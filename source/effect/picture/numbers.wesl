// What all steps know about the camera and its picture (`numbers.rs`).

struct Numbers {
    // From a place in this picture to the one that it had in the last picture, if it stood still
    // in the world.
    last_clip_from_clip: mat4x4<f32>,
    // Where this frame's noise begins, and which of the pictures of noise it is.
    noise_start: vec2<u32>,
    noise_layer: u32,
    // `tile_width` in `motion.rs`.
    tile_width: u32,
    // How strong the steps are (`profile.rs`).
    occlusion: f32,
    thickness: f32,
    glow: f32,
    shutter_time: f32,
    steps: f32,
    exposure: f32,
    steepness: f32,
    // `Sizes::reach` in `bloom.rs`.
    bloom_reach: f32,
    // The camera's near plane, and the far plane of the original's camera.
    near: f32,
    far: f32,
    // The width of the view at a distance of 1, from its middle on.
    half_width: f32,
    // Of the exponential squared fog.
    fog_density: f32,
    // The power that does with light what a factor does with written colours.
    contrast: f32,
}

@group(0) @binding(0) var<uniform> numbers: Numbers;
// Mixes the four pixels around a place, and repeats those at the edge.
@group(0) @binding(1) var bilinear: sampler;
