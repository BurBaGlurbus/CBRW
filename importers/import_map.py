"""Universal Crab Game map importer: converts any playable levelN into render batches,
physics colliders, surface tags (Ice / LightIce / Water / Ladder), lights, and spawn points."""
import json
import math
import sys
from collections import defaultdict
from functools import cache
from pathlib import Path

import numpy as np
import UnityPy
from PIL import Image
from UnityPy.helpers.MeshHelper import MeshHandler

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


def ensure_polyverse_cubemap(source: Path, maps_root: Path):
    """Export Crab Game's sharedassets0.assets#602 ('Polyverse Skies - Blue Sky') 6-face cubemap
    once as 512x512x6 RGBA (`+X, -X, +Y, -Y, +Z, -Z`, raw top-down GPU layout)."""
    out_rgba = maps_root / "skybox_polyverse.rgba"
    out_meta = maps_root / "skybox_polyverse.json"
    if out_rgba.exists() and out_meta.exists():
        return
    maps_root.mkdir(parents=True, exist_ok=True)
    env = UnityPy.load(str(source / "sharedassets0.assets"))
    cm = next((o for o in env.objects if o.path_id == 602), None)
    if cm is None:
        return
    tt = cm.read_typetree()
    w, h = int(tt["m_Width"]), int(tt["m_Height"])
    sd = tt["m_StreamData"]
    ress = source / sd["path"]
    if not ress.exists():
        return
    with open(ress, "rb") as f:
        f.seek(int(sd["offset"]))
        raw = f.read(int(sd["size"]))
    face_bytes = w * h * 3
    if len(raw) < face_bytes * 6:
        return
    size = 512
    chunks = []
    for i in range(6):
        arr = np.frombuffer(raw[i * face_bytes : (i + 1) * face_bytes], dtype=np.uint8).reshape((h, w, 3))
        im = Image.fromarray(arr, mode="RGB").resize((size, size), Image.Resampling.BILINEAR).convert("RGBA")
        chunks.append(im.tobytes())
    tmp = out_rgba.with_suffix(".tmp")
    tmp.write_bytes(b"".join(chunks))
    tmp.replace(out_rgba)
    out_meta.write_text(json.dumps({"size": size, "faces": 6}))


