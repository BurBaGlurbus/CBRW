"""TextMesh Pro fonts: the letters of an atlas picture (`TMP_FontAsset`), and an atlas of the
same kind for the letters that the game takes from a font file while it runs."""
import io
import struct

import numpy as np
from PIL import Image, ImageDraw, ImageFont

# Latin with all its accents, Greek, Cyrillic, punctuation, currencies, arrows and symbols.
OTHER_LETTERS = [
    (0xA1, 0x250),
    (0x370, 0x530),
    (0x1E00, 0x1F00),
    (0x2010, 0x2060),
    (0x2070, 0x20C0),
    (0x2100, 0x2200),
    (0x2500, 0x2700),
]
# The letters are drawn this much larger to measure the distances to their edges.
FINER = 4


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


def distances(mask, reach):
    """How far every pixel is away from the nearest one of a mask, up to `reach` pixels."""
    own = np.where(mask, np.float32(0), np.float32(2 * reach))
    in_column = own.copy()
    for step in range(1, reach + 1):
        np.minimum(in_column[step:], own[:-step] + step, out=in_column[step:])
        np.minimum(in_column[:-step], own[step:] + step, out=in_column[:-step])
    own = in_column**2
    square = own.copy()
    for step in range(1, reach + 1):
        np.minimum(square[:, step:], own[:, :-step] + step**2, out=square[:, step:])
        np.minimum(square[:, :-step], own[:, step:] + step**2, out=square[:, :-step])
    return np.sqrt(square)


def draw_font(data, family, point_size=40, atlas_size=2048, padding=5):
    """Letters of a font file in the same form as a font of the game: the table and the atlas,
    whose alpha is 0.5 at the edge of a letter."""
    font = ImageFont.truetype(io.BytesIO(data), point_size * FINER)
    ascent, descent = font.getmetrics()

    def draw(letter):
        """The box around the letter, relative to the pen on the base line, and its pixels."""
        left, top, right, bottom = font.getbbox(letter, anchor="ls")
        left, top = FINER * (left // FINER), FINER * (top // FINER)
        width = -(-(right - left) // FINER) + 2 * padding
        height = -(-(bottom - top) // FINER) + 2 * padding
        picture = Image.new("L", (width * FINER, height * FINER))
        corner = (padding * FINER - left, padding * FINER - top)
        ImageDraw.Draw(picture).text(corner, letter, font=font, fill=255, anchor="ls")
        return left // FINER, top // FINER, np.asarray(picture) >= 128

    missing = draw("\uffff")
    atlas = np.zeros((atlas_size, atlas_size), dtype=np.uint8)
    chars = {}
    x = y = row = 0
    for letter in (chr(code) for first, end in OTHER_LETTERS for code in range(first, end)):
        left, top, mask = draw(letter)
        if mask.shape == missing[2].shape and (mask == missing[2]).all() or not mask.any():
            continue
        reach = padding * FINER
        inside = distances(~mask, reach) - distances(mask, reach)
        middles = inside[FINER // 2 :: FINER, FINER // 2 :: FINER]
        height, width = middles.shape
        if x + width > atlas_size:
            x, y, row = 0, y + row, 0
        if y + height > atlas_size:
            raise ValueError("The atlas is too small")
        value = np.clip(0.5 + middles / (2 * reach), 0.0, 1.0)
        atlas[y : y + height, x : x + width] = np.round(255 * value)
        w, h = width - 2 * padding, height - 2 * padding
        chars[str(ord(letter))] = dict(
            w=w,
            h=h,
            bx=left,
            by=-top,
            adv=font.getlength(letter) / FINER,
            rx=x + padding,
            ry=atlas_size - (y + padding + h),
            rw=w,
            rh=h,
            scale=1.0,
            cscale=1.0,
        )
        x, row = x + width, max(row, height)
    table = dict(
        family=family,
        style="Regular",
        point_size=point_size,
        line_height=(ascent + descent) / FINER,
        ascent=ascent / FINER,
        descent=-descent / FINER,
        atlas_size=atlas_size,
        padding=padding,
        chars=chars,
    )
    pixels = np.full((atlas_size, atlas_size, 4), 255, dtype=np.uint8)
    pixels[..., 3] = atlas
    return table, Image.fromarray(pixels, "RGBA")
