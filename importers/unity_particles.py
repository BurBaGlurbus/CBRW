"""Unity's particle systems and trails as plain data for `source/effect/particles`.

Places, directions and turns are in Bevy's axes. Unity's emitters look along +z, so here they
look along -z, which is Bevy's forward. A turn about x or y changes its sign, one about z does
not. Numbers that can differ from particle to particle are lists of one or two curves (a random
mixture of both), and a constant is a curve with a single key.

The particles of a system move with its object. Of those that would stay where they are, only the
ones that follow the camera belong to objects that move (`map_air.py`)."""
import numpy as np

from unity_animation import quaternions
from unity_assets import MIRROR, mat_quat, xyz

# `ParticleSystemCurveMode` and, for colours, `ParticleSystemGradientMode`.
CONSTANT, ONE, TWO, TWO_CONSTANTS, RANDOM_COLOR = range(5)

SHAPES = {0: "ball", 4: "cone", 5: "box", 6: "points", 10: "circle"}
LOOKS = {0: "picture", 4: "mesh", 5: "none"}
ALIGNMENTS = {0: "view", 1: "world", 2: "carrier", 3: "facing"}

# The layers "Ground" and "Object". The game's effects also name others, but nothing of a map
# is on them.
SOLID_LAYERS = 1 << 6 | 1 << 7

# Modules that no effect of the game uses.
UNUSED = [
    "InheritVelocityModule", "LifetimeByEmitterSpeedModule", "ExternalForcesModule",
    "SizeBySpeedModule", "RotationBySpeedModule", "ColorBySpeedModule", "TriggerModule",
    "SubModule", "CustomDataModule",
]


def keys(curve, factor):
    """Time, value and slope of every key. The outer slopes of the first and the last key mean
    nothing."""
    found = []
    for number, key in enumerate(curve["m_Curve"]):
        slope = key["inSlope"] if number else key["outSlope"]
        assert not key["weightedMode"] and np.isfinite(slope), key
        found.append([key["time"], key["value"] * factor, slope * factor])
    return found


def value(curve, sign=1.0):
    mode, factor = curve["minMaxState"], curve["scalar"] * sign
    if mode == CONSTANT:
        return [[[0.0, factor, 0.0]]]
    if mode == TWO_CONSTANTS:
        return [[[0.0, curve["minScalar"] * sign, 0.0]], [[0.0, factor, 0.0]]]
    curves = [keys(curve["maxCurve"], factor)]
    return [keys(curve["minCurve"], factor), *curves] if mode == TWO else curves


def is_always(curve, number):
    return curve["minMaxState"] == CONSTANT and curve["scalar"] == number


def rgba(color):
    return [color[key] for key in "rgba"]


def gradient(tree):
    """Colours and opacities with their times."""
    assert tree["m_Mode"] == 0, tree
    colors = [
        [tree[f"ctime{i}"] / 65535, *rgba(tree[f"key{i}"])[:3]] for i in range(tree["m_NumColorKeys"])
    ]
    alphas = [[tree[f"atime{i}"] / 65535, tree[f"key{i}"]["a"]] for i in range(tree["m_NumAlphaKeys"])]
    return dict(colors=colors, alphas=alphas)


def plain(*colors):
    """A gradient from the first to the last colour."""
    times = np.linspace(0.0, 1.0, len(colors))
    return dict(
        colors=[[time, *color[:3]] for time, color in zip(times, colors)],
        alphas=[[time, color[3]] for time, color in zip(times, colors)],
    )


def first_color(tree):
    """Every particle takes its colour from a random place of this gradient. With the mode `ONE`
    it is the place that belongs to the time of the system."""
    mode = tree["minMaxState"]
    if mode == CONSTANT:
        return plain(rgba(tree["maxColor"]))
    if mode == TWO:
        return plain(rgba(tree["minColor"]), rgba(tree["maxColor"]))
    assert mode in (ONE, RANDOM_COLOR), mode
    return gradient(tree["maxGradient"])


def later_color(tree):
    """How the colour changes during the life of a particle."""
    assert tree["minMaxState"] == ONE, tree["minMaxState"]
    return gradient(tree["maxGradient"])


def place_of(position):
    x, y, z = xyz(position)
    return [x, y, -z]


def turn_of(angles):
    x, y, z, w = quaternions(xyz(angles)[None])[0]
    return [-x, -y, z, w]


def mirrored(rotation):
    """A pure rotation in Bevy's axes."""
    mirror = MIRROR[:3, :3]
    return mat_quat(mirror @ rotation @ mirror)


def angles(x, y, z):
    """Changing turns about the three axes."""
    return [value(x, -1.0), value(y, -1.0), value(z)]


