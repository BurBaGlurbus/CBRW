"""Convert the supplied winter Dorm scene to world-space render batches and collision shapes."""
import json
import sys
from collections import defaultdict
from functools import cache
from pathlib import Path

import numpy as np
import UnityPy
from UnityPy.helpers.MeshHelper import MeshHandler

from unity_assets import Assets, BankLoader, Scene, Scripts, mat_quat, tiled, turn_of

# `FORMAT` in `source/world/dorm/mod.rs`: older files are imported again.
FORMAT = 2

source, dest = map(Path, sys.argv[1:])
textures = dest / "textures"
textures.mkdir(exist_ok=True, parents=True)


def objects(name):
    return {o.path_id: o for o in UnityPy.load(str(source / name)).objects}


level = objects("level2")
files = {0: level, 2: objects("sharedassets2.assets"), 3: objects("sharedassets0.assets")}
mirror = np.diag([1., 1., -1., 1.])
# Players meet Ground, Object and DetectPlayer (`SOLID_LAYERS` of `import_map.py`). They walk
# through the snow piles, which are on the layer Interact.
SOLID_LAYERS = (6, 7, 14)


def components(kind):
    return [o.read() for o in level.values() if o.type.name == kind]


def xyz(v):
    return np.array([v.x, v.y, v.z])


def owner(obj):
    return obj.m_GameObject.path_id


def switched_objects(dorm, scripts):
    """What the rounds in the dorm switch on and off: the lamps, which all go out in Lights Out
    (`LightsManager.lights`), the ready button, which is away there (`Dorm.button`), and the
    clock, which is only there (`Dorm.lightsObjects`). Everything else belongs to the room."""
    roles = {}

    def mark(role, pointers):
        for _, key in pointers:
            roles.update(dict.fromkeys(dorm.family(key), role))

    for _, _, fields in scripts.of("LightsManager"):
        mark("lamp", fields.pointers())
    for _, _, fields in scripts.of("Dorm"):
        fields.pointers()  # `lobbyObjects`: the board and the button are on in the file.
        mark("clock", fields.pointers())
        mark("button", [fields.pointer()])
    return roles


def usable_objects(scripts):
    """The snow piles and the ready button have numbers that all computers know."""
    return {
        key: fields.int()
        for name in ("LobbyReadyInteract", "SnowballPile")
        for _, key, fields in scripts.of(name)
    }


loader = BankLoader(source)
assets = Assets(loader, textures)
dorm = Scene(loader, loader.load_file(source / "level2"))
scripts = Scripts(dorm)
roles = switched_objects(dorm, scripts)
numbers = usable_objects(scripts)
transforms = {owner(t): t for t in components("Transform")}
filters = {owner(f): f.m_Mesh for f in components("MeshFilter")}


@cache
def world(key):
    t = transforms[key]
    q = t.m_LocalRotation
    x, y, z, w = q.x, q.y, q.z, q.w
    rot = np.array([[1-2*(y*y+z*z), 2*(x*y-z*w), 2*(x*z+y*w)],
                    [2*(x*y+z*w), 1-2*(x*x+z*z), 2*(y*z-x*w)],
                    [2*(x*z-y*w), 2*(y*z+x*w), 1-2*(x*x+y*y)]])
    mat = np.eye(4)
    mat[:3, :3] = rot * xyz(t.m_LocalScale)
    mat[:3, 3] = xyz(t.m_LocalPosition)
    active = level[key].read().m_IsActive
    if t.m_Father.path_id:
        parent, enabled = world(owner(level[t.m_Father.path_id].read()))
        mat = parent @ mat
        active &= enabled
    return mat, active


def pose(key):
    """Where an object stands in Bevy's axes, without its size."""
    matrix = mirror @ world(key)[0]
    rigid = np.eye(4)
    rigid[:3,:3] = turn_of(matrix)
    rigid[:3,3] = matrix[:3,3]
    return rigid


@cache
def geometry(file, key):
    mesh = MeshHandler(files[file][key].read())
    mesh.process()
    mesh.m_Vertices = np.array(mesh.m_Vertices)
    mesh.m_Normals = np.array(mesh.m_Normals)
    if mesh.m_UV0: mesh.m_UV0 = np.array(mesh.m_UV0)
    return mesh, [np.array(tris, dtype=int).reshape(-1, 3) for tris in mesh.get_triangles()]


def positions(mat, verts):
    return np.asarray(verts) @ mat[:3, :3].T + mat[:3, 3]


