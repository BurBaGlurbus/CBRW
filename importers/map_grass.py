"""The grass of Desert and Plains. The game keeps one point for each tuft and lets the graphics
card grow blades out of them (shader "Custom/Grass Geometry Shader 3"). `source/map/grass.rs` does
the same."""
import numpy as np
from UnityPy.helpers.MeshHelper import MeshHandler

# How `source/map/grass.rs` calls the numbers of the material.
NUMBERS = {
    "height": "_GrassHeight",
    "width": "_GrassWidth",
    "uneven": "_RandomHeight",
    "spread": "_Rad",
    "lean": "_BladeForward",
    "bend": "_BladeCurve",
    "full_until": "_MinDist",
    "thinning": "_MaxDist",
    "wind_speed": "_WindSpeed",
    "wind_strength": "_WindStrength",
    "reach": "_Radius",
    "push": "_Strength",
    "ambient": "_AmbientStrength",
}
COLORS = {"bottom": "_BottomColor", "top": "_TopColor"}


def material_of(scene, gpid):
    for kind, pid in scene.parts_of(gpid):
        if kind == "MeshRenderer":
            pointer = scene.tree(pid)["m_Materials"][0]
            _, material = scene.loader.get_obj(scene.key, pointer["m_FileID"], pointer["m_PathID"])
            return material.read_typetree()["m_SavedProperties"]
    raise ValueError("the grass has no renderer")


def grass_of(scene, gpid):
    """What the grass of a scene is like, and its tufts as the shader gets them: in the axes of
    their object, because where they stand there decides how they look."""
    pointer = scene.mesh_ref(gpid)
    _, mesh = scene.loader.get_obj(scene.key, pointer["m_FileID"], pointer["m_PathID"])
    handler = MeshHandler(mesh.read())
    handler.process()
    tufts = np.array(handler.m_Vertices, dtype=np.float32)
    # The mesh could make single tufts smaller and colour them. No tuft uses that.
    size = np.array(handler.m_UV0)[:, :2]
    color = np.array(handler.m_Colors)[:, :3]
    matrix, _ = scene.world(gpid)
    if not (np.allclose(size, 1.0) and np.allclose(color, 1.0) and np.allclose(matrix[:3, :3], np.eye(3))):
        raise ValueError("this grass is more than its tufts")

    properties = material_of(scene, gpid)
    floats, colors = dict(properties["m_Floats"]), dict(properties["m_Colors"])
    return {
        # Where the object stands, in Unity's axes.
        "place": matrix[:3, 3].tolist(),
        "count": len(tufts),
        **{name: float(floats[slot]) for name, slot in NUMBERS.items()},
        **{name: [float(colors[slot][c]) for c in "rgb"] for name, slot in COLORS.items()},
    }, tufts
