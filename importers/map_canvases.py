"""What stands on canvases in a map and never changes: a few texts, like the sign of the saloon in
level9, and the black fields below both countdowns in level43. `source/map/canvas.rs` shows them.
What scripts write is in `map_signs.py`."""
import re
from collections import Counter

import numpy as np

from map_signs import Canvas, image_style, standing, text_style
from unity_assets import Fields
from unity_fonts import read_font

# The fonts of these texts, and what the program calls them.
FACES = {"Roboto-Black SDF": "black", "Roboto-Bold SDF": "bold"}
# The only tag in them: from here on the letters are so large, compared with those of the text.
SIZE = re.compile(r"<size=(\d+)%>")
# A pointer to nothing.
NOTHING = (0, 0)


def read_canvases(scene, rules):
    """The section `canvases`."""
    return {"fields": fields_of(scene, rules), "texts": texts_of(scene, rules)}


def _stays(rules, gpid):
    """Whether something is there from the start. Only in the dorm a mode switches a field on."""
    return rules.is_shown(gpid) and rules.part_of(gpid) is None


def fields_of(scene, rules):
    """`RawImage`s without a picture, which are fields of one colour. Several of them above each
    other are only in level23, where nobody gets to. Those are left out."""
    canvas = Canvas(scene)
    images = [
        (gpid, *image_style(fields))
        for _, gpid, fields in rules.scripts.of("RawImage")
        if _stays(rules, gpid)
    ]
    neighbours = Counter(scene.parent(gpid) for gpid, _, _ in images)
    found = []
    for gpid, color, texture in images:
        is_plain = texture == NOTHING and color[3] == 1.0
        if not is_plain or neighbours[scene.parent(gpid)] > 1:
            continue
        stands = standing(*canvas.rectangle(scene.place_of(gpid)))
        if stands is not None:  # and is no part of the player's display
            found.append({**stands[0], "color": color})
    return found


def texts_of(scene, rules):
    """The texts that stand alone, each on a canvas of its own and in the middle of it. All others
    belong to displays, whose scripts write them, or are a name, which stays hidden
    (`DisplayNameUI.Awake` `0x15F22A0`)."""
    canvas = Canvas(scene)
    texts = []
    for pid, gpid, _ in rules.scripts.of("TextMeshProUGUI"):
        sheet = scene.parent(gpid)
        if sheet is None or scene.parent(sheet) is not None or not _stays(rules, gpid):
            continue
        matrix, size, pivot = canvas.rectangle(scene.place_of(gpid))
        if standing(matrix, size, pivot) is None:
            continue
        style = text_style(scene.objs[pid].get_raw_data())
        name, line = _font(scene, style)
        # One block below the other. Where there are several, all lines are short enough for the
        # canvas.
        blocks = blocks_of(style.text)
        heights = [line * share * len(lines) for lines, share in blocks]
        top = 0.5 * sum(heights)
        for (lines, share), height in zip(blocks, heights):
            middle = (top - 0.5 * height) / size[1]
            top -= height
            place, unit = standing(matrix, size, pivot - np.array([0.0, middle]))
            words = "\n".join(lines)
            texts.append(
                {
                    **place,
                    "text": words.upper() if style.is_upper else words,
                    "face": FACES[name],
                    "font_size": float(share * style.font_size * unit),
                    "color": style.color,
                }
            )
    return texts


def blocks_of(text):
    """Neighbouring lines whose letters are of one size, and how large those are."""
    blocks, size = [], 1.0
    for line in text.split("\n"):
        if tag := SIZE.match(line):
            line, size = line[tag.end():], 0.01 * int(tag[1])
        if not blocks or blocks[-1][1] != size:
            blocks.append(([], size))
        blocks[-1][0].append(line.rstrip())
    return blocks


def _font(scene, style):
    """The name of the font of a text, and how high one of its lines is, in units of the canvas."""
    _, font = scene.loader.get_obj(scene.key, *style.font)
    raw = font.get_raw_data()
    f = Fields(raw)
    f.pointer(), f.bool(), f.pointer()
    name = f.text()
    letters = read_font(raw, "Roboto")
    return name, style.font_size * letters["line_height"] / letters["point_size"]
