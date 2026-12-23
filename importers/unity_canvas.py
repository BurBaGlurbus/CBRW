"""Where everything stands in a window of the game. Reads the canvases of a scene or the prefabs of
an asset file and lays them out as Unity does, so that our windows can be compared with numbers
instead of by eye. Writes a list and a picture of it.

    uv run --with UnityPy==1.25.4 --with numpy --with pillow importers/unity_canvas.py \\
        <data> <bank> <object> <file without ending> [--screen 1920x1080] [--on NAME] [--off NAME]
        [--text NAME=WORDS] [--fill NAME=BANK:PREFAB*COUNT]

An object that several others share its name with can also be given by its path id. A window that
is switched off in the scene is shown all the same; parts of it that are off are in the list, but
not in the picture. `--text` puts other words into a text, and `--fill` some copies of a prefab
into an object, as the game does while it runs."""
import argparse
import json
import math
import sys
from dataclasses import dataclass, field
from functools import cache
from pathlib import Path

import numpy as np
from PIL import Image

from unity_assets import BankLoader, Fields, Scene
from unity_fonts import read_font

REFERENCE = (1920.0, 1080.0)
# As long as a layout still moves, Unity does it again in the next frame.
PASSES = 12
# `LayoutElement.layoutPriority`, unless a scene says something else.
PRIORITY = 1
LEFT, CENTER, RIGHT = 1, 2, 4
TOP, MIDDLE, BOTTOM, BASE_LINE, GEOMETRY, CAP_LINE = 256, 512, 1024, 2048, 4096, 8192
BOLD, ITALIC, UNDERLINE, LOWER, UPPER = 1, 2, 4, 8, 16
# How an `Image` fills its place if it does not simply stretch its sprite.
STRETCHED = {1: "in nine parts", 2: "with copies"}
# A letter that a font has no picture of. The game takes it from another font.
UNKNOWN = dict(w=0, h=0, bx=0, by=0, rx=0, ry=0, rw=0, rh=0, scale=1.0, cscale=1.0)
FAMILIES = ("Roboto", "Atkinson Hyperlegible", "Share Tech Mono", "Liberation Sans")


def read_calls(fields):
    """The methods that an event calls."""
    found = []
    for _ in range(fields.int()):
        fields.pointer()
        fields.text()
        method = fields.text()
        fields.int()
        fields.pointer()
        fields.text()
        fields.int()
        fields.float()
        fields.text()
        fields.bool()
        fields.int()
        found.append(method)
    return found


def read_graphic(fields):
    fields.pointer()  # material
    color = fields.color()
    fields.bool()  # catches the mouse
    fields.skip(4)
    fields.bool()  # can be masked
    read_calls(fields)
    return color


def read_picture(fields):
    return dict(color=read_graphic(fields), picture=fields.pointer(), part=fields.color())


def read_image(fields):
    found = dict(color=read_graphic(fields), sprite=fields.pointer(), kind=fields.int())
    fields.bool()  # keeps its shape
    fields.bool()  # has a middle
    return found | dict(fill=(fields.int(), fields.float()))


def read_text(fields):
    found = dict(color=read_graphic(fields), text=fields.text())
    fields.bool()  # from right to left
    found |= dict(font=fields.pointer(), material=fields.pointer())
    fields.pointers()
    fields.pointer()
    fields.pointers()
    fields.skip(1)
    found["color"] = fields.color()
    fields.bool()
    fields.skip(1 + 16)  # gradients
    fields.pointer()
    fields.pointer()
    fields.bool()
    fields.pointer()
    fields.skip(1)
    fields.bool()
    fields.skip(1)
    size, _, _ = fields.float(), fields.float(), fields.int()
    found |= dict(size=size, fits=fields.bool(), smallest=fields.float(), largest=fields.float())
    found |= dict(style=fields.int(), side=fields.int(), height=fields.int())
    fields.int()
    names = ("letter_gap", "word_gap", "line_gap", "line_gap_least", "paragraph_gap", "narrower")
    found |= {name: fields.float() for name in names}
    found["wraps"] = fields.bool()
    fields.float()
    found["overflow"] = fields.int()
    fields.pointer()
    fields.pointer()
    for _ in range(7):
        fields.bool()
    fields.skip(3)
    fields.int()
    for _ in range(3):
        fields.bool()
    fields.int()
    found["margin"] = fields.color()
    fields.skip(2 + 1 + 3 + 4)
    return found


def read_group(fields):
    """`HorizontalLayoutGroup` and `VerticalLayoutGroup`."""
    found = dict(padding=[fields.int() for _ in range(4)], align=fields.int(), gap=fields.float())
    for name in ("spreads", "controls", "scales"):
        found[name] = (fields.bool(), fields.bool())
    return found | dict(reverse=fields.bool())


def read_grid(fields):
    found = dict(padding=[fields.int() for _ in range(4)], align=fields.int())
    found |= dict(corner=fields.int(), first=fields.int())
    found |= dict(cell=(fields.float(), fields.float()), gap=(fields.float(), fields.float()))
    return found | dict(constraint=fields.int(), count=fields.int())


def read_element(fields):
    found = dict(ignored=fields.bool())
    for name in ("least", "wanted", "spare"):
        found[name] = (fields.float(), fields.float())
    return found | dict(priority=fields.int())


def read_scaler(fields):
    found = dict(mode=fields.int(), pixels=fields.float(), scale=fields.float())
    return found | dict(size=(fields.float(), fields.float()), match=fields.int(), height=fields.float())


def read_selectable(fields):
    """What buttons, sliders, bars and boxes have in common. Whoever can be reached with the
    arrow keys stays `selected` after a click."""
    found = dict(reached=fields.int() != 0)
    fields.bool()
    [fields.pointer() for _ in range(4)]
    found |= dict(transition=fields.int())
    for name in ("normal", "hovered", "pressed", "selected", "disabled"):
        found[name] = fields.color()
    found |= dict(strength=fields.float(), fade=fields.float())
    [fields.pointer() for _ in range(4)]
    [fields.text() for _ in range(5)]
    return found | dict(usable=fields.bool(), target=fields.pointer()[1])


def read_button(fields):
    return read_selectable(fields) | dict(calls=read_calls(fields))


def read_slider(fields):
    found = read_selectable(fields) | dict(fill=fields.pointer()[1], handle=fields.pointer()[1])
    found |= dict(way=fields.int(), low=fields.float(), high=fields.float(), whole=fields.bool())
    return found | dict(value=fields.float())


