"""The sky of a map. All maps of the game use the shader "Skybox/Cubemap Extended" (sharedassets0
#519), which `source/map/sky.wesl` repeats, and one picture for it (#602)."""
import json
import os
from pathlib import Path

import etcpak
import numpy as np

# `TextureFormat.RGB24`: how the game keeps the picture. It has no smaller copies.
RGB24 = 3
FACES = 6


def sky_of(scene, assets):
    """The numbers of the sky as they stand in its material, or nothing for a scene without one
    (the win screen). `_Rotation`, `_CubemapPosition` and `_FogPosition` are 0 in all of them."""
    settings = scene.trees("RenderSettings")[0]
    pointer = settings["m_SkyboxMaterial"]
    bank, material = assets.loader.get_obj(scene.key, pointer["m_FileID"], pointer["m_PathID"])
    if material is None:
        return None
    saved = material.read_typetree()["m_SavedProperties"]
    floats, colors, pictures = (dict(saved[kind]) for kind in ("m_Floats", "m_Colors", "m_TexEnvs"))
    if "_FogSmoothness" not in floats:
        return None

    def rgb(color):
        return [float(color[key]) for key in "rgb"]

    fog = {name: float(floats[f"_Fog{name.capitalize()}"])
           for name in ("height", "smoothness", "fill", "intensity")}
    # The sky takes the colour also where the fog of the scene is switched off.
    fog["color"] = rgb(settings["m_FogColor"])
    sky = {
        "exposure": float(floats["_Exposure"]),
        "tint": rgb(colors["_TintColor"]),
        "speed": float(floats["_RotationSpeed"]),
        "fog": fog,
        "picture": None,
    }
    # The fog of the lava maps fills their whole sky.
    if fog["intensity"] * fog["fill"] < 1.0:
        texture = pictures["_Tex"]["m_Texture"]
        bank, cube = assets.loader.get_obj(bank, texture["m_FileID"], texture["m_PathID"])
        sky["picture"] = export_picture(cube, bank, assets)
    return sky


def export_picture(cube, bank, assets):
    """Writes the six faces once for all maps: +x, -x, +y, -y, +z and -z of Unity's axes, each from
    its top row downwards, as Direct3D wants them. Returns the name and the size of a face.

    BC7 takes a quarter of the memory. Of the game's picture it changes a colour by 0.02 of 255 on
    average, and by more than 2 at one place in 4000, at the edges of the clouds."""
    name = f"{Path(bank).stem}_{cube.path_id}"
    file = assets.tex_root / f"{name}.bc7"
    facts = assets.tex_root / f"{name}.json"
    if file.exists() and facts.exists():
        return [name, json.loads(facts.read_text())["size"]]
    tree = cube.read_typetree()
    size, stream = tree["m_Width"], tree["m_StreamData"]
    if tree["m_TextureFormat"] != RGB24 or not stream["path"]:
        return None
    with open(assets.loader.source / Path(stream["path"]).name, "rb") as bytes_of_bank:
        bytes_of_bank.seek(stream["offset"])
        pixels = np.frombuffer(bytes_of_bank.read(FACES * size * size * 3), np.uint8)
    settings = etcpak.BC7CompressBlockParams()
    # Without this, red and blue count less than green.
    settings.init_linear_weights()
    settings.m_uber_level = 4
    opaque = np.full((size, size, 1), 255, np.uint8)
    blocks = b"".join(
        etcpak.compress_bc7(np.concatenate([face, opaque], axis=2).tobytes(), size, size, settings)
        for face in pixels.reshape(FACES, size, size, 3)
    )
    for path, content in [(file, blocks), (facts, json.dumps({"size": size}).encode())]:
        # Two importers can meet here.
        tmp = path.with_suffix(f"{path.suffix}.{os.getpid()}.tmp")
        tmp.write_bytes(content)
        tmp.replace(path)
    return [name, size]
