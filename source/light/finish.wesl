// How colours get into the picture. Every shader that draws something in the world computes its
// colour as it is written, like the original, and writes it as it is. So the picture holds written
// colours, and mixes them like that (`m_ActiveColorSpace` is gamma). Only Bevy's last pass turns them
// into light for the screen, when the interface is on them (`source/effect/picture`).

// The curve of sRGB, which the graphics card applies to the finished picture. Beyond white it goes
// on, so that nothing is lost for the bloom.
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

// `written` is what a surface adds to the picture, and the share that it takes away from what is
// behind it: one for everything solid, none for a light that is only added.
fn finish(written: vec4<f32>) -> vec4<f32> {
    return written;
}

// The other way round, for a surface that reads what is behind it from the picture.
fn read_back(picture: vec3<f32>) -> vec3<f32> {
    return picture;
}
