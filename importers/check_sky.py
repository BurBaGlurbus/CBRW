"""Compares the pictures of `CBRW --hidden --map-preview <id> --sky-preview` with what the game's
shader "Skybox/Cubemap Extended" writes, worked out here from the game's own files.

    uv run --with UnityPy==1.25.4 --with numpy --with pillow importers/check_sky.py <data> <id>..."""
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

from unity_assets import BankLoader, Scene

PICTURES = Path(__file__).resolve().parent.parent / "target"
# How far a colour may be off, of 255.
ALLOWED = 2
NAMES = ("Position", "Height", "Smoothness", "Fill", "Intensity")


def material_of(source, level):
    """The sky's numbers, its six faces and the fog colour of the scene."""
    loader = BankLoader(source)
    scene = Scene(loader, loader.load_file(source / f"level{level}"))
    settings = scene.trees("RenderSettings")[0]
    pointer = settings["m_SkyboxMaterial"]
    bank, material = loader.get_obj(scene.key, pointer["m_FileID"], pointer["m_PathID"])
    saved = material.read_typetree()["m_SavedProperties"]
    floats, colors = dict(saved["m_Floats"]), dict(saved["m_Colors"])
    texture = dict(saved["m_TexEnvs"])["_Tex"]["m_Texture"]
    _, cube = loader.get_obj(bank, texture["m_FileID"], texture["m_PathID"])
    tree = cube.read_typetree()
    size, stream = tree["m_Width"], tree["m_StreamData"]
    with open(source / Path(stream["path"]).name, "rb") as file:
        file.seek(stream["offset"])
        faces = np.frombuffer(file.read(stream["size"]), np.uint8).reshape(6, size, size, 3)
    rgb = [np.array([color[key] for key in "rgb"]) for color in (colors["_TintColor"], settings["m_FogColor"])]
    return floats, faces, *rgb


def place_on_cube(way):
    """Face, column and row (0 to 1) of a direction: "7.18.11 Cubemap Texture Sampling" of the
    functional specification of Direct3D 11.3."""
    x, y, z = np.moveaxis(way, -1, 0)
    length = np.abs(way).max(axis=-1)
    face = np.select(
        [np.abs(x) == length, np.abs(y) == length],
        [np.where(x > 0, 0, 1), np.where(y > 0, 2, 3)],
        np.where(z > 0, 4, 5),
    )
    across = np.choose(face, [-z, z, x, x, x, -x])
    down = np.choose(face, [-y, -y, z, -z, -y, -y])
    return face, (across / length + 1) / 2, (down / length + 1) / 2


def direction(face, across, down):
    """The other way round. It also works for places a little outside of a face."""
    a, d, one = 2 * across - 1, 2 * down - 1, np.ones_like(across)
    ways = [(one, -d, -a), (-one, -d, a), (a, one, d), (a, -one, -d), (a, -d, one), (-a, -d, -one)]
    return np.stack([np.choose(face, [way[axis] for way in ways]) for axis in range(3)], axis=-1)


def picture_at(faces, way):
    """Mixes the four nearest pixels, across the edges of the faces too."""
    size = faces.shape[1]
    face, across, down = place_on_cube(way)
    column, row = across * size - 0.5, down * size - 0.5
    left, top = np.floor(column), np.floor(row)
    mixed = np.zeros((*face.shape, 3))
    for right, below in ((0, 0), (1, 0), (0, 1), (1, 1)):
        share = np.abs(1 - right - (column - left)) * np.abs(1 - below - (row - top))
        middle = [(np.clip(at, -1, size) + 0.5) / size for at in (left + right, top + below)]
        other, a, d = place_on_cube(direction(face, *middle))
        pixel = [np.clip((at * size).astype(int), 0, size - 1) for at in (d, a)]
        mixed += share[..., None] * faces[other, pixel[0], pixel[1]]
    return mixed / 255


def written_colors(material, way, seconds):
    """What the shader writes for directions in Unity's axes."""
    floats, faces, tint, fog_color = material
    position, height, smoothness, fill, intensity = (floats[f"_Fog{name}"] for name in NAMES)
    x, y, z = np.moveaxis(way, -1, 0)
    angle = 1 - np.radians(floats["_Rotation"] + seconds * floats["_RotationSpeed"])
    turned = np.stack(
        [x * np.cos(angle) + z * np.sin(angle), y - floats["_CubemapPosition"],
         z * np.cos(angle) - x * np.sin(angle)],
        axis=-1,
    )
    # `unity_ColorSpaceDouble` is 2 in gamma space.
    color = picture_at(faces, turned) * 2 * tint * floats["_Exposure"]
    fog = np.minimum((np.abs(y - position) / height) ** (1 - smoothness), 1) * (1 - fill)
    fog = 1 + intensity * (fog - 1)
    return fog_color + fog[..., None] * (color - fog_color)


def seen_ways(view, width, height):
    """Where every pixel looks, in Unity's axes. Ours have z the other way round."""
    x, y, z, w = view["rotation"]
    turn = np.array(
        [[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
         [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
         [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]
    )
    up = np.tan(view["field_of_view"] / 2)
    column, row = np.meshgrid(np.arange(width) + 0.5, np.arange(height) + 0.5)
    way = np.stack(
        [(2 * column / width - 1) * up * width / height, (1 - 2 * row / height) * up,
         -np.ones_like(column)],
        axis=-1,
    ) @ turn.T
    way /= np.linalg.norm(way, axis=-1, keepdims=True)
    return way * [1, 1, -1]


def main():
    source, *levels = sys.argv[1:]
    is_right = True
    for level in levels:
        material = material_of(Path(source), level)
        views = json.loads((PICTURES / f"sky-{level}.json").read_text())
        for number, view in enumerate(views):
            shown = np.asarray(Image.open(PICTURES / f"sky-{level}-{number}.png").convert("RGB"))
            height, width, _ = shown.shape
            wanted = written_colors(material, seen_ways(view, width, height), view["seconds"])
            wanted = np.rint(np.clip(wanted, 0, 1) * 255)
            off = np.abs(shown - wanted).max(axis=-1)
            middle = height // 2, width // 2
            print(
                f"level{level} view {number}: middle {shown[middle]} wanted {wanted[middle]}, "
                f"mean {np.abs(shown - wanted).mean():.3f}, largest {off.max():.0f}, "
                f"more than {ALLOWED}: {(off > ALLOWED).mean():.5%}",
                flush=True,
            )
            is_right &= off[middle] <= ALLOWED and (off > ALLOWED).mean() < 0.001
    sys.exit(0 if is_right else 1)


if __name__ == "__main__":
    main()
