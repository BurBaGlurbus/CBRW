"""What always drifts through the air of a map: snow, wind, and the dust beside the train. The
map (`source/map/air.rs`) runs these particle systems from the first frame on."""
import numpy as np

from import_models import Store
from map_rules import place
from unity_assets import xyz
from unity_particles import mirrored, read_system

# `ParticleSystemSimulationSpace`: the particles stay where they are when the object moves on.
WORLD = 1


def read_air(assets, scene, scripts):
    """All systems that run without a script, and their materials. The snow and the money of the
    win screen begin with its music (`source/lobby/winner.rs`), so they are left out."""
    air = dict(materials=[], systems=[])
    if scripts.of("WinManager"):
        return air
    # `FollowPlayerCamera.Update` `0x17F8DA0`: in every frame the object goes to the camera.
    followers = {gpid: place(f.vector()) for _, gpid, f in scripts.of("FollowPlayerCamera")}
    store = Store(assets)
    for pid in scene.all("ParticleSystem"):
        tree = scene.tree(pid)
        gpid = tree["m_GameObject"]["m_PathID"]
        matrix, is_active = scene.world(gpid)
        if not is_active or not tree["playOnAwake"]:
            continue
        system = read_system(store, scene, gpid, tree)
        if system is None:
            continue
        size = xyz(scene.tree(scene.place_of(gpid))["m_LocalScale"])
        standing = dict(place=place(matrix[:3, 3]), facing=mirrored(scene.rotation(gpid)), scale=1.0)
        if tree["moveWithTransform"] == WORLD:
            assert not tree["VelocityModule"]["enabled"], "none of them is blown from its middle"
            standing["stretch"] = size.tolist()
        else:
            assert np.ptp(size) < 1e-6, (gpid, size)
            standing["scale"] = float(size[0])
        air["systems"].append(dict(follows=followers.get(gpid), system=standing | system))
    assert not store.vertices and not store.clips, "only pictures and lines fly through the air"
    air["materials"] = store.materials
    return air
