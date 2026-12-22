"""TextMesh Pro fonts: the letters of an atlas picture (`TMP_FontAsset`)."""
import struct


def read_font(raw, family, atlas_size=512, padding=5):
    """The ASCII letters of a font asset. `family` is the first text of its `FaceInfo`."""
    at = raw.find(family.encode(), 60) - 4
    if at < 0:
        raise ValueError(f"No font called {family}")

    def take(form):
        nonlocal at
        values = struct.unpack_from("<" + form, raw, at)
        at += struct.calcsize("<" + form)
        return values if len(values) > 1 else values[0]

    def text():
        nonlocal at
        length = take("I")
        value = raw[at:at + length].decode("utf-8", errors="replace")
        at += (length + 3) & ~3
        return value

    name, style = text(), text()
    point_size = take("i")
    _scale, line_height, ascent, _cap, _mean, _baseline, descent = take("7f")
    at += 9 * 4  # offsets of super- and subscript, underline, strikethrough, tab width

    glyphs = {}
    for _ in range(take("I")):
        index = take("I")
        w, h, bx, by, adv = take("5f")
        rx, ry, rw, rh = take("4i")
        scale = take("f")
        take("i")  # number of the atlas picture
        glyphs[index] = dict(w=w, h=h, bx=bx, by=by, adv=adv, rx=rx, ry=ry, rw=rw, rh=rh, scale=scale)

    chars = {}
    for _ in range(take("I")):
        _kind, letter, index = take("3I")
        scale = take("f")
        if index in glyphs and 32 <= letter < 127:
            chars[str(letter)] = dict(glyphs[index], cscale=scale)

    return dict(
        family=name,
        style=style,
        point_size=point_size,
        line_height=line_height,
        ascent=ascent,
        descent=descent,
        atlas_size=atlas_size,
        padding=padding,
        chars=chars,
    )