def read_shape(store, scene, module):
    if not module["enabled"]:
        return None
    kind = SHAPES[module["type"]]
    points = None
    if kind == "points":
        assert module["placementMode"] == 0, "only the corners of a mesh"
        mesh = module["m_Mesh"]
        verts, norms, _, _ = store.assets.geometry(scene.key, mesh["m_FileID"], mesh["m_PathID"])
        table = np.concatenate([verts, norms], axis=1) * [1, 1, -1, 1, 1, -1]
        points = [store.values(table), len(table)]
    assert module["arc"]["value"] == 360.0 and module["sphericalDirectionAmount"] == 0.0
    return dict(
        kind=kind,
        angle=module["angle"],
        radius=module["radius"]["value"],
        thickness=module["radiusThickness"],
        place=place_of(module["m_Position"]),
        turn=turn_of(module["m_Rotation"]),
        scale=xyz(module["m_Scale"]).tolist(),
        scatter=module["randomDirectionAmount"],
        aligns=bool(module["alignToDirection"]),
        points=points,
    )


def read_look(store, scene, gpid, has_trail):
    """What a particle looks like, or none, and the material of its trail."""
    [renderer] = [scene.tree(pid) for kind, pid in scene.parts_of(gpid) if kind == "ParticleSystemRenderer"]
    materials = renderer["m_Materials"]
    trail = store.material(scene, materials[1])[0] if has_trail else None
    kind = LOOKS[renderer["m_RenderMode"]]
    if kind == "none" or not renderer["m_Enabled"]:
        return None, trail
    mesh = None
    if kind == "mesh":
        pointer = renderer["m_Mesh"]
        geometry = store.assets.geometry(scene.key, pointer["m_FileID"], pointer["m_PathID"])
        [mesh] = store.parts(scene, dict(m_Materials=materials[:1]), geometry, np.eye(4))
    return dict(
        mesh=mesh,
        material=store.material(scene, materials[0])[0],
        alignment=ALIGNMENTS[renderer["m_RenderAlignment"]],
        casts_shadows=renderer["m_CastShadows"] != 0,
        takes_shadows=renderer["m_ReceiveShadows"] != 0,
    ), trail


