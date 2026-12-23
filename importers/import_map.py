"""Universal Crab Game map importer: converts any playable levelN into render batches,
physics colliders, surface tags (Ice / LightIce / Water / Ladder), lights, spawn points and
what the rules of online games need (`map_rules.py`)."""
import json
import sys
from collections import defaultdict
from pathlib import Path

import numpy as np
import UnityPy

from map_air import read_air
from map_canvases import read_canvases
from map_grass import grass_of
from map_rules import MapRules
from map_screens import read_screens
from map_sky import sky_of
from map_sounds import map_sounds
from unity_assets import MIRROR, Assets, BankLoader, Scene, mat_quat, tiled, turn_of, xyz

# Raised whenever the files under `target/maps` get another content or form.
FORMAT = 16


def build_catalog(source: Path):
    ggm = UnityPy.load(str(source / "globalgamemanagers"))
    scenes = []
    for o in ggm.objects:
        if o.type.name == "BuildSettings":
            scenes = o.read_typetree()["scenes"]
            break
    catalog = []
    for idx in range(2, len(scenes)):
        if idx == 55:  # WinScreen
            continue
        sc = scenes[idx]
        if not (source / f"level{idx}").exists():
            continue
        name = sc.split("/")[-1].replace(".unity", "")
        parts = sc.split("/")
        if "Playable Maps" in parts and len(parts) >= 5:
            cat = parts[-2]
        elif "Other" in parts:
            cat = "Other"
        else:
            cat = "General"
        catalog.append({"id": idx, "name": name, "category": cat, "scene": sc})
    return catalog


def read_tags(source: Path):
    ggm = UnityPy.load(str(source / "globalgamemanagers"))
    tags = {}
    for o in ggm.objects:
        if o.type.name == "TagManager":
            tt = o.read_typetree()
            for idx, name in enumerate(tt.get("tags", [])):
                tags[20000 + idx] = name
            break
    return tags


class Batches:
    """Triangles with the same material and the same moving part, joined for drawing."""

    def __init__(self, assets):
        self.assets = assets
        self.groups = defaultdict(list)
        self.infos = {}
        self.mins = []
        self.maxs = []

    def add(
        self, bank_key, renderer, geometry, matrix, part=None, paint=None, scroll_of=None, usable=False
    ):
        if geometry is None:
            return
        verts, norms, uvs, parts = geometry
        det = np.linalg.det(matrix[:3, :3])
        if abs(det) < 1e-10:
            return
        inv_mat3 = np.linalg.inv(matrix[:3, :3])
        first = renderer["m_StaticBatchInfo"]["firstSubMesh"]
        for idx, ptr in enumerate(renderer["m_Materials"]):
            sub_idx = first + idx
            if sub_idx >= len(parts):
                continue
            tris = parts[sub_idx]
            if not len(tris):
                continue
            inds = tris[:, ::-1].flatten() if det < 0 else tris.flatten()
            if inds.max() >= len(verts):
                continue
            pos = verts[inds] @ matrix[:3, :3].T + matrix[:3, 3]
            nrm = norms[inds] @ inv_mat3
            nrm = nrm / np.maximum(np.linalg.norm(nrm, axis=1, keepdims=True), 1e-8)
            material = paint or (bank_key, ptr["m_FileID"], ptr["m_PathID"])
            info, tiling = self.assets.material(*material)
            scroll = scroll_of(idx) if scroll_of else None
            # The shaders that light does not matter to have no pass for shadows.
            has_shadow = bool(renderer["m_CastShadows"]) and not info.get("unlit")
            key = (part, *material, scroll is not None, usable, has_shadow)
            if key not in self.infos:
                self.infos[key] = dict(info)
                if part is not None:
                    self.infos[key]["part"] = part
                if scroll is not None:
                    self.infos[key]["scroll"] = scroll
                if usable:
                    self.infos[key]["usable"] = True
                if not has_shadow:
                    self.infos[key]["shadowless"] = True
            uv = tiled(uvs[inds], tiling)
            self.groups[key].append(np.hstack([pos, nrm, uv]).astype(np.float32))
            if part is None:
                self.mins.append(pos.min(axis=0))
                self.maxs.append(pos.max(axis=0))

    def number_of(self, material):
        """The first batch with a material."""
        numbers = (number for number, key in enumerate(self.groups) if key[1:4] == material)
        return next(numbers, None)

    def write(self):
        """The descriptions of the batches and their vertices, in the same order."""
        batches = []
        vertex_chunks = []
        for key, chunks in self.groups.items():
            data = np.vstack(chunks)
            batches.append({**self.infos[key], "count": int(len(data))})
            vertex_chunks.append(data)
        vertices = np.vstack(vertex_chunks) if vertex_chunks else np.empty((0, 8), dtype=np.float32)
        return batches, vertices


