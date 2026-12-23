// What Unity's shader "Standard" knows of a surface beyond Bevy's material: `Shine` in `mod.rs`.

struct Shine {
    // `_SpecColor` of the "Specular setup", which has no metal.
    specular: vec4<f32>,
    has_specular: u32,
    is_dull: u32,
    mix: u32,
    relief: f32,
    occlusion: f32,
    height: f32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> shine: Shine;

// `Mix` in `mod.rs`.
const GLASS: u32 = 1u;
const VEIL: u32 = 3u;
const ADDED: u32 = 4u;

// What everything that is no metal reflects from the front.
const PLAIN_REFLECTION: f32 = 0.220916301;
