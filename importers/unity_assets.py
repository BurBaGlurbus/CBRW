"""Reading Crab Game's Unity files: places, materials, textures, meshes and the fields of
scripts. Shared by the importers."""
import json
import math
import os
import struct
from functools import cache
from pathlib import Path

import numpy as np
import UnityPy
from PIL import Image
from UnityPy.helpers.MeshHelper import MeshHandler

# Unity is left-handed, Bevy right-handed: the world is mirrored in z.
MIRROR = np.diag([1.0, 1.0, -1.0, 1.0])


def xyz(v):
    if isinstance(v, dict):
        return np.array([float(v["x"]), float(v["y"]), float(v["z"])])
    return np.array([float(v.x), float(v.y), float(v.z)])


def quat_mat(q):
    x, y, z, w = float(q["x"]), float(q["y"]), float(q["z"]), float(q["w"])
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]
    )


def mat_quat(m):
    t = np.trace(m)
    if t > 0:
        s = math.sqrt(t + 1.0) * 2.0
        return [(m[2, 1] - m[1, 2]) / s, (m[0, 2] - m[2, 0]) / s, (m[1, 0] - m[0, 1]) / s, 0.25 * s]
    i = int(np.argmax(np.diag(m)))
    j, k = (i + 1) % 3, (i + 2) % 3
    s = math.sqrt(1.0 + m[i, i] - m[j, j] - m[k, k]) * 2.0
    q = [0.0, 0.0, 0.0, 0.0]
    q[i] = 0.25 * s
    q[3] = (m[k, j] - m[j, k]) / s
    q[j] = (m[i, j] + m[j, i]) / s
    q[k] = (m[i, k] + m[k, i]) / s
    return q


def turn_of(matrix):
    """The pure rotation of a matrix that may also stretch and mirror."""
    rot = matrix[:3, :3] / np.maximum(np.linalg.norm(matrix[:3, :3], axis=0), 1e-12)
    if np.linalg.det(rot) < 0:
        rot[:, 2] *= -1.0
    return rot


def resolve_external_path(source: Path, ext_path: str):
    low = ext_path.lower().replace("\\", "/")
    if "unity default resources" in low:
        p = source / "Resources" / "unity default resources"
        return p if p.exists() else None
    if "unity_builtin_extra" in low:
        p = source / "Resources" / "unity_builtin_extra"
        return p if p.exists() else None
    base = ext_path.replace("\\", "/").split("/")[-1]
    p = source / base
    return p if p.exists() else None


class BankLoader:
    def __init__(self, source: Path):
        self.source = source
        self._envs = {}
        self._objs = {}
        self._exts = {}

    def load_file(self, path: Path):
        key = str(path.resolve())
        if key not in self._objs:
            env = UnityPy.load(str(path))
            sf = next(iter(env.files.values()))
            self._envs[key] = env
            self._objs[key] = {o.path_id: o for o in env.objects}
            exts = {}
            for i, e in enumerate(sf.externals, start=1):
                ep = resolve_external_path(self.source, e.path)
                if ep is not None:
                    exts[i] = ep
            self._exts[key] = exts
        return key

    def objects(self, bank_key: str):
        return self._objs[bank_key]

    def external(self, bank_key: str, file_id: int):
        """The file behind a number, without opening it."""
        return self._exts[bank_key].get(file_id)

    def get_obj(self, bank_key: str, file_id: int, path_id: int):
        if not path_id:
            return None, None
        if file_id == 0:
            return bank_key, self._objs[bank_key].get(path_id)
        ext_path = self._exts[bank_key].get(file_id)
        if ext_path is None:
            return None, None
        ekey = self.load_file(ext_path)
        return ekey, self._objs[ekey].get(path_id)


def plain_material(name, rgb, alpha=1.0, glow=0.0):
    return dict(
        name=name,
        color=[*rgb, alpha],
        glow=[value * glow for value in rgb],
        gloss=0.0,
        metallic=0.0,
        bump=1.0,
        alpha_mode="blend" if alpha < 1.0 else "opaque",
        texture=None,
        normal=None,
    )