def import_level(source: Path, level_id: int, maps_root: Path):
    ensure_polyverse_cubemap(source, maps_root)
    dest = maps_root / f"level{level_id}"
    tex_root = maps_root / "textures"
    dest.mkdir(parents=True, exist_ok=True)
    tex_root.mkdir(parents=True, exist_ok=True)

    catalog = {m["id"]: m for m in build_catalog(source)}
    meta = catalog.get(level_id, {"id": level_id, "name": f"Level {level_id}", "category": "General"})
    tags = read_tags(source)

    loader = BankLoader(source)
    level_key = loader.load_file(source / f"level{level_id}")
    level_objs = loader._objs[level_key]

    def components(kind):
        return [o.read_typetree() for o in level_objs.values() if o.type.name == kind]

    gos = {pid: o.read_typetree() for pid, o in level_objs.items() if o.type.name == "GameObject"}
    tfs_by_pid = {}
    tfs_by_go = {}
    for pid, o in level_objs.items():
        if o.type.name in ("Transform", "RectTransform"):
            tt = o.read_typetree()
            tfs_by_pid[pid] = tt
            tfs_by_go[tt["m_GameObject"]["m_PathID"]] = (pid, tt)

    filters_by_go = {f["m_GameObject"]["m_PathID"]: f["m_Mesh"] for f in components("MeshFilter")}

    @cache
    def world_go(gpid):
        if gpid not in tfs_by_go or gpid not in gos:
            return np.eye(4), False
        _, t = tfs_by_go[gpid]
        mat = np.eye(4)
        mat[:3, :3] = quat_mat(t["m_LocalRotation"]) * xyz(t["m_LocalScale"])
        mat[:3, 3] = xyz(t["m_LocalPosition"])
        active = bool(gos[gpid]["m_IsActive"])
        fpid = t["m_Father"]["m_PathID"]
        if fpid and fpid in tfs_by_pid:
            pgpid = tfs_by_pid[fpid]["m_GameObject"]["m_PathID"]
            pmat, pactive = world_go(pgpid)
            mat = pmat @ mat
            active &= pactive
        return mat, active

    @cache
    def export_texture(bank_key, path_id, kind="albedo", strength=1.0):
        obj = loader._objs[bank_key].get(path_id)
        if obj is None or obj.type.name != "Texture2D":
            return None
        bank_tag = Path(bank_key).stem.replace(" ", "_")
        if kind == "normal":
            btag = int(round(max(0.0, min(4.0, strength)) * 100))
            tex_id = f"{bank_tag}_{path_id}_nm_{btag}"
        elif kind == "occlusion":
            stag = int(round(max(0.0, min(1.0, strength)) * 100))
            tex_id = f"{bank_tag}_{path_id}_ao_{stag}"
        else:
            tex_id = f"{bank_tag}_{path_id}"
        tex_file = tex_root / f"{tex_id}.rgba"
        meta_file = tex_root / f"{tex_id}.json"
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
        if kind == "normal":
            # All 36 Crab Game _BumpMap textures are Unity DXT5nm (R=255, G=ny, A=nx).
            # Unpack tangent-space XYZ and apply exact material _BumpScale.
            arr = np.asarray(pixels, dtype=np.float32)
            r_chan = arr[:, :, 0]
            if r_chan.mean() > 250.0 and r_chan.std() < 2.0:
                nx = (arr[:, :, 3] * (2.0 / 255.0) - 1.0) * strength
                ny = (arr[:, :, 1] * (2.0 / 255.0) - 1.0) * strength
            else:
                nx = (arr[:, :, 0] * (2.0 / 255.0) - 1.0) * strength
                ny = (arr[:, :, 1] * (2.0 / 255.0) - 1.0) * strength
            nz = np.sqrt(np.clip(1.0 - nx * nx - ny * ny, 0.0, 1.0))
            out = np.empty_like(arr, dtype=np.uint8)
            out[:, :, 0] = np.clip((nx * 0.5 + 0.5) * 255.0, 0.0, 255.0).astype(np.uint8)
            out[:, :, 1] = np.clip((ny * 0.5 + 0.5) * 255.0, 0.0, 255.0).astype(np.uint8)
            out[:, :, 2] = np.clip((nz * 0.5 + 0.5) * 255.0, 0.0, 255.0).astype(np.uint8)
            out[:, :, 3] = 255
            raw_bytes = out.tobytes()
            w, h = out.shape[1], out.shape[0]
        elif kind == "occlusion":
            # Unity Standard _OcclusionMap blended by _OcclusionStrength (stored in R for Bevy glTF/PBR AO)
            arr = np.asarray(pixels, dtype=np.float32)
            ao = arr[:, :, 0] * (1.0 / 255.0)
            s = max(0.0, min(1.0, strength))
            blended = np.clip(((1.0 - s) + s * ao) * 255.0, 0.0, 255.0).astype(np.uint8)
            out = np.empty_like(arr, dtype=np.uint8)
            out[:, :, 0] = blended
            out[:, :, 1] = blended
            out[:, :, 2] = blended
            out[:, :, 3] = 255
            raw_bytes = out.tobytes()
            w, h = out.shape[1], out.shape[0]
        else:
            raw_bytes = pixels.tobytes()
            w, h = pixels.size
        tmp = tex_root / f"{tex_id}.tmp"
        tmp.write_bytes(raw_bytes)
        tmp.replace(tex_file)
        meta_file.write_text(json.dumps({"w": w, "h": h}))
        return [tex_id, w, h]

    @cache
    def read_material(bank_key, file_id, path_id):
        mkey, obj = loader.get_obj(bank_key, file_id, path_id)
        if obj is None or obj.type.name != "Material":
            return dict(
                name="Default",
                shader_kind="standard",
                color=[0.8, 0.8, 0.8, 1.0],
                glow=[0.0, 0.0, 0.0],
                deep_color=None,
                shallow_color=None,
                far_color=None,
                foam_color=None,
                gloss=0.0,
                metallic=0.0,
                bump=1.0,
                specular=True,
                specular_workflow=False,
                spec_color=[0.2209163, 0.2209163, 0.2209163],
                grass=None,
                alpha_mode="opaque",
                texture=None,
                normal=None,
                occlusion=None,
            ), [1.0, 1.0], [0.0, 0.0]
        tt = obj.read_typetree()
        keywords = set(tt.get("m_ShaderKeywords", "").split())
        settings = tt["m_SavedProperties"]
        colors = dict(settings["m_Colors"])
        floats = dict(settings["m_Floats"])
        tex_envs = dict(settings["m_TexEnvs"])
        mat_name_low = (obj.peek_name() or "").lower()
        shader_kind = "standard"
        deep_color = None
        shallow_color = None
        far_color = None
        foam_color = None
        grass_params = None

        if "_Color" in colors:
            c = colors["_Color"]
            color = [float(c["r"]), float(c["g"]), float(c["b"]), float(c.get("a", 1.0))]
            if mat_name_low == "screenmaterial":
                shader_kind = "screen"
        elif "_DeepColor" in colors:
            # Stylized Water / Lava / Milk / Underwater shader
            dc = colors["_DeepColor"]
            sc = colors.get("_ShallowColor") or dc
            fc = colors.get("_FarColor") or dc
            ec = colors.get("_EdgeFoamColor") or {"r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0}
            deep_color = [float(dc["r"]), float(dc["g"]), float(dc["b"])]
            shallow_color = [float(sc["r"]), float(sc["g"]), float(sc["b"])]
            far_color = [float(fc["r"]), float(fc["g"]), float(fc["b"])]
            foam_color = [float(ec["r"]), float(ec["g"]), float(ec["b"])]
            if "lava" in mat_name_low or shallow_color[0] > 1.1:
                shader_kind = "lava"
            elif "milk" in mat_name_low:
                shader_kind = "milk"
            elif "underwater" in mat_name_low:
                shader_kind = "underwater"
            else:
                shader_kind = "water"
            color = [
                min(1.0, deep_color[0] * 0.65 + min(1.0, shallow_color[0]) * 0.35),
                min(1.0, deep_color[1] * 0.65 + min(1.0, shallow_color[1]) * 0.35),
                min(1.0, deep_color[2] * 0.65 + min(1.0, shallow_color[2]) * 0.35),
                1.0,
            ]
        elif "_TopColor" in colors and "_BottomColor" in colors:
            # Custom/Grass Geometry Shader 3 (`DesertGrass`, `GreenGrass`)
            shader_kind = "grass"
            tc, bc = colors["_TopColor"], colors["_BottomColor"]
            color = [
                float(tc["r"]) * 0.5 + float(bc["r"]) * 0.5,
                float(tc["g"]) * 0.5 + float(bc["g"]) * 0.5,
                float(tc["b"]) * 0.5 + float(bc["b"]) * 0.5,
                1.0,
            ]
            grass_params = dict(
                name=obj.peek_name() or f"Grass_{path_id}",
                bottom_color=[float(bc["r"]), float(bc["g"]), float(bc["b"])],
                top_color=[float(tc["r"]), float(tc["g"]), float(tc["b"])],
                grass_height=float(floats.get("_GrassHeight", 2.0)),
                grass_width=float(floats.get("_GrassWidth", 0.25)),
                random_height=float(floats.get("_RandomHeight", 0.15)),
                blade_curve=float(floats.get("_BladeCurve", 2.0)),
                blade_forward=float(floats.get("_BladeForward", 0.38)),
                rad=float(floats.get("_Rad", 1.0)),
                wind_speed=float(floats.get("_WindSpeed", 50.0)),
                wind_strength=float(floats.get("_WindStrength", 0.05)),
                ambient_strength=float(floats.get("_AmbientStrength", 0.4)),
                min_dist=float(floats.get("_MinDist", 40.0)),
                max_dist=float(floats.get("_MaxDist", 100.0)),
                radius=float(floats.get("_Radius", 5.0)),
                strength=float(floats.get("_Strength", 1.0)),
            )
        elif "_BaseColor" in colors:
            c = colors["_BaseColor"]
            color = [float(c["r"]), float(c["g"]), float(c["b"]), float(c.get("a", 1.0))]
        elif "_TintColor" in colors:
            c = colors["_TintColor"]
            color = [float(c["r"]), float(c["g"]), float(c["b"]), float(c.get("a", 1.0))]
        else:
            color = [1.0, 1.0, 1.0, 1.0]

        if "_EMISSION" in keywords and "_EmissionColor" in colors:
            ec = colors["_EmissionColor"]
            glow = [float(ec["r"]), float(ec["g"]), float(ec["b"])]
        elif shader_kind == "lava":
            # Molten lava self-emission matching Unity HDR _ShallowColor glow
            glow = [1.85, 0.42, 0.03]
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
        offset = main_env.get("m_Offset", {"x": 0.0, "y": 0.0})
        uv_scale = [float(scale.get("x", 1.0)), float(scale.get("y", 1.0))]
        uv_offset = [float(offset.get("x", 0.0)), float(offset.get("y", 0.0))]

        tex = None
        norm = None
        occ = None
        bump_scale = float(floats.get("_BumpScale", 1.0))
        occ_strength = float(floats.get("_OcclusionStrength", 1.0))
        specular = float(floats.get("_SpecularHighlights", 1.0)) > 0.5 and "_SPECULARHIGHLIGHTS_OFF" not in keywords
        # Detect Unity `Standard (Specular setup)` (391 meshes across the 67 maps)
        sh_name = ""
        sh_ref = tt.get("m_Shader", {})
        if sh_ref.get("m_PathID"):
            _, so = loader.get_obj(mkey, sh_ref["m_FileID"], sh_ref["m_PathID"])
            if so is not None:
                sh_name = so.read_typetree().get("m_ParsedForm", {}).get("m_Name", "")
        specular_workflow = ("specular" in sh_name.lower()) or ("_SpecColor" in colors and "_Metallic" not in floats)
        sc_raw = colors.get("_SpecColor")
        if sc_raw is not None:
            spec_color = [float(sc_raw["r"]), float(sc_raw["g"]), float(sc_raw["b"])]
        else:
            spec_color = [0.2209163, 0.2209163, 0.2209163]
        for slot, target in [("_MainTex", "tex"), ("_BumpMap", "norm"), ("_OcclusionMap", "occ")]:
            ptr = tex_envs.get(slot, {}).get("m_Texture", {})
            if ptr.get("m_PathID"):
                tkey, tobj = loader.get_obj(mkey, ptr["m_FileID"], ptr["m_PathID"])
                if tobj is not None:
                    if target == "tex":
                        tex = export_texture(tkey, tobj.path_id, "albedo", 1.0)
                    elif target == "norm":
                        norm = export_texture(tkey, tobj.path_id, "normal", bump_scale)
                    else:
                        occ = export_texture(tkey, tobj.path_id, "occlusion", occ_strength)

        return dict(
            name=obj.peek_name() or f"Mat_{path_id}",
            shader_kind=shader_kind,
            color=color,
            glow=glow,
            deep_color=deep_color,
            shallow_color=shallow_color,
            far_color=far_color,
            foam_color=foam_color,
            gloss=float(floats.get("_Glossiness", 0.0)),
            metallic=float(floats.get("_Metallic", 0.0)),
            bump=bump_scale,
            specular=specular,
            specular_workflow=specular_workflow,
            spec_color=spec_color,
            grass=grass_params,
            alpha_mode=alpha_mode,
            texture=tex,
            normal=norm,
            occlusion=occ,
        ), uv_scale, uv_offset

    @cache
    def point_cloud(bank_key, file_id, path_id):
        _, obj = loader.get_obj(bank_key, file_id, path_id)
        if obj is None or obj.type.name != "Mesh":
            return None
        try:
            mdata = obj.read()
            if not any(sm.topology == 5 for sm in mdata.m_SubMeshes):
                return None
            mesh = MeshHandler(mdata)
            mesh.process()
        except Exception:
            return None
        if not mesh.m_Vertices:
            return None
        verts = np.array(mesh.m_Vertices, dtype=np.float64)[:, :3]
        if mesh.m_Normals and len(mesh.m_Normals) == len(verts):
            norms = np.array(mesh.m_Normals, dtype=np.float64)[:, :3]
        else:
            norms = np.tile(np.array([0.0, 1.0, 0.0]), (len(verts), 1))
        if mesh.m_UV0 and len(mesh.m_UV0) == len(verts):
            uvs = np.array(mesh.m_UV0, dtype=np.float64)[:, :2]
        else:
            uvs = np.ones((len(verts), 2), dtype=np.float64)
        if mesh.m_Colors and len(mesh.m_Colors) == len(verts):
            cols = np.array(mesh.m_Colors, dtype=np.float64)[:, :3]
        else:
            cols = np.ones((len(verts), 3), dtype=np.float64)
        return verts, norms, uvs, cols

    @cache
    def geometry(bank_key, file_id, path_id):
        _, obj = loader.get_obj(bank_key, file_id, path_id)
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

    # 1. Render batches + Geometry Grass point-cloud fields
    groups = defaultdict(list)
    mat_meta = {}
    grass_fields = []
    grass_chunks = []
    grass_offset = 0
    world_mins = []
    world_maxs = []

    for r in components("MeshRenderer"):
        gpid = r["m_GameObject"]["m_PathID"]
        matrix, active = world_go(gpid)
        if not active or not r["m_Enabled"]:
            continue
        go = gos[gpid]
        if go["m_Layer"] == 5:  # UI layer
            continue
        # HatScore monitors are disabled by GameModeHat outside Hat King mode
        if go["m_Name"].startswith("HatScore"):
            continue
        ref = filters_by_go.get(gpid)
        if not ref or not ref["m_PathID"]:
            continue
        # Check for Unity MeshTopology.Points Geometry Grass emitters (`Custom/Grass Geometry Shader 3`)
        pc = point_cloud(level_key, ref["m_FileID"], ref["m_PathID"])
        if pc is not None and r["m_Materials"]:
            ptr = r["m_Materials"][0]
            minfo, _, _ = read_material(level_key, ptr["m_FileID"], ptr["m_PathID"])
            if minfo.get("grass") is not None:
                pverts, pnorms, puvs, pcols = pc
                mat = MIRROR @ matrix
                det = np.linalg.det(mat[:3, :3])
                if abs(det) >= 1e-10:
                    inv_mat3 = np.linalg.inv(mat[:3, :3])
                    pos = pverts @ mat[:3, :3].T + mat[:3, 3]
                    nrm = pnorms @ inv_mat3
                    nrm = nrm / np.maximum(np.linalg.norm(nrm, axis=1, keepdims=True), 1e-8)
                    packed = np.hstack([pos, nrm, puvs, pcols]).astype(np.float32)
                    entry = dict(minfo["grass"])
                    entry["offset"] = int(grass_offset)
                    entry["count"] = int(len(packed))
                    grass_fields.append(entry)
                    grass_chunks.append(packed)
                    grass_offset += len(packed)
                continue
        geo = geometry(level_key, ref["m_FileID"], ref["m_PathID"])
        if geo is None:
            continue
        verts, norms, uvs, parts = geo
        batch = r["m_StaticBatchInfo"]
        mat = MIRROR if batch["subMeshCount"] else MIRROR @ matrix
        det = np.linalg.det(mat[:3, :3])
        if abs(det) < 1e-10:
            continue
        inv_mat3 = np.linalg.inv(mat[:3, :3])
        cast_shadows = int(r.get("m_CastShadows", 1)) != 0
        for idx, ptr in enumerate(r["m_Materials"]):
            sub_idx = batch["firstSubMesh"] + idx
            if sub_idx >= len(parts):
                continue
            tris = parts[sub_idx]
            if not len(tris):
                continue
            inds = tris[:, ::-1].flatten() if det < 0 else tris.flatten()
            if inds.max() >= len(verts):
                continue
            pos = verts[inds] @ mat[:3, :3].T + mat[:3, 3]
            nrm = norms[inds] @ inv_mat3
            nrm = nrm / np.maximum(np.linalg.norm(nrm, axis=1, keepdims=True), 1e-8)
            minfo, uv_scale, uv_offset = read_material(level_key, ptr["m_FileID"], ptr["m_PathID"])
            uv = uvs[inds] * np.array(uv_scale) + np.array(uv_offset)
            cs = cast_shadows and minfo["shader_kind"] not in ("water", "underwater", "lava", "milk", "grass")
            key = (ptr["m_FileID"], ptr["m_PathID"], cs)
            entry_info = dict(minfo)
            entry_info["cast_shadows"] = cs
            mat_meta[key] = entry_info
            groups[key].append(np.hstack([pos, nrm, uv]).astype(np.float32))
            world_mins.append(pos.min(axis=0))
            world_maxs.append(pos.max(axis=0))

    batches = []
    vertex_chunks = []
    for key, chunks in groups.items():
        data = np.vstack(chunks)
        info = dict(mat_meta[key])
        info["count"] = int(len(data))
        batches.append(info)
        vertex_chunks.append(data)

    # 2. Physics colliders (Box, Sphere, Capsule, Mesh) + surface tags (Ice / LightIce / Water / Ladder)
    colliders = []
    collider_tris = []

    def classify_collider(go, is_trigger):
        layer = go["m_Layer"]
        tag = tags.get(go["m_Tag"], "")
        name_low = go["m_Name"].lower()
        # Crab Game TagManager layers:
        # 0=Default, 4=Water, 6=Ground, 7=Object, 8=Player, 9=Interact,
        # 11=PP, 13=Hurtbox (includes UnderwaterZone & SafeZone), 14=DetectPlayer (Ladders), 16=GroundOnly
        if layer == 4 or tag == "Water" or "underwater" in name_low:
            return "water", True
        if "ladder" in name_low and (is_trigger or layer == 14):
            return "ladder", True
        if is_trigger:
            return None, True
        if tag == "Ice":
            return "ice", False
        if tag == "IceButNotThatIcy":
            return "light_ice", False
        if layer in (0, 6, 7, 16):
            return "solid", False
        return None, False

    for c in components("BoxCollider"):
        if not c["m_Enabled"]:
            continue
        gpid = c["m_GameObject"]["m_PathID"]
        matrix, active = world_go(gpid)
        if not active:
            continue
        kind, is_sensor = classify_collider(gos[gpid], bool(c.get("m_IsTrigger", 0)))
        if kind is None:
            continue
        mat = MIRROR @ matrix
        scale = np.linalg.norm(mat[:3, :3], axis=0)
        if np.any(scale < 1e-5):
            continue
        rot = mat[:3, :3] / scale
        if np.linalg.det(rot) < 0:
            rot[:, 2] *= -1.0
        center = mat[:3, :3] @ xyz(c["m_Center"]) + mat[:3, 3]
        size = xyz(c["m_Size"]) * scale
        colliders.append(
            {
                "shape": "box",
                "kind": kind,
                "sensor": is_sensor,
                "pos": center.tolist(),
                "rot": mat_quat(rot),
                "size": np.abs(size).tolist(),
            }
        )

    for c in components("SphereCollider"):
        if not c["m_Enabled"]:
            continue
        gpid = c["m_GameObject"]["m_PathID"]
        matrix, active = world_go(gpid)
        if not active:
            continue
        kind, is_sensor = classify_collider(gos[gpid], bool(c.get("m_IsTrigger", 0)))
        if kind is None:
            continue
        mat = MIRROR @ matrix
        scale = float(np.max(np.linalg.norm(mat[:3, :3], axis=0)))
        center = mat[:3, :3] @ xyz(c["m_Center"]) + mat[:3, 3]
        r = abs(float(c["m_Radius"])) * scale
        if r > 1e-4:
            colliders.append(
                {
                    "shape": "sphere",
                    "kind": kind,
                    "sensor": is_sensor,
                    "pos": center.tolist(),
                    "radius": r,
                }
            )

    for c in components("CapsuleCollider"):
        if not c["m_Enabled"]:
            continue
        gpid = c["m_GameObject"]["m_PathID"]
        matrix, active = world_go(gpid)
        if not active:
            continue
        kind, is_sensor = classify_collider(gos[gpid], bool(c.get("m_IsTrigger", 0)))
        if kind is None:
            continue
        mat = MIRROR @ matrix
        scale = np.linalg.norm(mat[:3, :3], axis=0)
        if np.any(scale < 1e-5):
            continue
        rot = mat[:3, :3] / scale
        if np.linalg.det(rot) < 0:
            rot[:, 2] *= -1.0
        center = mat[:3, :3] @ xyz(c["m_Center"]) + mat[:3, 3]
        direction = int(c.get("m_Direction", 1))
        rad_axes = [i for i in range(3) if i != direction]
        r = abs(float(c["m_Radius"])) * float(max(scale[rad_axes[0]], scale[rad_axes[1]]))
        h = max(0.0, abs(float(c["m_Height"])) * float(scale[direction]) - 2.0 * r)
        colliders.append(
            {
                "shape": "capsule",
                "kind": kind,
                "sensor": is_sensor,
                "pos": center.tolist(),
                "rot": mat_quat(rot),
                "radius": max(r, 0.05),
                "length": h,
                "dir": direction,
            }
        )

    for c in components("MeshCollider"):
        if not c["m_Enabled"]:
            continue
        gpid = c["m_GameObject"]["m_PathID"]
        matrix, active = world_go(gpid)
        if not active:
            continue
        kind, is_sensor = classify_collider(gos[gpid], bool(c.get("m_IsTrigger", 0)))
        if kind is None or is_sensor:
            continue
        ref = c.get("m_Mesh", {})
        if not ref or not ref.get("m_PathID"):
            continue
        geo = geometry(level_key, ref["m_FileID"], ref["m_PathID"])
        if geo is None:
            continue
        verts, _, _, parts = geo
        mat = MIRROR @ matrix
        det = np.linalg.det(mat[:3, :3])
        if abs(det) < 1e-10:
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
                "kind": kind,
                "sensor": False,
                "offset": sum(len(x) for x in collider_tris),
                "count": int(len(pts)),
            }
        )
        collider_tris.append(pts)

    # 3. Lights & RenderSettings
    lights = []
    for l in components("Light"):
        if not l["m_Enabled"]:
            continue
        gpid = l["m_GameObject"]["m_PathID"]
        matrix, active = world_go(gpid)
        if not active:
            continue
        mat = MIRROR @ matrix
        col = l["m_Color"]
        # Unity Light.m_Type: 0=Spot, 1=Directional, 2=Point
        ltype = int(l["m_Type"])
        fwd = mat[:3, :3] @ np.array([0.0, 0.0, 1.0])
        n = np.linalg.norm(fwd)
        fwd = (fwd / n) if n > 1e-6 else np.array([0.0, -1.0, 0.0])
        sh = l.get("m_Shadows", {})
        sh_type = int(sh.get("m_Type", 0))
        sh_strength = float(sh.get("m_Strength", 1.0))
        lights.append(
            {
                "type": ltype,
                "pos": mat[:3, 3].tolist(),
                "dir": fwd.tolist(),
                "color": [float(col["r"]), float(col["g"]), float(col["b"])],
                "intensity": float(l["m_Intensity"]),
                "range": float(l["m_Range"]),
                "spot_angle": float(l.get("m_SpotAngle", 30.0)),
                "shadows": sh_type > 0 and sh_strength > 0.05,
                "shadow_strength": sh_strength,
            }
        )

    ambient = [0.55, 0.62, 0.72]
    ambient_intensity = 1.0
    reflection_intensity = 0.15
    sky_color = [0.24, 0.67, 0.98]
    fog = None
    skybox = {
        "tint": [0.378, 0.529, 0.594],
        "exposure": 1.0,
        "rotation": 0.0,
        "rotation_speed": 0.2,
        "fog_intensity": 0.0,
        "fog_height": 0.492,
        "fog_smoothness": 0.236,
        "fog_fill": 0.0,
    }
    for rs in components("RenderSettings"):
        ac = rs.get("m_AmbientSkyColor") or rs.get("m_AmbientLight")
        if ac:
            ambient = [float(ac["r"]), float(ac["g"]), float(ac["b"])]
        ambient_intensity = float(rs.get("m_AmbientIntensity", 1.0))
        reflection_intensity = float(rs.get("m_ReflectionIntensity", 0.15))

        # Resolve exact BOXOPHOBIC/Skybox Cubemap Extended material properties
        sm = rs.get("m_SkyboxMaterial", {})
        sm_fid = int(sm.get("m_FileID", 0))
        sm_pid = int(sm.get("m_PathID", 0))
        sky_name = ""
        if sm_pid:
            _, sm_obj = loader.get_obj(level_key, sm_fid, sm_pid)
            if sm_obj is not None and sm_obj.type.name == "Material":
                stt = sm_obj.read_typetree()
                sky_name = stt.get("m_Name", "")
                sp = stt.get("m_SavedProperties", {})
                scols = dict(sp.get("m_Colors", []))
                sflts = dict(sp.get("m_Floats", []))
                tc = scols.get("_TintColor", {"r": 0.5, "g": 0.5, "b": 0.5})
                skybox = {
                    "tint": [float(tc["r"]), float(tc["g"]), float(tc["b"])],
                    "exposure": float(sflts.get("_Exposure", 1.0)),
                    "rotation": float(sflts.get("_Rotation", 0.0)),
                    "rotation_speed": float(sflts.get("_RotationSpeed", 0.2)),
                    "fog_intensity": float(sflts.get("_FogIntensity", 0.0)),
                    "fog_height": float(sflts.get("_FogHeight", 0.492)),
                    "fog_smoothness": float(sflts.get("_FogSmoothness", 0.236)),
                    "fog_fill": float(sflts.get("_FogFill", 0.0)),
                }
        if "lava" in sky_name.lower():
            sky_color = [0.78, 0.25, 0.06]
        else:
            sky_color = [0.24, 0.67, 0.98]

        if rs.get("m_Fog"):
            fc = rs.get("m_FogColor")
            fog_col = [float(fc["r"]), float(fc["g"]), float(fc["b"])] if fc else sky_color
            sky_color = fog_col
            fog = {
                "color": fog_col,
                "density": float(rs.get("m_FogDensity", 0.01)),
                "mode": int(rs.get("m_FogMode", 3)),
                "start": float(rs.get("m_LinearFogStart", 0.0)),
                "end": float(rs.get("m_LinearFogEnd", 300.0)),
            }
        else:
            skybox["fog_intensity"] = 0.0

    # 3b. Scene ambient ParticleSystems (WindParticles, Snow, Dust, SmokeParticles, Fire)
    particles = []
    for ps in components("ParticleSystem"):
        gpid = ps["m_GameObject"]["m_PathID"]
        matrix, active = world_go(gpid)
        if not active:
            continue
        gname = gos[gpid]["m_Name"]
        nl = gname.lower()
        if "wind" in nl:
            pkind = "wind"
        elif "snow" in nl:
            pkind = "snow"
        elif "dust" in nl:
            pkind = "dust"
        elif "smoke" in nl:
            pkind = "smoke"
        elif "fire" in nl:
            pkind = "fire"
        else:
            continue
        init = ps.get("InitialModule", {})
        em = ps.get("EmissionModule", {})
        sh = ps.get("ShapeModule", {})
        rate = float(em.get("rateOverTime", {}).get("scalar", 15.0))
        if pkind == "smoke" and rate <= 0.1:
            rate = 12.0
        col_d = init.get("startColor", {}).get("maxColor", {})
        pcol = [float(col_d.get(c, 1.0)) for c in ("r", "g", "b", "a")]
        pmat = MIRROR @ matrix
        scale_xyz = [float(np.linalg.norm(pmat[:3, i])) for i in range(3)]
        bscale = sh.get("m_Scale", {"x": 1.0, "y": 1.0, "z": 1.0})
        box_size = [
            max(4.0, abs(float(bscale.get("x", 1.0))) * scale_xyz[0]),
            max(4.0, abs(float(bscale.get("y", 1.0))) * scale_xyz[1]),
            max(4.0, abs(float(bscale.get("z", 1.0))) * scale_xyz[2]),
        ]
        particles.append(
            {
                "kind": pkind,
                "name": gname,
                "pos": pmat[:3, 3].tolist(),
                "box_size": box_size,
                "rate": rate,
                "lifetime": float(init.get("startLifetime", {}).get("scalar", 5.0)),
                "speed": float(init.get("startSpeed", {}).get("scalar", 10.0)),
                "size": float(init.get("startSize", {}).get("scalar", 0.3)),
                "gravity": float(init.get("gravityModifier", {}).get("scalar", 0.0)),
                "color": pcol,
            }
        )

    # 4. Player spawn detection (SpawnZone(Clone) / SpawnZone / fallback over geometry)
    spawn_candidates = []
    for gpid, go in gos.items():
        nlow = go["m_Name"].lower()
        if "spawnzone" in nlow or nlow == "spawn":
            mat, active = world_go(gpid)
            if active:
                p = (MIRROR @ mat)[:3, 3]
                spawn_candidates.append(p)
    if spawn_candidates:
        sp = spawn_candidates[0]
        spawn = [float(sp[0]), float(sp[1]) + 2.5, float(sp[2])]
    elif world_mins:
        bmin = np.min(world_mins, axis=0)
        bmax = np.max(world_maxs, axis=0)
        mid = 0.5 * (bmin + bmax)
        spawn = [float(mid[0]), float(bmax[1]) + 3.0, float(mid[2])]
    else:
        spawn = [0.0, 5.0, 0.0]

    # Write outputs atomically
    vbuf = np.vstack(vertex_chunks) if vertex_chunks else np.empty((0, 8), dtype=np.float32)
    tmp_v = dest / "vertices.tmp"
    tmp_v.write_bytes(vbuf.tobytes())
    tmp_v.replace(dest / "vertices.bin")

    cbuf = np.vstack(collider_tris) if collider_tris else np.empty((0, 3), dtype=np.float32)
    tmp_c = dest / "colliders.tmp"
    tmp_c.write_bytes(cbuf.tobytes())
    tmp_c.replace(dest / "colliders.bin")

    if grass_chunks:
        gbuf = np.vstack(grass_chunks)
        tmp_g = dest / "grass.tmp"
        tmp_g.write_bytes(gbuf.tobytes())
        tmp_g.replace(dest / "grass.bin")
    elif (dest / "grass.bin").exists():
        (dest / "grass.bin").unlink()

    scene_data = {
        "id": level_id,
        "name": meta["name"],
        "category": meta["category"],
        "spawn": spawn,
        "ambient": ambient,
        "ambient_intensity": ambient_intensity,
        "reflection_intensity": reflection_intensity,
        "sky": sky_color,
        "skybox": skybox,
        "fog": fog,
        "lights": lights,
        "particles": particles,
        "grass_fields": grass_fields,
        "batches": batches,
        "colliders": colliders,
    }
    tmp_s = dest / "scene.tmp"
    tmp_s.write_text(json.dumps(scene_data, allow_nan=False))
    tmp_s.replace(dest / "scene.json")
    print(
        f"Map level{level_id} ({meta['name']}): "
        f"{len(batches)} batches ({len(vbuf)} verts), {len(colliders)} colliders, "
        f"{len(lights)} lights, spawn={[round(x, 2) for x in spawn]}"
    )


def main():
    args = sys.argv[1:]
    if not args:
        sys.exit("Usage: import_map.py --list <data> <catalog.json> | <data> <level_id|--all> <maps_root>")
    if args[0] == "--list":
        source, out = Path(args[1]), Path(args[2])
        out.parent.mkdir(parents=True, exist_ok=True)
        cat = build_catalog(source)
        tmp = out.with_suffix(".tmp")
        tmp.write_text(json.dumps(cat, indent=2))
        tmp.replace(out)
        print(f"Wrote {len(cat)} maps to {out}")
        return
    source, target, maps_root = Path(args[0]), args[1], Path(args[2])
    if target == "--all":
        cat = build_catalog(source)
        maps_root.mkdir(parents=True, exist_ok=True)
        (maps_root / "catalog.json").write_text(json.dumps(cat, indent=2))
        for m in cat:
            import_level(source, m["id"], maps_root)
    else:
        import_level(source, int(target), maps_root)


if __name__ == "__main__":
    main()
