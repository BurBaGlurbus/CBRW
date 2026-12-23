// The shadow of a wall of light (pass "SHADOWCASTER" of "AdultLink/HoloShield"). It has as many
// holes as the player sees through the wall at the same place, whatever the way of the sun, and it
// is solid where the wall looks away from the player.

import bevy_pbr::prepass::io::VertexOutput;
import CBRW::light::holes::is_open;

// Where the player's eye is.
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<storage, read> eye: vec4<f32>;

@fragment
fn fragment(in: VertexOutput) {
    let to_eye = normalize(eye.xyz - in.world_position.xyz);
    let aside = clamp(1.0 - dot(normalize(in.world_normal), to_eye), 0.0, 1.0);
    if (is_open(aside * aside, in.position.xy)) {
        discard;
    }
}
