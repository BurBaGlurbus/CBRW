// The original computes with colours as they are written on the screen (`m_ActiveColorSpace` is
// gamma). Bevy's interface and the screen want light, so the finished picture is turned into it at
// the very end. Beyond white both curves go on.

fn to_light(written: vec3<f32>) -> vec3<f32> {
    let color = max(written, vec3<f32>(0.0));
    let curve = pow((color + 0.055) / 1.055, vec3<f32>(2.4));
    return select(curve, color / 12.92, color <= vec3<f32>(0.04045));
}

fn to_written(light: vec3<f32>) -> vec3<f32> {
    let bright = max(light, vec3<f32>(0.0));
    let curve = 1.055 * pow(bright, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(curve, 12.92 * bright, bright <= vec3<f32>(0.0031308));
}