def read_bar(fields):
    found = read_selectable(fields) | dict(handle=fields.pointer()[1], way=fields.int())
    return found | dict(value=fields.float(), length=fields.float())


def read_scroll(fields):
    found = dict(content=fields.pointer()[1], across=fields.bool(), down=fields.bool())
    found |= dict(movement=fields.int(), elastic=fields.float(), slides=fields.bool())
    found |= dict(slows=fields.float(), speed=fields.float(), view=fields.pointer()[1])
    found |= dict(bars=(fields.pointer()[1], fields.pointer()[1]))
    return found | dict(shows=(fields.int(), fields.int()), gap=(fields.float(), fields.float()))


READERS = {
    "RawImage": read_picture,
    "Image": read_image,
    "TextMeshProUGUI": read_text,
    "HorizontalLayoutGroup": read_group,
    "VerticalLayoutGroup": read_group,
    "GridLayoutGroup": read_grid,
    "LayoutElement": read_element,
    "ContentSizeFitter": lambda fields: dict(fit=(fields.int(), fields.int())),
    "AspectRatioFitter": lambda fields: dict(mode=fields.int(), ratio=fields.float()),
    "CanvasScaler": read_scaler,
    "Button": read_button,
    "Toggle": read_selectable,
    "TMP_Dropdown": read_selectable,
    "TMP_InputField": read_selectable,
    "Slider": read_slider,
    "Scrollbar": read_bar,
    "ScrollRect": read_scroll,
    "Mask": lambda fields: dict(shows=fields.bool()),
    "RectMask2D": lambda fields: dict(padding=fields.color()),
}
# Scripts whose fields all are read, to notice another order in another version.
WHOLE = {"RawImage", "TextMeshProUGUI", "HorizontalLayoutGroup", "VerticalLayoutGroup"}
WHOLE |= {"GridLayoutGroup", "LayoutElement", "ContentSizeFitter"}


class Font:
    """The letters of a `TMP_FontAsset` and their atlas."""

    def __init__(self, raw, name, atlas):
        self.name, self.atlas = name, atlas
        for family in FAMILIES:
            if family.encode() in raw[60:]:
                table = read_font(raw, family, atlas.width)
                break
        else:
            raise ValueError(f"Unknown font {name}")
        self.point = table["point_size"]
        self.line, self.ascent, self.descent = (
            table[key] / self.point for key in ("line_height", "ascent", "descent")
        )
        self.letters = {int(code): letter for code, letter in table["chars"].items()}
        at = raw.find(table["family"].encode(), 60)
        at = raw.find(table["style"].encode(), at) + (len(table["style"]) + 3 & ~3)
        self.cap = float(np.frombuffer(raw, "<f4", 5, at + 4)[3]) / self.point

    def letter(self, code):
        """A letter, or room for one that the font lacks (`UNKNOWN`)."""
        return self.letters.get(code) or dict(UNKNOWN, adv=0.6 * self.point)


@dataclass
class Box:
    """A `RectTransform` with its scripts. Places count from the lower left corner, upwards."""

    pid: int
    # The window with the file that it comes from.
    home: "Window"
    name: str
    is_on: bool
    parent: "Box"
    low: np.ndarray
    high: np.ndarray
    place: np.ndarray
    extra: np.ndarray
    pivot: np.ndarray
    scale: np.ndarray
    turn: float
    parts: dict = field(default_factory=dict)
    others: list = field(default_factory=list)
    alpha: float = 1.0
    children: list = field(default_factory=list)
    # Least, wanted and spare size on both axes, as the group on this object reports them.
    own: dict = field(default_factory=dict)
    screen: np.ndarray = None

    @property
    def size(self):
        if self.screen is not None:
            return self.screen
        return self.parent.size * (self.high - self.low) + self.extra

    def corner(self):
        """Its lower left corner within its parent, before its scale."""
        room = self.parent.size
        middle = room * (self.low + (self.high - self.low) * self.pivot) + self.place
        return middle - self.pivot * self.size * self.scale

    def path(self):
        return (self.parent.path() + "/" if self.parent else "") + self.name

    def resize(self, axis, size):
        """`RectTransform.SetSizeWithCurrentAnchors`."""
        room = self.parent.size[axis] if self.parent else 0.0
        self.extra[axis] = size - room * (self.high[axis] - self.low[axis])

    def inset(self, axis, distance, size, scale=1.0):
        """Puts it at a distance from the left or the upper edge, as groups do. `scale` is that
        of the object if the group heeds it."""
        self.low[:] = self.high[:] = (0.0, 1.0)
        self.extra[axis] = size
        scaled = size * scale
        if axis == 0:
            self.place[axis] = distance + scaled * self.pivot[axis]
        else:
            self.place[axis] = -distance - scaled * (1.0 - self.pivot[axis])

    def group(self):
        for name in ("HorizontalLayoutGroup", "VerticalLayoutGroup", "GridLayoutGroup"):
            if name in self.parts:
                return name, self.parts[name]
        return None, None

    def in_group(self):
        """The children that a group lays out."""
        ignored = lambda box: box.parts.get("LayoutElement", {}).get("ignored", False)
        return [box for box in self.children if box.is_on and not ignored(box)]


