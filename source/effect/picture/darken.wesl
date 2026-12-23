// Takes light away from gaps and corners. What this returns is multiplied with the picture.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import CBRW::effect::picture::numbers::numbers;

@group(0) @binding(2) var openness: texture_2d<f32>;
@group(0) @binding(3) var distances: texture_2d<f32>;

// Fog hides the occlusion as it hides everything else (pass "ForwardComposite" of the shader
// "Hidden/PostProcessing/MultiScaleVO").
@fragment
fn darken(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(in.position.xy);
    let hidden = 1.0 - textureLoad(openness, pixel, 0).r;
    let away = textureLoad(distances, pixel, 0).r * numbers.far - numbers.near;
    let fog = numbers.fog_density * away;
    let share = 1.0 - hidden * exp2(-fog * fog);
    return vec4<f32>(vec3<f32>(pow(share, numbers.contrast)), 1.0);
}