def read_system(store, scene, gpid, tree):
    """One `ParticleSystem`, or none if it is switched off."""
    emission = tree["EmissionModule"]
    if not emission["enabled"]:
        return None
    used = [name for name in UNUSED if tree[name]["enabled"]]
    assert tree["UVModule"]["tilesX"] * tree["UVModule"]["tilesY"] == 1, "whole pictures"
    assert not used, used
    assert tree["looping"] or not tree["prewarm"], "only loops can have a past"
    assert tree["scalingMode"] == 1, "only the size of the object itself counts"
    assert is_always(emission["rateOverDistance"], 0.0)
    start = tree["InitialModule"]
    trail = tree["TrailModule"]
    look, trail_material = read_look(store, scene, gpid, trail["enabled"])
    on = lambda name: tree[name] if tree[name]["enabled"] else None
    is_straight = np.allclose(scene.rotation(gpid), np.eye(3), atol=1e-6)

    system = dict(
        seconds=tree["lengthInSec"],
        loops=bool(tree["looping"]),
        has_past=bool(tree["prewarm"]),
        delay=tree["startDelay"]["scalar"],
        speed=tree["simulationSpeed"],
        most=start["maxNumParticles"],
        rate=value(emission["rateOverTime"]),
        bursts=[],
        shape=read_shape(store, scene, tree["ShapeModule"]),
        life=value(start["startLifetime"]),
        push=value(start["startSpeed"]),
        size=[value(start["startSize"])],
        turn=[value(start["startRotation"])],
        color=first_color(start["startColor"]),
        color_by_time=start["startColor"]["minMaxState"] == ONE,
        gravity=value(start["gravityModifier"]),
        look=look,
    )
    for burst in emission["m_Bursts"]:
        assert burst["cycleCount"] == 1 and burst["probability"] == 1.0
        system["bursts"].append([burst["time"], value(burst["countCurve"])])
    if start["size3D"]:
        system["size"] = [value(start[name]) for name in ("startSize", "startSizeY", "startSizeZ")]
    if start["rotation3D"]:
        turns = [start[name] for name in ("startRotationX", "startRotationY", "startRotation")]
        system["turn"] = angles(*turns)

    if module := on("SizeModule"):
        assert not module["separateAxes"]
        system["size_by_age"] = value(module["curve"])
    if module := on("ColorModule"):
        system["color_by_age"] = later_color(module["gradient"])
    if module := on("RotationModule"):
        turns = [module[name] for name in ("x", "y", "curve")]
        system["spin"] = angles(*turns) if module["separateAxes"] else [value(module["curve"])]
    if module := on("VelocityModule"):
        assert not module["inWorldSpace"] and is_always(module["speedModifier"], 1.0)
        assert all(is_always(module[name], 0.0) for name in ("orbitalX", "orbitalY", "orbitalZ"))
        system["wind"] = [value(module["x"]), value(module["y"]), value(module["z"], -1.0)]
        system["outwards"] = value(module["radial"])
    if module := on("ForceModule"):
        # Without a turn both are the same.
        assert is_straight or not module["inWorldSpace"]
        system["force"] = [value(module["x"]), value(module["y"]), value(module["z"], -1.0)]
    if module := on("ClampVelocityModule"):
        assert not module["separateAxis"] and is_always(module["drag"], 0.0)
        system["limit"] = dict(speed=value(module["magnitude"]), dampen=module["dampen"])
    if module := on("NoiseModule"):
        assert module["damping"] and module["octaves"] == 1
        assert not module["separateAxes"] and not module["remapEnabled"]
        system["noise"] = dict(
            strength=value(module["strength"]),
            frequency=module["frequency"],
            scroll=value(module["scrollSpeed"]),
        )
    if module := on("CollisionModule"):
        assert module["type"] == 1, "only the colliders of the world"
        if module["collidesWith"]["m_Bits"] & SOLID_LAYERS:
            system["collision"] = dict(
                dampen=module["m_Dampen"]["scalar"],
                bounce=module["m_Bounce"]["scalar"],
                radius=module["radiusScale"],
            )
    if module := on("LightsModule"):
        light = scene.tree(module["light"]["m_PathID"])
        assert light["m_Type"] == 2, "a point light"
        system["light"] = dict(
            share=module["ratio"],
            color=rgba(light["m_Color"])[:3],
            intensity=light["m_Intensity"] * module["intensityCurve"]["scalar"],
            range=light["m_Range"] * module["rangeCurve"]["scalar"],
        )
    if trail["enabled"]:
        white = [1.0] * 4
        assert rgba(trail["colorOverTrail"]["maxColor"]) == white and trail["ratio"] == 1.0
        assert trail["dieWithParticles"] and trail["sizeAffectsWidth"] and not trail["worldSpace"]
        system["trail"] = dict(
            share=value(trail["lifetime"]),
            step=trail["minVertexDistance"],
            width=value(trail["widthOverTrail"]),
            material=trail_material,
        )
    return system


def read_trail(store, scene, tree):
    """One `TrailRenderer`, or none if it leaves nothing behind. The game never switches one
    on or off, so those of the katana and the bomb are never seen."""
    if not (tree["m_Enabled"] and tree["m_Emitting"]):
        return None
    settings = tree["m_Parameters"]
    return dict(
        seconds=tree["m_Time"],
        step=tree["m_MinVertexDistance"],
        width=[keys(settings["widthCurve"], settings["widthMultiplier"])],
        color=gradient(settings["colorGradient"]),
        material=store.material(scene, tree["m_Materials"][0])[0],
    )


def read_effect(store, scene, root, has_size=True):
    """All particle systems and trails of an object, seen from the object without its turn, and
    this turn. The sizes of the parents only move them apart. Some objects have a size that
    changes; it is left out then."""
    straight = scene.rotation(root).T
    middle = scene.world(root)[0][:3, 3]
    effect = dict(turn=mirrored(scene.rotation(root)), systems=[], trails=[])
    shown = {root}
    for gpid in scene.family(root):
        if gpid != root:
            if scene.parent(gpid) not in shown or not scene.tree(gpid)["m_IsActive"]:
                continue
            shown.add(gpid)
        x, y, z = straight @ (scene.world(gpid)[0][:3, 3] - middle)
        size = xyz(scene.tree(scene.place_of(gpid))["m_LocalScale"])
        assert np.ptp(size) < 1e-6, (gpid, size)
        place = dict(
            place=[x, y, -z],
            facing=mirrored(straight @ scene.rotation(gpid)),
            scale=float(size[0]) if has_size or gpid != root else 1.0,
        )
        for kind, pid in scene.parts_of(gpid):
            if kind == "ParticleSystem":
                found, into = read_system(store, scene, gpid, scene.tree(pid)), effect["systems"]
            elif kind == "TrailRenderer":
                found, into = read_trail(store, scene, scene.tree(pid)), effect["trails"]
            else:
                continue
            if found:
                into.append(place | found)
    return effect