def render_batches(assets, rules):
    batches = Batches(assets)
    for scene, renderer, renderer_pid, gpid, part, matrix in rules.components("MeshRenderer"):
        if scene.tree(gpid)["m_Layer"] == 5:  # UI layer
            continue
        if renderer["m_StaticBatchInfo"]["subMeshCount"]:
            # The vertices of batched objects already stand in the world.
            matrix = rules.to_part(part) @ MIRROR
        batches.add(
            scene.key,
            renderer,
            assets.shown_geometry(scene, gpid) or rules.made_geometry(part),
            matrix,
            part,
            rules.paint_of(part),
            lambda material, pid=renderer_pid: rules.scroll_of(pid, material),
            rules.is_usable(scene, gpid),
        )
    for scene, renderer, _, _, part, _ in rules.components("SkinnedMeshRenderer"):
        # The bones have already carried the vertices into the world.
        geometry = assets.posed_geometry(scene, renderer)
        batches.add(scene.key, renderer, geometry, rules.to_part(part) @ MIRROR, part)
    return batches


# Layers that stop a player, from the collision matrix in `globalgamemanagers`: the player's
# layer 8 meets 6 Ground, 7 Object and 14 DetectPlayer (the net of the Dodgeball maps). It
# passes through 0 Default, 9 Interact (snow piles) and 16 GroundOnly.
SOLID_LAYERS = (6, 7, 14)
# Thrown snowballs and bullets fly through this one.
FENCE_LAYER = 14


def classify_collider(go, tag, is_trigger, movement):
    """Kind of a collider for the player's physics, and whether it only notices players."""
    # Crab Game TagManager layers:
    # 0=Default, 4=Water, 6=Ground, 7=Object, 8=Player, 9=Interact,
    # 11=PP, 13=Hurtbox (includes UnderwaterZone & SafeZone), 14=DetectPlayer (Ladders), 16=GroundOnly
    if is_trigger:
        return movement, True
    if go["m_Layer"] not in SOLID_LAYERS:
        return None, True
    if tag == "Ice":
        return "ice", False
    if tag == "IceButNotThatIcy":
        return "light_ice", False
    return "solid", False


def ladder(common, matrix, corners):
    """The controller asks a ladder for its origin and its front (`RefreshLadder` `0x17C0970`),
    so its body stands where the object stands, and the shape is relative to that."""
    rotation = turn_of(matrix)
    points = np.unique(np.round(corners @ matrix[:3, :3].T @ rotation, 5), axis=0)
    return {
        "shape": "hull",
        **common,
        "pos": matrix[:3, 3].tolist(),
        "rot": mat_quat(rotation),
        "points": points.tolist(),
    }


