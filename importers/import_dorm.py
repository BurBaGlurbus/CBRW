"""Convert the supplied winter Dorm scene to world-space render batches and collision shapes."""
import json
import sys
from collections import defaultdict
from functools import cache
from pathlib import Path

import numpy as np
import UnityPy
from PIL import Image
from UnityPy.helpers.MeshHelper import MeshHandler

from unity_assets import BankLoader, Scene, Scripts, mat_quat, turn_of

# `FORMAT` in `source/world/dorm/mod.rs`: older files are imported again.
FORMAT = 1

source, dest = map(Path, sys.argv[1:])
dest.mkdir(exist_ok=True, parents=True)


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


@cache
def material(file, key):
    obj = files[file][key]
    settings = obj.read_typetree()["m_SavedProperties"]
    colors = dict(settings["m_Colors"])
    def rgb(k, default):
        return [colors[k][c] for c in "rgb"] if k in colors else [default]*3
    tex = dict(settings["m_TexEnvs"]).get("_MainTex", {})
    scale = tex.get("m_Scale", {"x":1, "y":1})
    values = dict(settings["m_Floats"])
    info = dict(name=obj.peek_name(), color=rgb("_Color", 1), glow=rgb("_EmissionColor", 0),
                gloss=values.get("_Glossiness", 0), metallic=values.get("_Metallic", 0),
                bump=values.get("_BumpScale", 1), parallax=values.get("_Parallax", 0),
                ao=values.get("_OcclusionStrength", 1), specular=values.get("_SpecularHighlights", 1))
    return info, [scale["x"],scale["y"]]


