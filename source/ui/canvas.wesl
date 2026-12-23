// Draws everything of the interface. The original mixes it with what is behind it as colours are
// written on the screen ("UI/Default" with `SrcAlpha OneMinusSrcAlpha`), and that is what the picture
// holds until Bevy's last pass turns it into light. Bevy's own shader of the interface would put light
// into it, but its shapes are used here.

import bevy_ui_render::ui::{
    BORDER_ANY, TEXTURED, VertexOutput, draw_uinode_background, draw_uinode_border, enabled,
    sprite_sampler, sprite_texture, view,
};
import CBRW::effect::picture::colours::to_written;

// The flags of `source/ui/canvas.rs`, beside those of Bevy.
const DIAL: u32 = 65536u;

const TURN: f32 = 6.2831853;

// The original's corners have a byte for each part of their colour (`Color32`).
fn in_bytes(color: vec4<f32>) -> vec4<f32> {
    return round(255.0 * saturate(color)) / 255.0;
}

@vertex
fn vertex(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // Bevy hands over light.
    @location(2) light: vec4<f32>,
    @location(3) flags: u32,
    @location(4) radius_x: vec4<f32>,
    @location(5) radius_y: vec4<f32>,
    @location(6) border: vec4<f32>,
    @location(7) size: vec2<f32>,
    @location(8) point: vec2<f32>,
) -> VertexOutput {
    var out: VertexOutput;
    out.uv = uv;
    out.color = in_bytes(vec4<f32>(to_written(light.rgb), light.a));
    out.size = size;
    out.flags = flags;
    out.radius_x = radius_x;
    out.radius_y = radius_y;
    out.border = border;
    out.point = point;
    out.position = view.clip_from_world * vec4<f32>(position, 1.0);
    return out;
}

// How far a point is around the middle, from the top and against the clock, from 0 to 1.
fn turn_to(point: vec2<f32>) -> f32 {
    return fract(atan2(-point.x, -point.y) / TURN);
}

// All pictures of the interface hold their colours as they are written, too.
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    var color = in.color;
    let texel = textureSample(sprite_texture, sprite_sampler, in.uv);
    if enabled(in.flags, TEXTURED) {
        color *= texel;
    }
    if enabled(in.flags, DIAL) {
        color.a *= f32(turn_to(in.point) < in.border.x);
        return color;
    }
    if enabled(in.flags, BORDER_ANY) {
        return draw_uinode_border(
            color, in.point, in.size, in.radius_x, in.radius_y, in.border, in.flags,
        );
    }
    return draw_uinode_background(
        color, in.point, in.size, in.radius_x, in.radius_y, in.border, in.flags,
    );
}