class Letters:
    """Lays out the letters of a text."""

    def __init__(self, part, font):
        self.part, self.font = part, font
        text = plain(part["text"])
        if part["style"] & UPPER:
            text = text.upper()
        elif part["style"] & LOWER:
            text = text.lower()
        self.text = text

    def advances(self, size):
        gap = self.part["letter_gap"] * 0.01 * size
        if self.part["style"] & BOLD:
            gap += 0.07 * size
        step = []
        for sign in self.text:
            letter = self.font.letter(ord(sign)) if sign != "\n" else None
            wide = letter["adv"] * letter["scale"] * letter["cscale"] if letter else 0.0
            step.append(wide * size / self.font.point + (gap if letter else 0.0))
        return step

    def lines(self, size, width):
        """First and last letter of every line and how wide it is."""
        steps, found = self.advances(size), []
        start, pen, space = 0, 0.0, None
        index = 0
        while index < len(self.text):
            sign = self.text[index]
            if sign == "\n":
                found.append((start, index))
                start, pen, space = index + 1, 0.0, None
            else:
                if sign == " ":
                    space = index
                elif width is not None and pen + steps[index] > width + 1e-3 and index > start:
                    end = index if space is None else space
                    found.append((start, end))
                    start = index if space is None else space + 1
                    index, pen, space = start, 0.0, None
                    continue
                pen += steps[index]
            index += 1
        # A line feed at the end of a text begins no line, because the loop over the letters in
        # `GenerateTextMesh 0x6A3C10` ends with it.
        if start < len(self.text) or not found:
            found.append((start, len(self.text)))
        length = lambda a, b: sum(steps[a : a + len(self.text[a:b].rstrip(" "))])
        return [(a, b, length(a, b)) for a, b in found], steps

    def height(self, size, lines):
        font = self.font
        step = font.line * size + self.part["line_gap"] * 0.01 * size
        return (font.ascent - font.descent) * size + step * (lines - 1), step

    def longest_word(self, size):
        return max((sum(self.advances_of(word, size)) for word in self.text.split()), default=0.0)

    def advances_of(self, word, size):
        part = dict(self.part, text=word)
        return Letters(part, self.font).advances(size)

    def fits(self, size, room):
        wraps = self.part["wraps"]
        lines, _ = self.lines(size, room[0] if wraps else None)
        height, _ = self.height(size, len(lines))
        if height > room[1] + 1e-4:
            return False
        if wraps:
            return self.longest_word(size) <= room[0] + 1e-3
        return max(length for _, _, length in lines) <= room[0] + 1e-3

    def fitted(self, room):
        """`enableAutoSizing`: the largest of its sizes with which it fits."""
        part = self.part
        if not part["fits"]:
            return part["size"]
        low, high = round(part["smallest"] * 20), round(part["largest"] * 20)
        while low < high:
            middle = (low + high + 1) // 2
            low, high = (middle, high) if self.fits(middle / 20, room) else (low, middle - 1)
        return low / 20

    def room(self, size):
        left, top, right, bottom = self.part["margin"]
        return np.array([size[0] - left - right, size[1] - top - bottom])

    def wanted(self, axis, size):
        """`preferredWidth` and `preferredHeight`."""
        part = self.part
        letters = part["largest"] if part["fits"] else part["size"]
        margin = [max(value, 0.0) for value in part["margin"]]
        if axis == 0:
            lines, _ = self.lines(letters, None)
            return round_up(max(length for _, _, length in lines) + margin[0] + margin[2])
        room = self.room(size)
        lines, _ = self.lines(letters, room[0] if part["wraps"] else None)
        if not self.text:
            return 0.0
        return round_up(self.height(letters, len(lines))[0] + margin[1] + margin[3])


def round_up(value):
    return int(value * 100 + 1) / 100


def plain(text):
    """Without the signs for colours and other letters."""
    found, inside = [], False
    for index, sign in enumerate(text):
        if sign == "<" and ">" in text[index:]:
            inside = True
        elif sign == ">" and inside:
            inside = False
        elif not inside:
            found.append(sign)
    return "".join(found).replace("\r", "").replace("\t", " ")