def physics_colliders(assets, rules, tags, drawn):
    """Box, Sphere, Capsule and Mesh colliders with their surface tags."""
    colliders = []
    collider_tris = []

    def look_of(scene, gpid, part):
        """What a hit breaks out of a surface looks like it (`BulletHit.SetHit` `0x173C8E0`):
        the number of a batch with the first material of the object itself."""
        for kind, pid in scene.parts_of(gpid):
            if kind in ("MeshRenderer", "SkinnedMeshRenderer"):
                pointers = [(m["m_FileID"], m["m_PathID"]) for m in scene.tree(pid)["m_Materials"]]
                material = rules.paint_of(part) or (scene.key, *pointers[0]) if pointers else None
                return drawn.number_of(material)
        return None

    def wanted(kind):
        for scene, collider, _, gpid, part, matrix in rules.components(kind):
            solid = rules.solid_pane(part) if part is not None else None
            if solid is not None:
                # A pane is only a trigger, but the piece that replaces it carries players.
                bank, prefab = solid
                go, trigger = prefab.read_typetree(), False
            else:
                go, trigger = scene.tree(gpid), bool(collider.get("m_IsTrigger", 0))
            surface, is_sensor = classify_collider(
                go, tags.get(go["m_Tag"], ""), trigger, rules.movement_of(scene, gpid)
            )
            if surface is None:
                continue
            common = {"kind": surface, "sensor": is_sensor, **rules.traits_of(scene, gpid)}
            if go["m_Layer"] == FENCE_LAYER and not is_sensor:
                common["fence"] = True
            if part is not None:
                common["part"] = part
            look = None if is_sensor else look_of(scene, gpid, part)
            if look is not None:
                common["look"] = look
            yield scene, collider, matrix, common

    for _, c, mat, common in wanted("BoxCollider"):
        scale = np.linalg.norm(mat[:3, :3], axis=0)
        if np.any(scale < 1e-5):
            continue
        if common["kind"] == "ladder":
            corners = np.array([[x, y, z] for x in (-1, 1) for y in (-1, 1) for z in (-1, 1)])
            corners = xyz(c["m_Center"]) + 0.5 * corners * xyz(c["m_Size"])
            colliders.append(ladder(common, mat, corners))
            continue
        center = mat[:3, :3] @ xyz(c["m_Center"]) + mat[:3, 3]
        size = xyz(c["m_Size"]) * scale
        colliders.append(
            {
                "shape": "box",
                **common,
                "pos": center.tolist(),
                "rot": mat_quat(turn_of(mat)),
                "size": np.abs(size).tolist(),
            }
        )

    for _, c, mat, common in wanted("SphereCollider"):
        scale = float(np.max(np.linalg.norm(mat[:3, :3], axis=0)))
        center = mat[:3, :3] @ xyz(c["m_Center"]) + mat[:3, 3]
        r = abs(float(c["m_Radius"])) * scale
        if r > 1e-4:
            colliders.append({"shape": "sphere", **common, "pos": center.tolist(), "radius": r})

    for _, c, mat, common in wanted("CapsuleCollider"):
        scale = np.linalg.norm(mat[:3, :3], axis=0)
        if np.any(scale < 1e-5):
            continue
        center = mat[:3, :3] @ xyz(c["m_Center"]) + mat[:3, 3]
        direction = int(c.get("m_Direction", 1))
        rad_axes = [i for i in range(3) if i != direction]
        r = abs(float(c["m_Radius"])) * float(max(scale[rad_axes[0]], scale[rad_axes[1]]))
        h = max(0.0, abs(float(c["m_Height"])) * float(scale[direction]) - 2.0 * r)
        colliders.append(
            {
                "shape": "capsule",
                **common,
                "pos": center.tolist(),
                "rot": mat_quat(turn_of(mat)),
                "radius": max(r, 0.05),
                "length": h,
                "dir": direction,
            }
        )

    for scene, c, mat, common in wanted("MeshCollider"):
        ref = c.get("m_Mesh", {})
        if not ref or not ref.get("m_PathID"):
            continue
        geo = assets.geometry(scene.key, ref["m_FileID"], ref["m_PathID"])
        if geo is None:
            continue
        verts, _, _, parts = geo
        det = np.linalg.det(mat[:3, :3])
        if abs(det) < 1e-10:
            continue
        if common["kind"] == "ladder":
            colliders.append(ladder(common, mat, verts))
        if common["sensor"]:
            continue
        all_tris = [t for t in parts if len(t)]
        if not all_tris:
            continue
        tris = np.vstack(all_tris)
        inds = tris[:, ::-1].flatten() if det < 0 else tris.flatten()
        if inds.max() >= len(verts):
            continue
        pts = (verts[inds] @ mat[:3, :3].T + mat[:3, 3]).astype(np.float32)
        colliders.append(
            {
                "shape": "mesh",
                **common,
                "offset": sum(len(x) for x in collider_tris),
                "count": int(len(pts)),
            }
        )
        collider_tris.append(pts)

    points = np.vstack(collider_tris) if collider_tris else np.empty((0, 3), dtype=np.float32)
    return colliders, points