@cache
def export_map(bank, key):
    pixels = files[bank][key].read().image.convert("RGBA")
    descriptor = [key, *pixels.size]
    with (dest / f"{key}.rgba").open("wb") as output:
        while True:
            output.write(pixels.tobytes())
            if pixels.size == (1, 1):
                return descriptor
            pixels = pixels.resize(tuple(max(1, n//2) for n in pixels.size), Image.Resampling.BOX)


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
        fid = ptr.file_id, ptr.path_id
        tris = parts[batch.firstSubMesh + idx]
        if not len(tris):
            continue
        inds = tris[:, ::-1].flatten() if np.linalg.det(mat[:3,:3]) < 0 else tris.flatten()
        pos = positions(mat, np.asarray(mesh.m_Vertices)[inds])
        norm = np.asarray(mesh.m_Normals)[inds,:3] @ np.linalg.inv(mat[:3,:3])
        norm /= np.maximum(np.linalg.norm(norm, axis=1, keepdims=True), 1e-8)
        uv = np.asarray(mesh.m_UV0)[inds,:2] * material(*fid)[1] if mesh.m_UV0 is not None and len(mesh.m_UV0) else np.zeros((len(inds),2))
        uv[:,1] = 1 - uv[:,1]
        groups[fid, role, usable].append(np.hstack([pos,norm,uv]))

def shade_room(vertices, key):
    """Subdivide long planar faces for soft indirect shading, leaving collision meshes untouched."""
    if key not in ((2, 28), (2, 32), (2, 33)):
        return np.column_stack((vertices, np.ones(len(vertices))))
    pending = vertices.reshape(-1, 3, 8)
    finished = []
    while len(pending):
        lengths = np.linalg.norm(np.roll(pending[:,:,:3], -1, axis=1)-pending[:,:,:3], axis=2)
        split = lengths.max(axis=1) > (1.2 if key == (2,32) else 1.8)
        finished.append(pending[~split])
        edges = lengths[split].argmax(axis=1)
        a,b,c = (pending[split][np.arange(len(edges)), (edges+i)%3] for i in range(3))
        mid = (a+b)*0.5
        pending = np.concatenate([np.stack([a,mid,c],1), np.stack([mid,b,c],1)])
    verts = np.concatenate(finished).reshape(-1,8)
    x,y,z,nx,ny,nz = verts[:,:6].T
    shade = np.ones(len(x))
    # Attenuate indirect light near the intersections with adjacent surfaces.
    for distance, normal in [(49-abs(x),nx),(47.5-abs(z),nz),(30-y,ny),(y+20,ny)]:
        shade *= 1-0.34*np.exp(-np.maximum(distance,0)/2.6)*(1-abs(normal))
    if key == (2,33):
        # Broad ceiling junctions occlude the skylight on both adjoining faces.
        edge = np.minimum(49-abs(x),47.5-abs(z))
        shade *= 1-.52*np.exp(-np.maximum(edge+30-y,0)/4.5)
    if key == (2,28):
        # Light reaching the end of the tunnel is blocked by the arch.
        depth = np.clip((-31.5-z)/15,0,1)
        shade *= 1-.30*depth*np.clip((16-abs(x))/2,0,1)
        # Diffuse bounce from the broad white entrance and the two side bays.
        side_bounce = abs(nx)*np.exp(-((abs(x)-49)**2+(z+25)**2)/280)
        jamb_bounce = abs(nx)*np.exp(-((abs(x)-18)**2+(z+29)**2)/12)
        shade *= 1+.49*side_bounce + .19*jamb_bounce
    if key == (2,32):
        # The recessed entrance sits behind the front wall at Z = -31.5.
        # Account for the wall and overhanging display on the floor in front.
        entrance = np.maximum(abs(x)-18,0)**2 + (z+31.5)**2
        shade *= 1-.15*np.exp(-entrance/150)
        shade *= 1-.25*np.exp(-((x-1)**2+(z+13.86)**2)/2)
        # The tree, gifts and bottom bunks block the broad overhead light.
        shade *= 1-0.20*np.exp(-((x+.2)**2+(z-7.32)**2)/20)
        # Accumulate overlapping bunks as a single occluder. Only the lowest
        # tier blocks the overhead light from reaching the floor.
        bunk_shadow = np.zeros_like(x)
        for box in components("BoxCollider"):
            name = level[owner(box)].peek_name()
            if not name.startswith(("Beds","Present")):
                continue
            mat = mirror @ world(owner(box))[0]
            cx,cy,cz = positions(mat, xyz(box.m_Center))
            w,h,d = abs(mat[:3,:3]) @ xyz(box.m_Size)
            if name == "Present":
                shade *= 1-.12*np.exp(-((x-cx)**2+(z-cz)**2)/1.1)
                continue
            if cy > -15 or h > 1.5:
                continue
            dx = np.maximum(abs(x-cx)-w*.5,0)
            dz = np.maximum(abs(z-cz)-d*.5,0)
            bunk_shadow = np.maximum(bunk_shadow,np.exp(-(dx*dx+dz*dz)/1.65))
        shade *= 1-.42*bunk_shadow
        for pile in components("SphereCollider"):
            if level[owner(pile)].peek_name().startswith("SnowballPile"):
                cx,_,cz = positions(mirror @ world(owner(pile))[0],xyz(pile.m_Center))
                shade *= 1-.39*np.exp(-((x-cx)**2+(z-cz)**2)/1.35)
    return np.column_stack((verts,shade))

scene = dict(batches=[], boxes=[], triangles=[])
with (dest / "vertices.bin").open("wb") as out:
    for (fid, role, usable), chunks in groups.items():
        verts = shade_room(np.concatenate(chunks),fid).astype("<f4")
        verts.tofile(out)
        info = dict(material(*fid)[0], count=len(verts), role=role)
        if usable:
            place = pose(usable)
            info["object"] = dict(id=numbers[usable], position=place[:3,3].tolist(),
                                  rotation=mat_quat(place[:3,:3]))
        # Winter Dorm surface materials in sharedassets2 reference local maps
        # and snow maps in sharedassets0 (external file slot 5).
        if fid[0] == 2 and 28 <= fid[1] <= 33:
            slots = {"_MainTex":"texture", "_BumpMap":"normal",
                     "_OcclusionMap":"occlusion", "_ParallaxMap":"height"}
            for slot, env in files[2][fid[1]].read_typetree()["m_SavedProperties"]["m_TexEnvs"]:
                ptr = env["m_Texture"]
                if slot in slots and ptr["m_PathID"]:
                    bank = {0:2, 5:3}[ptr["m_FileID"]]
                    info[slots[slot]] = export_map(bank, ptr["m_PathID"])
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
print("Dorm",len(groups),"materials",len(scene["boxes"]),"primitive colliders",len(scene["triangles"]),"mesh colliders")
tmp = dest / "scene.tmp"
tmp.write_text(json.dumps({"format": FORMAT, **scene}, allow_nan=False))
tmp.replace(dest / "scene.json")



