// Holes in the shadow of whatever lets light through.
//
// The original lets each group of four by four pixels of a shadow map have so many of them as the
// opacity says, and the soft edges of the shadow blur them. The engine draws the pattern when it
// starts (`UnityPlayer.dll` `0x6AD280`). It has 16 steps. In the lower half these numbers say which
// pixels come first, and the upper half is the same with solid and open pixels in the place of each
// other. The nines are never solid in the lower one.
fn is_open(opacity: f32, pixel: vec2<f32>) -> bool {
    var order = array<u32, 16>(
        0u, 9u, 3u, 9u,
        9u, 4u, 9u, 7u,
        2u, 9u, 1u, 9u,
        9u, 6u, 9u, 5u,
    );
    let step = u32(saturate(opacity) * 15.0);
    let at = vec2<u32>(pixel) % 4u;
    let number = order[at.y * 4u + at.x];
    if (step < 8u) {
        return number >= step;
    }
    return number < 15u - step;
}