def scene_lights(scene, slab_sun):
    """All lights that shine. The slab of Death From Above fades the shadows of `slab_sun` in
    when it comes down."""
    lights = []
    for pid in scene.all("Light"):
        l = scene.tree(pid)
        if not l["m_Enabled"]:
            continue
        matrix, active = scene.world(l["m_GameObject"]["m_PathID"])
        if not active:
            continue
        mat = MIRROR @ matrix
        col = l["m_Color"]
        # Unity Light.m_Type: 0=Spot, 1=Directional, 2=Point
        ltype = int(l["m_Type"])
        fwd = mat[:3, :3] @ np.array([0.0, 0.0, 1.0])
        n = np.linalg.norm(fwd)
        fwd = (fwd / n) if n > 1e-6 else np.array([0.0, -1.0, 0.0])
        shadows = l["m_Shadows"]
        lights.append(
            {
                "type": ltype,
                "pos": mat[:3, 3].tolist(),
                "dir": fwd.tolist(),
                "color": [float(col["r"]), float(col["g"]), float(col["b"])],
                "intensity": float(l["m_Intensity"]),
                "range": float(l["m_Range"]),
                # How much of its light a shadow takes away.
                "shadow": float(shadows["m_Strength"]) if shadows["m_Type"] else 0.0,
                "is_soft": shadows["m_Type"] == 2,
                "below_slab": pid == slab_sun,
            }
        )
    return lights


def environment(scene):
    """Ambient light and fog."""
    ambient = [0.55, 0.62, 0.72]
    fog = None
    for rs in scene.trees("RenderSettings"):
        ac = rs.get("m_AmbientSkyColor") or rs.get("m_AmbientLight")
        if ac:
            ambient = [float(ac["r"]), float(ac["g"]), float(ac["b"])]
        if rs.get("m_Fog"):
            fc = rs["m_FogColor"]
            fog = {
                "color": [float(fc["r"]), float(fc["g"]), float(fc["b"])],
                "density": float(rs.get("m_FogDensity", 0.01)),
                "mode": int(rs.get("m_FogMode", 3)),
                "start": float(rs.get("m_LinearFogStart", 0.0)),
                "end": float(rs.get("m_LinearFogEnd", 300.0)),
            }
    return ambient, fog


def explorer_spawn(scene, batches):
    """Where the map explorer starts: SpawnZone(Clone) / SpawnZone / fallback over geometry."""
    for gpid in scene.all("GameObject"):
        nlow = scene.tree(gpid)["m_Name"].lower()
        if "spawnzone" in nlow or nlow == "spawn":
            mat, active = scene.world(gpid)
            if active:
                sp = (MIRROR @ mat)[:3, 3]
                return [float(sp[0]), float(sp[1]) + 2.5, float(sp[2])]
    if batches.mins:
        bmin = np.min(batches.mins, axis=0)
        bmax = np.max(batches.maxs, axis=0)
        mid = 0.5 * (bmin + bmax)
        return [float(mid[0]), float(bmax[1]) + 3.0, float(mid[2])]
    return [0.0, 5.0, 0.0]