class Assets:
    """Materials, textures and meshes of all files, each converted once."""

    def __init__(self, loader: BankLoader, tex_root: Path):
        self.loader = loader
        self.tex_root = tex_root

    @cache
    def texture(self, bank_key, path_id):
        obj = self.loader.objects(bank_key).get(path_id)
        if obj is None or obj.type.name != "Texture2D":
            return None
        bank_tag = Path(bank_key).stem.replace(" ", "_")
        tex_id = f"{bank_tag}_{path_id}"
        tex_file = self.tex_root / f"{tex_id}.rgba"
        meta_file = self.tex_root / f"{tex_id}.json"
        if tex_file.exists() and meta_file.exists():
            info = json.loads(meta_file.read_text())
            return [tex_id, info["w"], info["h"]]
        try:
            pixels = obj.read().image.convert("RGBA").transpose(Image.FLIP_TOP_BOTTOM)
        except Exception:
            return None
        # Cap individual map textures at 1024px to keep multi-map exploration snappy
        if max(pixels.size) > 1024:
            scale = 1024 / max(pixels.size)
            pixels = pixels.resize(
                (max(1, int(pixels.width * scale)), max(1, int(pixels.height * scale))),
                Image.Resampling.BILINEAR,
            )
        w, h = pixels.size
        # Two importers can meet at a texture that their maps share.
        for file, content in [
            (tex_file, pixels.tobytes()),
            (meta_file, json.dumps({"w": w, "h": h}).encode()),
        ]:
            tmp = file.with_suffix(f"{file.suffix}.{os.getpid()}.tmp")
            tmp.write_bytes(content)
            tmp.replace(file)
        return [tex_id, w, h]

    @cache
    def material(self, bank_key, file_id, path_id):
        mkey, obj = self.loader.get_obj(bank_key, file_id, path_id)
        if obj is None or obj.type.name != "Material":
            return plain_material("Default", [0.8, 0.8, 0.8]), [1.0, 1.0]
        tt = obj.read_typetree()
        keywords = set(tt.get("m_ShaderKeywords", "").split())
        settings = tt["m_SavedProperties"]
        colors = dict(settings["m_Colors"])
        floats = dict(settings["m_Floats"])
        tex_envs = dict(settings["m_TexEnvs"])
        c = colors.get("_Color", {"r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0})
        color = [float(c["r"]), float(c["g"]), float(c["b"]), float(c.get("a", 1.0))]
        if "_Globalopacity" in floats and "_Maincolor" in colors:
            return self.wall_of_light(mkey, obj.peek_name(), colors, tex_envs["_Maintexture"])
        if "_DeepColor" in colors and "_ShallowColor" in colors:
            return self.liquid(obj.peek_name(), colors["_DeepColor"]), [1.0, 1.0]
        if "_EMISSION" in keywords and "_EmissionColor" in colors:
            ec = colors["_EmissionColor"]
            glow = [float(ec["r"]), float(ec["g"]), float(ec["b"])]
        else:
            glow = [0.0, 0.0, 0.0]

        mode = int(round(float(floats.get("_Mode", 0.0))))
        if "_ALPHABLEND_ON" in keywords or "_ALPHAPREMULTIPLY_ON" in keywords or mode >= 2 or color[3] < 0.98:
            alpha_mode = "blend"
        elif "_ALPHATEST_ON" in keywords or mode == 1:
            alpha_mode = "mask"
        else:
            alpha_mode = "opaque"

        main_env = tex_envs.get("_MainTex", {})
        scale = main_env.get("m_Scale", {"x": 1.0, "y": 1.0})
        uv_scale = [float(scale.get("x", 1.0)), float(scale.get("y", 1.0))]

        tex = None
        norm = None
        for slot, target in [("_MainTex", "tex"), ("_BumpMap", "norm")]:
            ptr = tex_envs.get(slot, {}).get("m_Texture", {})
            if ptr.get("m_PathID"):
                tkey, tobj = self.loader.get_obj(mkey, ptr["m_FileID"], ptr["m_PathID"])
                if tobj is not None:
                    res = self.texture(tkey, tobj.path_id)
                    if target == "tex":
                        tex = res
                    else:
                        norm = res

        return dict(
            name=obj.peek_name() or f"Mat_{path_id}",
            color=color,
            glow=glow,
            gloss=float(floats.get("_Glossiness", 0.0)),
            metallic=float(floats.get("_Metallic", 0.0)),
            bump=float(floats.get("_BumpScale", 1.0)),
            alpha_mode=alpha_mode,
            texture=tex,
            normal=norm,
        ), uv_scale

    def wall_of_light(self, bank_key, name, colors, pattern):
        """The shader "AdultLink/HoloShield", which `source/map/shield.wesl` repeats: a colour
        with a pattern that runs along, and another one where the surface is seen from the
        side. All other numbers of the game's four materials with it are the same."""
        main, edge = (
            [float(colors[slot][key]) for key in "rgb"] for slot in ("_Maincolor", "_Edgecolor")
        )
        pointer, scale = pattern["m_Texture"], pattern["m_Scale"]
        key, picture = self.loader.get_obj(bank_key, pointer["m_FileID"], pointer["m_PathID"])
        material = plain_material(name, main) | dict(
            alpha_mode="blend", edge=edge, texture=self.texture(key, picture.path_id)
        )
        return material, [float(scale["x"]), float(scale["y"])]

    @staticmethod
    def liquid(name, color):
        """Water and lava of the "Stylized/Water" shader, which light does not darken much.
        Its colours for shallow and for far places are left out."""
        return plain_material(name, [min(float(color[key]), 1.0) for key in "rgb"], glow=0.25)

    @cache
    def geometry(self, bank_key, file_id, path_id):
        """Vertices, normals, texture places and the triangles of each material."""
        _, obj = self.loader.get_obj(bank_key, file_id, path_id)
        if obj is None or obj.type.name != "Mesh":
            return None
        try:
            mesh = MeshHandler(obj.read())
            mesh.process()
        except Exception:
            return None
        if not mesh.m_Vertices:
            return None
        verts = np.array(mesh.m_Vertices, dtype=np.float64)
        if verts.ndim != 2 or not len(verts):
            return None
        if mesh.m_Normals and len(mesh.m_Normals) == len(verts):
            norms = np.array(mesh.m_Normals, dtype=np.float64)[:, :3]
        else:
            norms = np.tile(np.array([0.0, 1.0, 0.0]), (len(verts), 1))
        if mesh.m_UV0 and len(mesh.m_UV0) == len(verts):
            uvs = np.array(mesh.m_UV0, dtype=np.float64)[:, :2]
        else:
            uvs = np.zeros((len(verts), 2), dtype=np.float64)
        try:
            raw_tris = mesh.get_triangles()
        except Exception:
            return None
        parts = [np.array(t, dtype=np.int32).reshape(-1, 3) if len(t) else np.empty((0, 3), dtype=np.int32)
                 for t in raw_tris]
        return verts, norms, uvs, parts

    def shown_geometry(self, scene, gpid):
        """The shape of an object with a `MeshRenderer`."""
        ref = scene.mesh_ref(gpid)
        if ref and ref["m_PathID"]:
            return self.geometry(scene.key, ref["m_FileID"], ref["m_PathID"])
        return probuilder_geometry(scene, gpid)

    @cache
    def _binding(self, bank_key, file_id, path_id):
        """Weights, bone numbers and bind poses of a skinned mesh, or nothing if it names no
        bones. Where every corner hangs on one bone only, Unity leaves the weights out."""
        _, obj = self.loader.get_obj(bank_key, file_id, path_id)
        mesh = MeshHandler(obj.read())
        mesh.process()
        poses = [
            np.array([[pose[f"e{row}{column}"] for column in range(4)] for row in range(4)])
            for pose in obj.read_typetree()["m_BindPose"]
        ]
        if not mesh.m_BoneIndices:
            return None
        bones = np.array(mesh.m_BoneIndices, dtype=np.int32).reshape(len(mesh.m_Vertices), -1)
        weights = np.array(mesh.m_BoneWeights or np.ones(bones.shape), dtype=np.float64)
        return weights, bones, np.array(poses)

    def posed_geometry(self, scene, renderer):
        """A `SkinnedMeshRenderer` in Unity's world, with its bones as they stand in the file."""
        ref = renderer["m_Mesh"]
        if not ref["m_PathID"]:
            return None
        geometry = self.geometry(scene.key, ref["m_FileID"], ref["m_PathID"])
        if geometry is None:
            return None
        verts, norms, uvs, parts = geometry
        binding = self._binding(scene.key, ref["m_FileID"], ref["m_PathID"])
        bones = [scene.world(scene.owner(bone["m_PathID"]))[0] for bone in renderer["m_Bones"]]
        if binding is None or not bones:
            matrix, _ = scene.world(renderer["m_GameObject"]["m_PathID"])
            verts = verts @ matrix[:3, :3].T + matrix[:3, 3]
            return verts, norms @ np.linalg.inv(matrix[:3, :3]), uvs, parts
        weights, indices, poses = binding
        bones = np.array(bones) @ poses[: len(bones)]
        weights = weights / np.maximum(weights.sum(axis=1, keepdims=True), 1e-8)
        blended = np.einsum("nk,nkij->nij", weights, bones[np.clip(indices, 0, len(bones) - 1)])
        verts = np.einsum("nij,nj->ni", blended[:, :3, :3], verts) + blended[:, :3, 3]
        norms = np.einsum("nij,nj->ni", blended[:, :3, :3], norms)
        return verts, norms, uvs, parts


def probuilder_geometry(scene, gpid):
    """A `ProBuilderMesh` whose mesh Unity builds when the object appears."""
    for kind, pid in scene.parts_of(gpid):
        if kind != "MonoBehaviour":
            continue
        fields = Fields(scene.objs[pid].get_raw_data())
        fields.pointer(), fields.bool()
        file_id, script = fields.pointer()
        fields.text()
        _, script = scene.loader.get_obj(scene.key, file_id, script)
        if script is None or script.peek_name() != "ProBuilderMesh":
            continue
        fields.int()
        triangles = []
        for _ in range(fields.int()):
            triangles += [fields.int() for _ in range(fields.int())]
            fields.skip(19)  # smoothing, texture settings, material and groups
        for _ in range(2):  # vertices and texture places that belong together
            for _ in range(fields.int()):
                fields.skip(fields.int())
        verts = np.array([fields.vector() for _ in range(fields.int())])
        uvs = np.array([[fields.float(), fields.float()] for _ in range(fields.int())])
        if not len(verts) or len(uvs) != len(verts):
            return None
        triangles = np.array(triangles, dtype=np.int32).reshape(-1, 3)
        norms = np.zeros_like(verts)
        a, b, c = (verts[triangles[:, corner]] for corner in range(3))
        flat = np.cross(b - a, c - a)
        for corner in range(3):
            np.add.at(norms, triangles[:, corner], flat)
        norms /= np.maximum(np.linalg.norm(norms, axis=1, keepdims=True), 1e-8)
        return verts, norms, uvs, [triangles]
    return None


class Scene:
    """The objects of one file and where they stand. Works for levels and for the prefabs in
    asset files, because it reads an object only when somebody asks for it."""

    def __init__(self, loader: BankLoader, bank_key: str):
        self.loader = loader
        self.key = bank_key
        self.objs = loader.objects(bank_key)

    @cache
    def tree(self, pid):
        return self.objs[pid].read_typetree()

    def all(self, kind):
        """Path ids of all objects of a kind."""
        return [pid for pid, o in self.objs.items() if o.type.name == kind]

    def trees(self, kind):
        return [self.tree(pid) for pid in self.all(kind)]

    @cache
    def parts_of(self, gpid):
        """Kind and path id of everything on one GameObject."""
        found = []
        for entry in self.tree(gpid)["m_Component"]:
            pid = entry["component"]["m_PathID"]
            if pid in self.objs:
                found.append((self.objs[pid].type.name, pid))
        return found

    def place_of(self, gpid):
        """Path id of the Transform of a GameObject."""
        for kind, pid in self.parts_of(gpid):
            if kind in ("Transform", "RectTransform"):
                return pid
        return None

    def owner(self, transform_pid):
        return self.tree(transform_pid)["m_GameObject"]["m_PathID"]

    def parent(self, gpid):
        place = self.place_of(gpid)
        father = self.tree(place)["m_Father"]["m_PathID"] if place else 0
        return self.owner(father) if father in self.objs else None

    def family(self, gpid):
        """The object and everything below it."""
        yield gpid
        for child in self.tree(self.place_of(gpid))["m_Children"]:
            yield from self.family(self.owner(child["m_PathID"]))

    @cache
    def world(self, gpid):
        """Unity's matrix from the object to the world, and whether it is switched on."""
        place = self.place_of(gpid)
        if place is None:
            return np.eye(4), False
        t = self.tree(place)
        mat = np.eye(4)
        mat[:3, :3] = quat_mat(t["m_LocalRotation"]) * xyz(t["m_LocalScale"])
        mat[:3, 3] = xyz(t["m_LocalPosition"])
        active = bool(self.tree(gpid)["m_IsActive"])
        parent = self.parent(gpid)
        if parent is not None:
            pmat, pactive = self.world(parent)
            mat = pmat @ mat
            active &= pactive
        return mat, active

    @cache
    def rotation(self, gpid):
        """Unity's `transform.rotation`: the rotations of all parents, without their scale."""
        own = quat_mat(self.tree(self.place_of(gpid))["m_LocalRotation"])
        parent = self.parent(gpid)
        return own if parent is None else self.rotation(parent) @ own

    def mesh_ref(self, gpid):
        """The mesh that an object shows."""
        for kind, pid in self.parts_of(gpid):
            if kind == "MeshFilter":
                return self.tree(pid)["m_Mesh"]
        return None


class Fields:
    """The fields of a script in the order in which Unity wrote them. The game's files carry no
    description of scripts, so whoever reads must know the order."""

    def __init__(self, raw: bytes):
        self.raw = raw
        self.at = 0

    def _take(self, form):
        value = struct.unpack_from("<" + form, self.raw, self.at)
        self.at += struct.calcsize("<" + form)
        return value

    def int(self):
        return self._take("i")[0]

    def float(self):
        return self._take("f")[0]

    def bool(self):
        value = self._take("B")[0] != 0
        self.at = (self.at + 3) & ~3
        return value

    def vector(self):
        return np.array(self._take("3f"))

    def color(self):
        return list(self._take("4f"))

    def text(self):
        length = self.int()
        value = self.raw[self.at:self.at + length].decode("utf-8", "replace")
        self.at = (self.at + length + 3) & ~3
        return value

    def pointer(self):
        """File number and path id."""
        return self._take("iq")

    def pointers(self):
        return [self.pointer() for _ in range(self.int())]

    def skip(self, words):
        self.at += 4 * words


# Path ids of the MonoScripts in `globalgamemanagers.assets` of build 1.362. The class names in
# the files are obfuscated; these are the names that the decompiled code gives them.
SCRIPTS = {
    12: "LobbyReadyInteract",
    28: "DetectUnderWater",
    30: "RotateAround",
    56: "ButtonTimer",
    58: "TileManager",
    46: "KingScoreboard",
    85: "WaitingCountdown",
    95: "ScrollingGroundController",
    124: "Shaker",
    134: "RedLightStatue",
    148: "ItemGun",
    185: "OverrideShadowSettings",
    195: "ScrollingGroundCollider",
    231: "Dorm",
    232: "WaterSplash",
    237: "JumpPad",
    345: "ReadyDisplay",
    380: "CosmeticItem",
    391: "GameModeTimer",
    393: "GlassManager",
    424: "ScoreVisuals",
    440: "BoulderController",
    457: "Money",
    477: "BouncePlayer",
    489: "SnowballPile",
    493: "GeometryGrassPainter",
    501: "PlayerManager",
    521: "RotationObject",
    574: "DeathFromAboveVoxelRenderer",
    581: "MapCamera",
    586: "BustlingButtonInteract",
    609: "ItemAmmo",
    642: "CrabFightCrabManager",
    646: "LightsManager",
    653: "MovingObject",
    702: "RedLightSafeZone",
    707: "RisingLava",
    727: "SpawnZone",
    774: "SharedObject",
    776: "KillPlayerOutOfBounds",
    816: "StageForceField",
    836: "HatScoreboard",
    868: "Ladder",
    884: "ItemMelee",
    955: "WinManager",
    966: "CameraMove",
    1012: "DestroyObject",
    1025: "PiecesManager",
    1038: "ItemThrowable",
    1067: "BlockDropBlockManager",
    1114: "LavaDamage",
    1124: "Tile",
    1128: "LavaPiece",
    1147: "MoveLava",
    1187: "GlassBreak",
    1207: "ItemOther",
    1215: "DodgeballSpawnManager",
    1259: "StageController",
    1287: "StandoffScoreboard",
    1310: "CrabFightCrabAnimator",
    1317: "DeathFromAboveBlockManager",
    1338: "OnlyShowForGamemode",
}


class Scripts:
    """The scripts of one file that the importers know."""

    def __init__(self, scene: Scene):
        self.scene = scene

    @cache
    def _head(self, pid):
        """Owner, whether it is switched on, class name and the raw fields."""
        fields = Fields(self.scene.objs[pid].get_raw_data())
        _, owner = fields.pointer()
        enabled = fields.bool()
        file_id, script = fields.pointer()
        fields.text()
        bank = self.scene.loader.external(self.scene.key, file_id) if file_id else None
        if bank is None or bank.name != "globalgamemanagers.assets":
            return owner, enabled, None, b""
        return owner, enabled, SCRIPTS.get(script), fields.raw[fields.at:]

    def of(self, name):
        """Path id, owner and fields of every script of a class whose object is there."""
        found = []
        for pid in self.scene.all("MonoBehaviour"):
            owner, enabled, script, raw = self._head(pid)
            if script == name and enabled:
                found.append((pid, owner, Fields(raw)))
        return found

    def owner(self, pid):
        return self._head(pid)[0]

    def fields(self, pid):
        return Fields(self._head(pid)[3])