groups = defaultdict(list)
for r in components("MeshRenderer") + components("SkinnedMeshRenderer"):
    matrix, active = world(owner(r))
    role = roles.get(owner(r), "room")
    if not (active or role == "clock") or not r.m_Enabled:
        continue
    batch = r.m_StaticBatchInfo
    mat = mirror if batch.subMeshCount else mirror @ matrix
    # What players can use moves and gets an outline, so it is drawn on its own.
    usable = owner(r) if owner(r) in numbers else None
    if usable:
        mat = np.linalg.inv(pose(usable)) @ mat
    ref = filters.get(owner(r)) or r.m_Mesh
    mesh, parts = geometry(ref.file_id, ref.path_id)
    for idx, ptr in enumerate(r.m_Materials):
        material = ptr.file_id, ptr.path_id
        tris = parts[batch.firstSubMesh + idx]
        if not len(tris):
            continue
        inds = tris[:, ::-1].flatten() if np.linalg.det(mat[:3,:3]) < 0 else tris.flatten()
        pos = positions(mat, np.asarray(mesh.m_Vertices)[inds])
        norm = np.asarray(mesh.m_Normals)[inds,:3] @ np.linalg.inv(mat[:3,:3])
        norm /= np.maximum(np.linalg.norm(norm, axis=1, keepdims=True), 1e-8)
        if mesh.m_UV0 is not None and len(mesh.m_UV0):
            uv = tiled(np.asarray(mesh.m_UV0)[inds,:2], assets.material(dorm.key, *material)[1])
        else:
            uv = np.zeros((len(inds),2))
        groups[material, role, usable].append(np.hstack([pos,norm,uv]))

scene = dict(batches=[], boxes=[], triangles=[])
with (dest / "vertices.bin").open("wb") as out:
    for (material, role, usable), chunks in groups.items():
        verts = np.concatenate(chunks).astype("<f4")
        verts.tofile(out)
        info = dict(assets.material(dorm.key, *material)[0], count=len(verts), role=role)
        if usable:
            place = pose(usable)
            info["object"] = dict(id=numbers[usable], position=place[:3,3].tolist(),
                                  rotation=mat_quat(place[:3,:3]))
        scene["batches"].append(info)

for r in components("MeshCollider") + components("BoxCollider") + components("SphereCollider"):
    matrix, active = world(owner(r))
    name = level[owner(r)].peek_name()
    if not active or not r.m_Enabled or (r.m_IsTrigger and name != "Ladder"):
        continue
    is_pile = name.startswith("SnowballPile")
    if level[owner(r)].read().m_Layer not in SOLID_LAYERS and not is_pile:
        continue
    mat = mirror @ matrix
    role = roles.get(owner(r), "room")
    if hasattr(r, "m_Mesh"):
        mesh, parts = geometry(r.m_Mesh.file_id, r.m_Mesh.path_id)
        verts = positions(mat, mesh.m_Vertices)
        tris = np.concatenate(parts)
        if np.linalg.det(mat[:3,:3]) < 0:
            tris = tris[:,::-1]
        scene["triangles"].append(dict(name=name, role=role, vertices=verts.tolist(), indices=tris.tolist()))
    else:
        basis = (mat @ mirror)[:3,:3]
        scales = np.linalg.norm(basis, axis=0)
        sphere = hasattr(r, "m_Radius")
        size = np.repeat(2*r.m_Radius*max(scales),3) if sphere else xyz(r.m_Size)*scales
        scene["boxes"].append(dict(name=name, role=role, center=positions(mat, xyz(r.m_Center)).tolist(),
                                   axes=(basis/scales).T.tolist(), size=size.tolist(), sphere=sphere))

if sum(b["name"]=="Ladder" for b in scene["boxes"]) != 39 or not any(t["name"]=="Map" for t in scene["triangles"]):
    raise ValueError("Expected winter Dorm level2")
# Keep the game's original alpha masks. The HUD samples these distance fields
# at runtime, independently of the resolution of the 3D view.
for bank, key, expected, filename in [
    (files[2], 51, "Jeff_good", "portrait"),
    (objects("resources.assets"), 112, "Snowball_icon", "snowball"),
    (files[3], 402, "AtkinsonHyperlegible-Regular SDF Atlas", "atkinson"),
    (files[3], 126, "ShareTechMono-Regular SDF Atlas", "mono"),
]:
    texture = bank[key].read()
    if texture.m_Name != expected or texture.image.size != (512,512):
        raise ValueError(f"Unsupported HUD texture {expected}")
    (dest / f"{filename}.rgba").write_bytes(texture.image.convert("RGBA").tobytes())
# The first format had the textures of the room here.
for old in dest.glob("[0-9]*.rgba"):
    old.unlink()
print("Dorm",len(groups),"materials",len(scene["boxes"]),"primitive colliders",len(scene["triangles"]),"mesh colliders")
tmp = dest / "scene.tmp"
tmp.write_text(json.dumps({"format": FORMAT, **scene}, allow_nan=False))
tmp.replace(dest / "scene.json")



