"""The snow of the Main Menu (`level0`), and the room where it comes to rest. The menu
(`source/ui/snow.rs`) runs it like the snow of the maps."""
import numpy as np

from map_air import read_air
from map_rules import place
from unity_assets import Assets, BankLoader, Scene, Scripts
from unity_particles import SOLID_LAYERS


def read_snow(source, dest):
    loader = BankLoader(source)
    scene = Scene(loader, loader.load_file(source / "level0"))
    assets = Assets(loader, dest)
    air = read_air(assets, scene, Scripts(scene))
    assert len(air["systems"]) == 1, "only the snow runs in the menu"
    return dict(air=air, room=read_room(assets, scene))


def read_room(assets, scene):
    """The corners of everything that stops the snow, three for each triangle: the hollow box
    "Map". The figure of the player is on other layers."""
    corners = []
    for kind in ("BoxCollider", "SphereCollider", "CapsuleCollider", "MeshCollider"):
        for collider in scene.trees(kind):
            gpid = collider["m_GameObject"]["m_PathID"]
            matrix, is_active = scene.world(gpid)
            is_solid = collider["m_Enabled"] and not collider["m_IsTrigger"]
            if not (is_active and is_solid and SOLID_LAYERS >> scene.tree(gpid)["m_Layer"] & 1):
                continue
            assert kind == "MeshCollider", (kind, gpid)
            mesh = collider["m_Mesh"]
            points, _, _, parts = assets.geometry(scene.key, mesh["m_FileID"], mesh["m_PathID"])
            points = points @ matrix[:3, :3].T + matrix[:3, 3]
            corners += [place(points[corner]) for corner in np.vstack(parts).flatten()]
    return corners