class Window:
    """An object with everything below it, on a canvas of its own."""

    def __init__(self, loader, bank, screen, on=(), off=(), words=None, fillings=()):
        self.loader, self.fillings = loader, fillings
        self.scene = Scene(loader, loader.load_file(loader.source / bank))
        self.screen, self.on, self.off = np.array(screen, float), on, off
        self.words = words or {}
        self.boxes = {}
        # The files of the prefabs in it.
        self.guests = []

    @cache
    def class_of(self, bank, path_id):
        file = self.loader.external(self.scene.key, bank) if bank else None
        if file is None or file.name != "globalgamemanagers.assets":
            return None
        key = self.loader.load_file(file)
        return self.loader.objects(key)[path_id].read_typetree()["m_ClassName"]

    def read_parts(self, box):
        for kind, pid in self.scene.parts_of(box.pid):
            if kind == "CanvasGroup":
                box.alpha = self.scene.tree(pid)["m_Alpha"]
            if kind == "Canvas":
                box.parts["Canvas"] = self.scene.tree(pid)
            if kind != "MonoBehaviour":
                continue
            fields = Fields(self.scene.objs[pid].get_raw_data())
            fields.pointer()
            is_on = fields.bool()
            name = self.class_of(*fields.pointer())
            fields.text()
            if name not in READERS:
                box.others.append((name, pid, is_on))
                continue
            if not is_on:
                box.others.append((name, pid, is_on))
                continue
            part = READERS[name](fields) | dict(pid=pid)
            if name in WHOLE and fields.at != len(fields.raw):
                raise ValueError(f"{name} {pid}: {len(fields.raw) - fields.at} bytes are left")
            box.parts[name] = part
            if name == "TextMeshProUGUI":
                own = self.words.get(str(box.pid), self.words.get(box.name))
                part["text"] = part["text"] if own is None else own
                part["letters"] = Letters(part, self.font(part["font"], part["material"]))

    @cache
    def font_at(self, bank, path_id):
        key, asset = self.loader.get_obj(self.scene.key, bank, path_id)
        raw = asset.get_raw_data()
        return key, raw, asset.peek_name()

    @cache
    def material_at(self, bank, path_id):
        key, material = self.loader.get_obj(self.scene.key, bank, path_id)
        tree = material.read_typetree()
        saved = tree["m_SavedProperties"]
        pointer = dict(saved["m_TexEnvs"])["_MainTex"]["m_Texture"]
        _, atlas = self.loader.get_obj(key, pointer["m_FileID"], pointer["m_PathID"])
        return material.peek_name(), atlas.read().image.convert("RGBA").getchannel("A")

    @cache
    def font(self, font, material):
        _, raw, name = self.font_at(*font)
        return Font(raw, name, self.material_at(*material)[1])

    @cache
    def frame(self, pointer):
        """The part of its rectangle that an `Image` fills, from the upper left corner, as shares.
        Unity keeps the empty edges of a sprite free (`GetPadding`), and draws the whole picture
        into the rest (`GetOuterUV`), so that the picture gets smaller by them. Seen in the
        recording, where the face of the dorm's HUD is 494.85 / 512 as high as its rectangle."""
        _, sprite = self.loader.get_obj(self.scene.key, *pointer)
        if sprite is None or sprite.type.name != "Sprite":
            return 0.0, 0.0, 1.0, 1.0
        tree = sprite.read_typetree()
        full, part = tree["m_Rect"], tree["m_RD"]["textureRect"]
        offset = tree["m_RD"]["textureRectOffset"]
        left, low = offset["x"] / full["width"], offset["y"] / full["height"]
        right, high = left + part["width"] / full["width"], low + part["height"] / full["height"]
        return left, 1.0 - high, right, 1.0 - low

    def texture_name(self, pointer):
        _, texture = self.loader.get_obj(self.scene.key, *pointer)
        return None if texture is None else texture.peek_name()

    def read(self, gpid, parent=None):
        scene = self.scene
        place, tree = scene.tree(scene.place_of(gpid)), scene.tree(gpid)
        pair = lambda key: np.array([place[key]["x"], place[key]["y"]], float)
        if "m_AnchorMin" not in place:
            return None
        turn = place["m_LocalRotation"]
        name = tree["m_Name"]
        is_on = bool(tree["m_IsActive"])
        is_on = name in self.on or str(gpid) in self.on or is_on
        is_on = is_on and name not in self.off and str(gpid) not in self.off
        box = Box(
            gpid,
            self,
            name,
            is_on,
            parent,
            pair("m_AnchorMin"),
            pair("m_AnchorMax"),
            pair("m_AnchoredPosition"),
            pair("m_SizeDelta"),
            pair("m_Pivot"),
            pair("m_LocalScale"),
            math.degrees(2 * math.atan2(turn["z"], turn["w"])),
        )
        self.boxes[gpid] = box
        self.read_parts(box)
        for child in place["m_Children"]:
            child = self.read(scene.owner(child["m_PathID"]), box)
            if child is not None:
                box.children.append(child)
        return box

    def open(self, name):
        """The object with a name or number, at its place on its canvas."""
        scene = self.scene
        if name.isdigit():
            target = int(name)
        else:
            found = [pid for pid in scene.all("GameObject") if scene.tree(pid)["m_Name"] == name]
            if len(found) != 1:
                raise SystemExit(f"{len(found)} objects are called {name}: {found}")
            target = found[0]
        chain = [target]
        while (above := scene.parent(chain[-1])) is not None:
            if "m_AnchorMin" not in scene.tree(scene.place_of(above)):
                break
            chain.append(above)
        self.on = {*self.on, *map(str, chain)}
        root = self.read(chain[-1])
        scaler = root.parts.get("CanvasScaler")
        self.scale = canvas_scale(self.screen, scaler)
        if "Canvas" in root.parts:
            root.screen = self.screen / self.scale
            root.scale = np.ones(2)
        else:
            # A prefab hangs below an object of the size of the screen.
            zeros = (np.zeros(2) for _ in range(5))
            canvas = Box(0, self, "", True, None, *zeros, np.ones(2), 0.0)
            canvas.screen = self.screen / self.scale
            canvas.children, root.parent = [root], canvas
            root = canvas
        self.root = root
        for host, bank, prefab, count in self.fillings:
            self.fill(host, bank, prefab, count)
        self.lay_out(root)
        return self.boxes[target]

    def fill(self, host, bank, prefab, count):
        """Puts copies of a prefab into an object."""
        hosts = [box for box in self.boxes.values() if host in (str(box.pid), box.name)]
        guest = Window(self.loader, bank, self.screen, self.on, self.off, self.words)
        self.guests.append(guest)
        for _ in range(count):
            copy = guest.read(int(prefab), hosts[0])
            copy.is_on = True
            hosts[0].children.append(copy)

    # What follows does what `LayoutRebuilder` and the groups of Unity's interface do.

    def lay_out(self, root):
        boxes = [box for window in (self, *self.guests) for box in window.boxes.values()]
        for _ in range(PASSES):
            before = [np.concatenate([box.size, box.place]) for box in boxes]
            for axis in (0, 1):
                self.measure(root, axis)
                self.arrange(root, axis)
            after = [np.concatenate([box.size, box.place]) for box in boxes]
            if np.allclose(before, after, atol=1e-4):
                return
        print("The layout did not come to rest", file=sys.stderr)

    def measure(self, box, axis):
        """What every group needs, from the innermost to the outermost."""
        for child in box.children:
            self.measure(child, axis)
        name, group = box.group()
        if name is None:
            return
        padding = sum(group["padding"][2 * axis : 2 * axis + 2])
        if name == "GridLayoutGroup":
            box.own[axis] = grid_needs(box, group, axis, padding)
            return
        least = wanted = padding
        spare = 0.0
        along = (name == "HorizontalLayoutGroup") == (axis == 0)
        children = box.in_group()
        for child in children:
            sizes = self.child_sizes(child, group, axis)
            if along:
                least += sizes[0] + group["gap"]
                wanted += sizes[1] + group["gap"]
                spare += sizes[2]
            else:
                least = max(least, sizes[0] + padding)
                wanted = max(wanted, sizes[1] + padding)
                spare = max(spare, sizes[2])
        if along and children:
            least -= group["gap"]
            wanted -= group["gap"]
        box.own[axis] = (least, max(least, wanted), spare)

    def child_sizes(self, child, group, axis):
        if group["controls"][axis]:
            least = self.needs(child, axis, 0)
            sizes = least, max(least, self.needs(child, axis, 1)), self.needs(child, axis, 2)
        else:
            sizes = child.extra[axis], child.extra[axis], 0.0
        if group["scales"][axis]:
            sizes = tuple(size * child.scale[axis] for size in sizes[:2]) + sizes[2:]
        if group["spreads"][axis]:
            sizes = (*sizes[:2], max(sizes[2], 1.0))
        return sizes

    def needs(self, box, axis, which):
        """`LayoutUtility.GetLayoutProperty`: the largest value of the highest priority. `which`
        is the least, the wanted or the spare size."""
        values = []
        element = box.parts.get("LayoutElement")
        if element:
            value = element[("least", "wanted", "spare")[which]][axis]
            values.append((element["priority"], value))
        if axis in box.own:
            values.append((0, box.own[axis][which]))
        text = box.parts.get("TextMeshProUGUI")
        if text:
            value = text["letters"].wanted(axis, box.size) if which == 1 else -1.0
            values.append((0, value))
        if "Image" in box.parts and which == 1:
            values.append((0, box.home.sprite_size(box.parts["Image"]["sprite"])[axis]))
        values = [value for value in values if value[1] >= 0.0]
        if not values:
            return 0.0
        first = max(priority for priority, _ in values)
        return max(value for priority, value in values if priority == first)

    @cache
    def sprite_size(self, pointer):
        _, sprite = self.loader.get_obj(self.scene.key, *pointer)
        if sprite is None or sprite.type.name != "Sprite":
            return 0.0, 0.0
        tree = sprite.read_typetree()
        share = 100.0 / tree["m_PixelsToUnits"]
        return tree["m_Rect"]["width"] * share, tree["m_Rect"]["height"] * share

    def arrange(self, box, axis):
        """Sizes and places, from the outermost to the innermost."""
        fitter = box.parts.get("ContentSizeFitter")
        if fitter and fitter["fit"][axis]:
            least = self.needs(box, axis, 0)
            wanted = max(least, self.needs(box, axis, 1))
            box.resize(axis, least if fitter["fit"][axis] == 1 else wanted)
        shape = box.parts.get("AspectRatioFitter")
        if shape:
            keep_shape(box, shape)
        name, group = box.group()
        if name == "GridLayoutGroup":
            arrange_grid(box, group, axis)
        elif name is not None:
            self.arrange_group(box, group, axis, name == "HorizontalLayoutGroup")
        if (slider := box.parts.get("Slider")) and axis == 1:
            box.home.place_handle(slider)
        if (bar := box.parts.get("Scrollbar")) and axis == 1:
            box.home.place_bar(bar)
        for child in box.children:
            self.arrange(child, axis)

    def arrange_group(self, box, group, axis, lies):
        size, controls = box.size[axis], group["controls"][axis]
        before, after = group["padding"][2 * axis : 2 * axis + 2]
        side = align_of(group["align"], axis)
        start = lambda needed: before + (size - needed - before - after) * side
        if lies != (axis == 0):
            for child in box.in_group():
                least, wanted, spare = self.child_sizes(child, group, axis)
                inner = size - before - after
                needed = min(max(inner, least), size if spare > 0 else wanted)
                scale = child.scale[axis] if group["scales"][axis] else 1.0
                own = needed if controls else child.extra[axis]
                child.inset(axis, start(needed * scale) + (needed - own) * side, own, scale)
            return
        least_all, wanted_all, spare_all = box.own[axis]
        place, more = float(before), 0.0
        left = size - wanted_all
        if left > 0:
            if spare_all == 0:
                place = start(wanted_all - before - after)
            else:
                more = left / spare_all
        share = 0.0
        if least_all != wanted_all:
            share = min(max((size - least_all) / (wanted_all - least_all), 0.0), 1.0)
        children = box.in_group()
        for child in reversed(children) if group["reverse"] else children:
            least, wanted, spare = self.child_sizes(child, group, axis)
            needed = least + (wanted - least) * share + spare * more
            scale = child.scale[axis] if group["scales"][axis] else 1.0
            own = needed if controls else child.extra[axis]
            child.inset(axis, place + (needed - own) * side, own, scale)
            place += needed * scale + group["gap"]

    def place_handle(self, slider):
        """`Slider.UpdateVisuals`: the coloured part and the handle follow the value."""
        room = slider["high"] - slider["low"]
        share = min(max((slider["value"] - slider["low"]) / room, 0.0), 1.0) if room else 0.0
        fill, handle = (self.box_at(slider[key]) for key in ("fill", "handle"))
        if fill:
            follow(fill, slider["way"], 0.0, share)
        if handle:
            follow(handle, slider["way"], share, share)

    def place_bar(self, bar):
        """`Scrollbar.UpdateVisuals`."""
        handle = self.box_at(bar["handle"])
        if handle:
            start = bar["value"] * (1.0 - bar["length"])
            follow(handle, bar["way"], start, start + bar["length"])

    def box_at(self, place):
        return self.boxes.get(self.scene.owner(place)) if place in self.scene.objs else None


