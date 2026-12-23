"""The texts on the walls of a map: round timers, score boards and the signs of the stage."""
from collections import namedtuple

import numpy as np

from unity_assets import MIRROR, Fields, mat_quat, quat_mat, xyz

# Scripts that write on walls, and what each of their texts shows, in the order of the fields.
SIGNS = {
    "GameModeTimer": ["round_time", "freeze_time"],
    "HatScoreboard": ["hat_scores"],
    "KingScoreboard": ["king_scores"],
    "ButtonTimer": ["turn_time", "turn_now", "turn_next", "turn_color"],
    "WaitingCountdown": ["countdown"],
}
# This one is no text but a coloured rectangle in front of the others.
PLAIN = "turn_color"

# `HorizontalAlignmentOptions` and `VerticalAlignmentOptions`: the edge of its rectangle that a
# text keeps to, in shares of the size, seen from the middle.
SIDES = {1: -0.5, 2: 0.0, 4: 0.5}
HEIGHTS = {256: 0.5, 512: 0.0, 1024: -0.5}

# One bit of `FontStyles`.
UPPER_CASE = 16

# What a `TextMeshProUGUI` says and how it looks: the edges that it keeps to, the room between
# letters and between lines in font sizes, the pointer to its font, and whether it only has
# capital letters.
Style = namedtuple("Style", "text color font_size anchor spacing font is_upper")


class Canvas:
    """Follows Unity's layout of `RectTransform`s below a canvas in the world."""

    def __init__(self, scene):
        self.scene = scene
        self.known = {}

    def rectangle(self, transform):
        """Matrix with the pivot as origin, size and pivot of a transform."""
        if transform in self.known:
            return self.known[transform]
        t = self.scene.tree(transform)
        parent = t["m_Father"]["m_PathID"]
        outer, outer_size, outer_pivot = np.eye(4), np.zeros(2), np.zeros(2)
        if parent in self.scene.objs:
            outer, size, pivot = self.rectangle(parent)
            if size is not None:
                outer_size, outer_pivot = size, pivot
        local = np.eye(4)
        local[:3, :3] = quat_mat(t["m_LocalRotation"]) * xyz(t["m_LocalScale"])
        local[:3, 3] = xyz(t["m_LocalPosition"])
        size = pivot = None
        if "m_AnchorMin" in t:
            low, high, at, delta, pivot = (
                np.array([t[key]["x"], t[key]["y"]])
                for key in ("m_AnchorMin", "m_AnchorMax", "m_AnchoredPosition", "m_SizeDelta", "m_Pivot")
            )
            stretch = (high - low) * outer_size
            local[:2, 3] = (low - outer_pivot) * outer_size + stretch * pivot + at
            size = stretch + delta
        self.known[transform] = (outer @ local, size, pivot)
        return self.known[transform]


def text_style(raw):
    """Reads a `TextMeshProUGUI`."""
    f = Fields(raw)
    f.pointer(), f.bool(), f.pointer(), f.text()
    f.pointer(), f.color(), f.bool()
    f.color()  # the room around the area that takes clicks
    f.bool()
    if f.int():
        raise ValueError("a text with listeners")
    text = f.text()
    f.bool()
    font = f.pointer()
    f.pointer(), f.pointers(), f.pointer(), f.pointers()
    f.int()
    color = f.color()
    f.bool(), f.int()
    for _ in range(4):
        f.color()
    f.pointer(), f.pointer(), f.bool(), f.pointer(), f.bool(), f.int()
    f.int()
    font_size = f.float()
    f.float(), f.int(), f.bool(), f.float(), f.float()
    is_upper = bool(f.int() & UPPER_CASE)
    anchor = [SIDES[f.int()], HEIGHTS[f.int()]]
    f.int()
    letters, _words, lines = f.float(), f.float(), f.float()
    return Style(text, color, font_size, anchor, [0.01 * letters, 0.01 * lines], font, is_upper)


def image_style(fields):
    """The colour of a `RawImage`, and the pointer to its texture."""
    fields.pointer()
    color = fields.color()
    # Whether clicks reach it and where, and whether a mask cuts it.
    fields.bool(), fields.color(), fields.bool()
    if fields.int():
        raise ValueError("a picture with listeners")
    return color, fields.pointer()


def standing(matrix, size, pivot):
    """The place of a rectangle in Bevy's axes: x to the right, y up, z towards the reader. In
    addition what one unit of the canvas measures in metres."""
    right, up = matrix[:3, 0], matrix[:3, 1]
    width, height = np.linalg.norm(right), np.linalg.norm(up)
    if width == 0.0 or height == 0.0:
        return None
    center = matrix @ np.array([*((0.5 - pivot) * size), 0.0, 1.0])
    x = MIRROR[:3, :3] @ right / width
    y = MIRROR[:3, :3] @ up / height
    place = {
        "center": (MIRROR @ center)[:3].tolist(),
        "rotation": mat_quat(np.stack([x, y, np.cross(x, y)], axis=1)),
        "size": [float(size[0] * width), float(size[1] * height)],
    }
    return place, height


def _front(rotation):
    x, y, z, w = rotation
    return np.array([2.0 * (x * z + w * y), 2.0 * (y * z - w * x), 1.0 - 2.0 * (x * x + y * y)])


def towards_reader(rotation, text):
    """The rotation of a coloured field, turned round if it looks away from who reads the text. In
    the original that does not matter, because a field on a canvas shows on both sides."""
    if _front(rotation) @ _front(text) >= 0.0:
        return rotation
    x, y, z, w = rotation
    return [-z, w, x, -y]


def signs_of(scene, scripts, is_shown, part_of):
    """Every text as a rectangle in Bevy's axes: x to the right, y up, z towards the reader."""
    canvas = Canvas(scene)
    signs = []
    for script, kinds in SIGNS.items():
        for _, gpid, fields in scripts.of(script):
            if not is_shown(gpid):
                continue
            pointers = [fields.pointer()[1] for _ in kinds]
            text_rotation = None
            for kind, text in zip(kinds, pointers):
                if text not in scene.objs:
                    continue
                owner = scripts.owner(text)
                stands = standing(*canvas.rectangle(scene.place_of(owner)))
                if stands is None:  # the same script in the display of the player
                    continue
                place, height = stands
                if kind != PLAIN:
                    text_rotation = place["rotation"]
                elif text_rotation is not None:
                    place["rotation"] = towards_reader(place["rotation"], text_rotation)
                raw = scene.objs[text].get_raw_data()
                nothing = Style("", [0.0] * 4, 0.0, [0.0] * 2, [0.0] * 2, None, False)
                style = nothing if kind == PLAIN else text_style(raw)
                signs.append(
                    {
                        "kind": kind,
                        **place,
                        "font_size": float(style.font_size * height),
                        "anchor": style.anchor,
                        "spacing": style.spacing,
                        "color": style.color,
                        "text": style.text,
                        "part": part_of(gpid),
                    }
                )
    return signs