def write_file(path: Path, content: bytes):
    """Nobody ever sees a half written file."""
    tmp = path.with_suffix(".tmp")
    tmp.write_bytes(content)
    tmp.replace(path)


def import_level(source: Path, level_id: int, maps_root: Path):
    dest = maps_root / f"level{level_id}"
    tex_root = maps_root / "textures"
    dest.mkdir(parents=True, exist_ok=True)
    tex_root.mkdir(parents=True, exist_ok=True)

    catalog = {m["id"]: m for m in build_catalog(source)}
    meta = catalog.get(level_id, {"id": level_id, "name": f"Level {level_id}", "category": "General"})

    loader = BankLoader(source)
    assets = Assets(loader, tex_root)
    scene = Scene(loader, loader.load_file(source / f"level{level_id}"))
    rules = MapRules(scene, assets)

    drawn = render_batches(assets, rules)
    colliders, points = physics_colliders(assets, rules, read_tags(source), drawn)
    lights = scene_lights(scene, getattr(rules, "slab_sun", None))
    ambient, fog = environment(scene)
    spawn = explorer_spawn(scene, drawn)
    batches, vertices = drawn.write()
    grass = None
    for gpid in rules.owners_of("GeometryGrassPainter"):
        grass, tufts = grass_of(scene, gpid)
        write_file(dest / "grass.bin", tufts.tobytes())

    write_file(dest / "vertices.bin", vertices.tobytes())
    write_file(dest / "colliders.bin", points.tobytes())
    scene_data = {
        "format": FORMAT,
        "id": level_id,
        "name": meta["name"],
        "category": meta["category"],
        "spawn": spawn,
        "ambient": ambient,
        "sky": sky_of(scene, assets),
        "fog": fog,
        "lights": lights,
        # Shadows reach farther here, whatever the player has set.
        "far_shadows": bool(rules.owners_of("OverrideShadowSettings")),
        "grass": grass,
        "batches": batches,
        "colliders": colliders,
        "parts": rules.parts,
        "network": rules.facts(),
        "air": read_air(assets, scene, rules.scripts),
        "canvases": read_canvases(scene, rules),
        "screens": read_screens(source, scene, rules, lambda name, data: write_file(dest / name, data)),
        "sounds": map_sounds(source, rules, maps_root / "sounds"),
    }
    write_file(dest / "scene.json", json.dumps(scene_data, allow_nan=False).encode())
    print(
        f"Map level{level_id} ({meta['name']}): "
        f"{len(batches)} batches ({len(vertices)} verts), {len(colliders)} colliders, "
        f"{len(lights)} lights, {len(rules.parts)} parts, spawn={[round(x, 2) for x in spawn]}",
        flush=True,
    )


def is_imported(maps_root: Path, level_id: int):
    manifest = maps_root / f"level{level_id}" / "scene.json"
    try:
        return json.loads(manifest.read_text()).get("format") == FORMAT
    except (OSError, ValueError):
        return False


def main():
    args = sys.argv[1:]
    if not args:
        sys.exit(
            "Usage: import_map.py --list <data> <catalog.json> | "
            "<data> <level_id|--all|--missing> <maps_root>"
        )
    if args[0] == "--list":
        source, out = Path(args[1]), Path(args[2])
        out.parent.mkdir(parents=True, exist_ok=True)
        cat = build_catalog(source)
        write_file(out, json.dumps(cat, indent=2).encode())
        print(f"Wrote {len(cat)} maps to {out}")
        return
    source, target, maps_root = Path(args[0]), args[1], Path(args[2])
    if target in ("--all", "--missing"):
        cat = build_catalog(source)
        maps_root.mkdir(parents=True, exist_ok=True)
        write_file(maps_root / "catalog.json", json.dumps(cat, indent=2).encode())
        for m in cat:
            if target == "--all" or not is_imported(maps_root, m["id"]):
                import_level(source, m["id"], maps_root)
    else:
        import_level(source, int(target), maps_root)


if __name__ == "__main__":
    main()