def follow(box, way, start, end):
    """Covers a part of the bar around it. Bars run to the right, left, up or down."""
    axis, is_backward = way // 2, way % 2 == 1
    box.low[:], box.high[:] = 0.0, 1.0
    box.low[axis], box.high[axis] = (1.0 - end, 1.0 - start) if is_backward else (start, end)


def canvas_scale(screen, scaler):
    """`CanvasScaler`: pixels of the screen for each unit."""
    if scaler is None:
        return screen[1] / REFERENCE[1]
    if scaler["mode"] == 0:
        return scaler["scale"]
    shares = screen / np.array(scaler["size"])
    if scaler["match"] == 0:
        return float(np.exp(np.log(shares) @ np.array([1 - scaler["height"], scaler["height"]])))
    return float(shares.min() if scaler["match"] == 1 else shares.max())


def align_of(align, axis):
    """0 for left or top, 1 for right or bottom."""
    return (align % 3 if axis == 0 else align // 3) / 2


def grid_needs(box, group, axis, padding):
    """`GridLayoutGroup.CalculateLayoutInputHorizontal` and `…Vertical`."""
    count = len(box.in_group())
    cell, gap = group["cell"], group["gap"]
    size = lambda cells, axis: padding + (cell[axis] + gap[axis]) * cells - gap[axis]
    if axis == 0:
        if group["constraint"] == 1:
            least = wanted = group["count"]
        elif group["constraint"] == 2:
            least = wanted = math.ceil(count / group["count"] - 0.001)
        else:
            least, wanted = 1, math.ceil(math.sqrt(count))
        return size(least, 0), size(wanted, 0), -1.0
    if group["constraint"] == 1:
        rows = math.ceil(count / group["count"] - 0.001)
    elif group["constraint"] == 2:
        rows = group["count"]
    else:
        inner = box.size[0] - sum(group["padding"][:2]) + gap[0] + 0.001
        rows = math.ceil(count / max(1, math.floor(inner / (cell[0] + gap[0]))))
    return size(rows, 1), size(rows, 1), -1.0


def arrange_grid(box, group, axis):
    """`GridLayoutGroup.SetCellsAlongAxis`."""
    children, cell, gap = box.in_group(), group["cell"], group["gap"]
    if axis == 0:
        for child in children:
            child.low[:] = child.high[:] = (0.0, 1.0)
            child.extra[:] = cell
        return
    left, right, top, bottom = group["padding"]
    inner = box.size - (left + right, top + bottom)
    counts = [
        max(1, math.floor((inner[i] + gap[i] + 0.001) / (cell[i] + gap[i]))) for i in range(2)
    ]
    total = len(children)
    if group["constraint"] == 1:
        counts = [group["count"], math.ceil(total / group["count"] - 0.001)]
    elif group["constraint"] == 2:
        counts = [math.ceil(total / group["count"] - 0.001), group["count"]]
    per_line = counts[0] if group["first"] == 0 else counts[1]
    if group["first"] == 0:
        used = [min(max(counts[0], 1), total), min(max(counts[1], 1), math.ceil(total / per_line))]
    else:
        used = [min(max(counts[0], 1), math.ceil(total / per_line)), min(max(counts[1], 1), total)]
    needed = [used[i] * cell[i] + (used[i] - 1) * gap[i] for i in range(2)]
    start = [
        (left, top)[i] + (inner[i] - needed[i]) * align_of(group["align"], i) for i in range(2)
    ]
    for number, child in enumerate(children):
        place = [number % per_line, number // per_line]
        if group["first"] == 1:
            place.reverse()
        if group["corner"] % 2 == 1:
            place[0] = used[0] - 1 - place[0]
        if group["corner"] // 2 == 1:
            place[1] = used[1] - 1 - place[1]
        for i in range(2):
            child.inset(i, start[i] + (cell[i] + gap[i]) * place[i], cell[i])


def keep_shape(box, shape):
    """`AspectRatioFitter`."""
    mode, ratio = shape["mode"], shape["ratio"]
    if mode == 1:
        box.resize(1, box.size[0] / ratio)
    elif mode == 2:
        box.resize(0, box.size[1] * ratio)
    elif mode in (3, 4):
        box.low[:], box.high[:], box.place[:], box.extra[:] = 0.0, 1.0, 0.0, 0.0
        room = box.parent.size
        if (room[1] * ratio < room[0]) != (mode == 3):
            box.resize(1, room[0] / ratio)
        else:
            box.resize(0, room[1] * ratio)


@dataclass
class Drawn:
    """Something on the screen: its place in units from the upper left corner."""

    box: Box
    corner: np.ndarray
    size: np.ndarray
    scale: np.ndarray
    turn: float
    alpha: float
    shows: bool
    clip: tuple

    @property
    def quarters(self):
        """How many quarters of a circle it is turned, against the clock."""
        return round(self.turn / 90) % 4

    @property
    def rect(self):
        size = np.abs(self.size * self.scale)
        return [*self.corner, *(size[::-1] if self.quarters % 2 else size)]


def turned(turn):
    """Clean numbers for quarters of a circle, which is all that windows have."""
    if abs(turn / 90 - round(turn / 90)) < 1e-3:
        return np.round(turned_matrix(turn))
    return turned_matrix(turn)


def turned_matrix(turn):
    sine, cosine = math.sin(math.radians(turn)), math.cos(math.radians(turn))
    return np.array([[cosine, -sine], [sine, cosine]])


def walk(window, box, above=None, alpha=1.0, shows=True, clip=None):
    """Everything below an object with its place on the screen. `above` is the lower left corner
    of the object around it, with its scale and its turn."""
    if above is None:
        corner, scale, turn = np.zeros(2), np.ones(2), 0.0
    else:
        corner, scale, turn = above
        pivot = box.pivot * box.size * box.scale
        middle = corner + turned(turn) @ ((box.corner() + pivot) * scale)
        turn, scale = turn + box.turn, scale * box.scale
        corner = middle - turned(turn) @ (box.pivot * box.size * scale)
    shows, alpha = shows and box.is_on, alpha * box.alpha
    ends = turned(turn) @ (np.array([[0, 1, 0, 1], [0, 0, 1, 1]]) * (box.size * scale)[:, None])
    low, high = corner + ends.min(axis=1), corner + ends.max(axis=1)
    top_left = np.array([low[0], window.root.size[1] - high[1]])
    drawn = Drawn(box, top_left, box.size, scale, turn, alpha, shows, clip)
    yield drawn
    if "Mask" in box.parts or "RectMask2D" in box.parts:
        rect = drawn.rect
        own = (rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3])
        clip = own if clip is None else (*map(max, own[:2], clip[:2]), *map(min, own[2:], clip[2:]))
    for child in box.children:
        yield from walk(window, child, (corner, scale, turn), alpha, shows, clip)


def css(color):
    return "#" + "".join(f"{round(min(max(value, 0), 1) * 255):02X}" for value in color[:3])


def tint_of(drawn):
    """The colour with which a button or bar covers the picture that belongs to it."""
    color = np.ones(4)
    for box in (drawn.box, *parents(drawn.box)):
        for name in ("Button", "Toggle", "Slider", "Scrollbar", "TMP_Dropdown", "TMP_InputField"):
            part = box.parts.get(name)
            own = [entry["pid"] for entry in drawn.box.parts.values() if "pid" in entry]
            if part and part["transition"] == 1 and part["target"] in own:
                state = part["normal"] if part["usable"] else part["disabled"]
                color = color * np.array(state) * part["strength"]
    return color


def parents(box):
    while box.parent:
        box = box.parent
        yield box


def rounded(values, digits=2):
    return [round(float(value), digits) for value in values]


def text_of(drawn):
    """Size, colour and lines of a text and where its letters stand."""
    part = drawn.box.parts["TextMeshProUGUI"]
    letters, font = part["letters"], part["letters"].font
    room = letters.room(drawn.size)
    size = letters.fitted(room)
    lines, steps = letters.lines(size, room[0] if part["wraps"] else None)
    height, step = letters.height(size, len(lines))
    left, top, right, bottom = part["margin"]
    full = drawn.size[1]
    base = {
        TOP: top + font.ascent * size,
        MIDDLE: full / 2 + (top - bottom) / 2 + (font.ascent + font.descent) * size / 2
        - (len(lines) - 1) * step / 2,
        BOTTOM: full - bottom + font.descent * size - (len(lines) - 1) * step,
        BASE_LINE: full / 2,
        CAP_LINE: full / 2 + (font.cap * size + top - bottom) / 2,
        GEOMETRY: full / 2 + (top - bottom) / 2 + ink_middle(letters, size, lines, step),
    }[part["height"]]
    found = []
    for number, (first, last, length) in enumerate(lines):
        start = left
        if part["side"] == CENTER:
            start += (room[0] - length) / 2
        elif part["side"] == RIGHT:
            start += room[0] - length
        found.append((first, last, start, base + number * step, length))
    return size, found, steps


def inside(rect, shares):
    """A part of a rectangle."""
    x, y, w, h = rect
    left, top, right, bottom = shares
    return [x + left * w, y + top * h, (right - left) * w, (bottom - top) * h]


def ink_middle(letters, size, lines, step):
    """How far below the middle of its letters the first line stands."""
    high, low = -1e9, 1e9
    for number, (first, last, _) in enumerate(lines):
        for sign in letters.text[first:last]:
            letter = letters.font.letter(ord(sign))
            if letter["h"]:
                scale = size / letters.font.point
                high = max(high, letter["by"] * scale - number * step)
                low = min(low, (letter["by"] - letter["h"]) * scale - number * step)
    return (high + low) / 2 if high > low else 0.0


def describe(drawn):
    """One line of the list."""
    box, parts, window = drawn.box, drawn.box.parts, drawn.box.home
    line = dict(id=box.pid, name=box.name, path=box.path(), on=box.is_on, shows=drawn.shows)
    line["rect"] = rounded(drawn.rect)
    if not np.allclose(drawn.scale, 1.0):
        line["scale"] = rounded(drawn.scale, 4)
    if abs(drawn.turn) > 0.01:
        line["turn"] = round(drawn.turn, 2)
    if drawn.alpha < 1.0:
        line["alpha"] = round(drawn.alpha, 3)
    tint = tint_of(drawn)
    for name, slot in (("RawImage", "picture"), ("Image", "sprite")):
        if part := parts.get(name):
            color = np.array(part["color"])
            line["color"], line["opacity"] = css(color), round(float(color[3]), 3)
            if not np.allclose(tint, 1.0):
                line["tint"] = [css(tint), round(float(tint[3]), 3)]
            if (texture := window.texture_name(part[slot])) is not None:
                line["picture"] = texture
                if name == "Image" and part["kind"] in STRETCHED:
                    line["stretched"] = STRETCHED[part["kind"]]
            if name == "Image" and part["kind"] in (0, 3):
                filled = window.frame(part["sprite"])
                if not np.allclose(filled, (0, 0, 1, 1), atol=1e-3):
                    line["frame"] = rounded(inside(drawn.rect, filled))
    if part := parts.get("TextMeshProUGUI"):
        size, lines, _ = text_of(drawn)
        line |= dict(text=part["text"], font=part["letters"].font.name, size=round(size, 2))
        line |= dict(color=css(part["color"]), opacity=round(part["color"][3], 3))
        line["material"] = window.material_at(*part["material"])[0]
        if part["fits"]:
            line["sizes"] = rounded([part["smallest"], part["largest"]])
        sides = {LEFT: "left", CENTER: "middle", RIGHT: "right"}
        heights = {TOP: "top", MIDDLE: "middle", BOTTOM: "bottom", CAP_LINE: "capitals"}
        line["align"] = [
            sides.get(part["side"], part["side"]),
            heights.get(part["height"], part["height"]),
        ]
        line["lines"] = [
            dict(
                text=part["letters"].text[first:last],
                x=round(drawn.corner[0] + start * drawn.scale[0], 2),
                base=round(drawn.corner[1] + base * drawn.scale[1], 2),
                width=round(length * drawn.scale[0], 2),
            )
            for first, last, start, base, length in lines
        ]
        for name in ("margin", "style", "letter_gap", "line_gap", "wraps", "overflow"):
            if np.any(part[name]):
                line[name] = rounded(part[name]) if name == "margin" else part[name]
    keep = {"letters", "pid", "color", "picture", "sprite"}
    shown = {"RawImage", "Image", "TextMeshProUGUI", "Canvas"}
    scripts = {
        name: {key: value for key, value in part.items() if key not in keep}
        for name, part in parts.items()
        if name not in shown
    }
    if scripts:
        line["scripts"] = scripts
    if box.others:
        line["others"] = [[name, pid, is_on] for name, pid, is_on in box.others]
    return line


class Painter:
    """A rough picture of a window, to look at."""

    def __init__(self, window, finer=1.0):
        self.finer = window.scale * finer
        size = [round(value * finer) for value in window.screen]
        self.canvas = np.zeros((size[1], size[0], 3))
        self.canvas[:] = np.array([0.31, 0.50, 0.58])

    def area(self, rect, clip):
        """The pixels of a place that are on the canvas, and its place in pixels."""
        x, y, w, h = (value * self.finer for value in rect)
        low = [max(x, 0), max(y, 0)]
        high = [min(x + w, self.canvas.shape[1]), min(y + h, self.canvas.shape[0])]
        if clip is not None:
            edges = [value * self.finer for value in clip]
            low = [max(low[i], edges[i]) for i in range(2)]
            high = [min(high[i], edges[i + 2]) for i in range(2)]
        first = [math.ceil(value - 0.5) for value in low]
        last = [math.ceil(value - 0.5) for value in high]
        if first[0] >= last[0] or first[1] >= last[1] or w <= 0 or h <= 0:
            return None
        across = (np.arange(first[0], last[0]) + 0.5 - x) / w
        down = (np.arange(first[1], last[1]) + 0.5 - y) / h
        return (slice(first[1], last[1]), slice(first[0], last[0])), across, down

    def blend(self, area, color, cover):
        below = self.canvas[area]
        self.canvas[area] = below + (np.asarray(color) - below) * cover[..., None]

    @cache
    def pixels(self, home, pointer):
        _, texture = home.loader.get_obj(home.scene.key, *pointer)
        if texture is None or texture.type.name not in ("Texture2D", "Sprite"):
            # The picture of a camera, for example.
            return None
        pixels = np.asarray(texture.read().image.convert("RGBA"), float) / 255
        # Colours count as much as they cover.
        pixels = np.concatenate([pixels[..., :3] * pixels[..., 3:], pixels[..., 3:]], axis=2)
        return pixels

    def picture(self, drawn, color, pixels, frame=(0, 0, 1, 1)):
        found = self.area(inside(drawn.rect, frame), drawn.clip)
        if found is None:
            return
        area, across, down = found
        cover = np.full((len(down), len(across)), color[3] * drawn.alpha)
        tint = np.array(color[:3]) * np.ones((len(down), len(across), 1))
        if pixels is not None:
            pixels = pixels[:: int(np.sign(drawn.scale[1]) or 1), :: int(np.sign(drawn.scale[0]) or 1)]
            pixels = np.rot90(pixels, drawn.quarters)
            part = shrunk(shrunk(pixels, down, 0), across, 1)
            solid = part[..., 3:]
            tint = tint * np.divide(part[..., :3], solid, where=solid > 0, out=np.zeros_like(tint))
            cover = cover * solid[..., 0]
        self.blend(area, tint, np.clip(cover, 0, 1))

    def text(self, drawn):
        part = drawn.box.parts["TextMeshProUGUI"]
        letters, color = part["letters"], part["color"]
        size, lines, steps = text_of(drawn)
        atlas = np.asarray(letters.font.atlas, float) / 255
        scale = size / letters.font.point
        around = 4
        for first, last, start, base, _ in lines:
            pen = start
            for index in range(first, last):
                letter = letters.font.letter(ord(letters.text[index]))
                if letter["w"]:
                    x = pen + (letter["bx"] - around) * scale
                    y = base - (letter["by"] + around) * scale
                    wide = (letter["rw"] + 2 * around) * scale
                    high = (letter["rh"] + 2 * around) * scale
                    corner = drawn.corner + np.array([x, y]) * drawn.scale
                    rect = [*corner, *(np.array([wide, high]) * drawn.scale)]
                    self.letter(rect, drawn, atlas, letter, around, color, size * drawn.scale[1])
                pen += steps[index]

    def letter(self, rect, drawn, atlas, letter, around, color, size):
        found = self.area(rect, drawn.clip)
        if found is None:
            return
        area, across, down = found
        rows = atlas.shape[0] - letter["ry"] - letter["rh"] - around
        rows = rows + down * (letter["rh"] + 2 * around) - 0.5
        columns = letter["rx"] - around + across * (letter["rw"] + 2 * around) - 0.5
        distance = smooth(atlas, rows, columns)
        # The distances reach over ten points of the atlas.
        sharpness = 10 * size / drawn.box.parts["TextMeshProUGUI"]["letters"].font.point * self.finer
        cover = np.clip((distance - 0.5) * sharpness + 0.5, 0, 1) * color[3] * drawn.alpha
        self.blend(area, np.array(color[:3]), cover)

    def draw(self, drawn):
        parts, home = drawn.box.parts, drawn.box.home
        tint = tint_of(drawn)
        for name, slot in (("RawImage", "picture"), ("Image", "sprite")):
            if name in parts:
                pixels = self.pixels(home, parts[name][slot]) if parts[name][slot][1] else None
                has_frame = name == "Image" and parts[name]["kind"] in (0, 3)
                frame = home.frame(parts[name][slot]) if has_frame else (0, 0, 1, 1)
                self.picture(drawn, np.array(parts[name]["color"]) * tint, pixels, frame)
        if "TextMeshProUGUI" in parts:
            self.text(drawn)

    def save(self, path):
        pixels = np.clip(self.canvas * 255 + 0.5, 0, 255).astype(np.uint8)
        Image.fromarray(pixels).save(path)


def shrunk(pixels, places, axis):
    """The mean of the points of a picture that lie below each point of the canvas, or what lies
    between two of them where the picture is shown larger. `places` are shares of its length."""
    count = pixels.shape[axis]
    step = max((places[-1] - places[0]) / (len(places) - 1) if len(places) > 1 else 1.0, 1e-9)
    reach = max(step * count, 1.0)
    own = np.arange(count) + 0.5
    weights = np.clip((reach + 1) / 2 - np.abs(places[:, None] * count - own), 0.0, min(reach, 1.0))
    weights /= np.maximum(weights.sum(axis=1, keepdims=True), 1e-9)
    return np.moveaxis(np.tensordot(weights, pixels, (1, axis)), 0, axis)


def smooth(atlas, rows, columns):
    """The atlas between its points."""
    low_y = np.clip(np.floor(rows).astype(int), 0, atlas.shape[0] - 2)
    low_x = np.clip(np.floor(columns).astype(int), 0, atlas.shape[1] - 2)
    y, x = np.clip(rows - low_y, 0, 1)[:, None], np.clip(columns - low_x, 0, 1)[None]
    corner = lambda dy, dx: atlas[low_y + dy][:, low_x + dx]
    top = corner(0, 0) * (1 - x) + corner(0, 1) * x
    return top * (1 - y) + (corner(1, 0) * (1 - x) + corner(1, 1) * x) * y


def show_window(
    loader, bank, name, screen=REFERENCE, on=(), off=(), words=None, fillings=()
):
    """The window and everything in it."""
    window = Window(loader, bank, screen, on, off, words, fillings)
    target = window.open(name)
    drawn = [entry for entry in walk(window, window.root)]
    below = {id(box) for box in family(target)}
    return window, [entry for entry in drawn if id(entry.box) in below]


def family(box):
    yield box
    for child in box.children:
        yield from family(child)


def read_filling(words):
    """`host=bank:prefab*count`"""
    host, _, rest = words.partition("=")
    bank, _, rest = rest.partition(":")
    prefab, _, count = rest.partition("*")
    return host, bank, prefab, int(count or 1)


def main():
    parser = argparse.ArgumentParser()
    for name in ("data", "bank", "object", "to"):
        parser.add_argument(name)
    parser.add_argument("--screen", default="1920x1080")
    parser.add_argument("--on", action="append", default=[])
    parser.add_argument("--off", action="append", default=[])
    parser.add_argument("--text", action="append", default=[])
    parser.add_argument("--fill", action="append", default=[], type=read_filling)
    options = parser.parse_args()
    screen = [float(value) for value in options.screen.split("x")]
    loader = BankLoader(Path(options.data))
    words = dict(value.split("=", 1) for value in options.text)
    window, drawn = show_window(
        loader, options.bank, options.object, screen, options.on, options.off, words, options.fill
    )
    to = Path(options.to)
    lines = [describe(entry) for entry in drawn]
    to.with_suffix(".json").write_text(json.dumps(lines, indent=1, ensure_ascii=False), "utf-8")
    painter = Painter(window)
    for entry in drawn:
        if entry.shows:
            painter.draw(entry)
    painter.save(to.with_suffix(".png"))
    print(options.object, len(lines), "objects,", round(window.scale, 4), "pixels for each unit")


if __name__ == "__main__":
    main()
