"""Import ALL Crab Game 3D Models, Skinned Character Rig, Cosmetics, Weapons, CrabBoss & ALL 42 AnimationClips.

Writes only into the ignored target/models/ cache directory (no proprietary assets in git).

Decodes Unity's binary Mecanim AnimationClips:
- m_StreamedClip (exact Hermite cubic spline binary packet decoder)
- m_DenseClip (sampled dense curve array)
- m_ConstantClip (constant curves)
- Unity Mecanim Humanoid Muscle-to-Bone solver using NewPlayerAvatar's exact
  m_PreQ, m_PostQ, m_Sgn, and m_Limit.m_Min / m_Max axes!
- Generic Transform curve solver for CrabBoss (10 clips) and Crate (BoxIdle, OpenBox).
"""
from __future__ import annotations

import json
import math
import os
import re
import struct
import sys
from pathlib import Path

import numpy as np
import UnityPy
from UnityPy.helpers.MeshHelper import MeshHandler

DEFAULT_DATA = Path(r"C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data")
DEFAULT_OUT = Path("target/models")


# ---------------------------------------------------------------------------
# Quaternion & Matrix math (Unity LH -> Bevy RH via Z-mirror)
# ---------------------------------------------------------------------------
def qnorm(q: np.ndarray) -> np.ndarray:
    n = float(np.linalg.norm(q))
    return q / n if n > 1e-12 else np.array([0.0, 0.0, 0.0, 1.0], dtype=np.float64)


def qmul(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return np.array(
        [
            aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw,
            aw * bw - ax * bx - ay * by - az * bz,
        ],
        dtype=np.float64,
    )


def qconj(q: np.ndarray) -> np.ndarray:
    return np.array([-q[0], -q[1], -q[2], q[3]], dtype=np.float64)


def q_axis_angle(axis: int, rad: float) -> np.ndarray:
    s = math.sin(rad * 0.5)
    c = math.cos(rad * 0.5)
    q = np.array([0.0, 0.0, 0.0, c], dtype=np.float64)
    q[axis] = s
    return q


def q_to_mat3(q: np.ndarray) -> np.ndarray:
    x, y, z, w = q
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ],
        dtype=np.float64,
    )


def q_unity_to_bevy(q: np.ndarray) -> np.ndarray:
    """Conjugate a Unity quaternion by Z-mirror M = diag(1, 1, -1): (-x, -y, z, w)."""
    return qnorm(np.array([-q[0], -q[1], q[2], q[3]], dtype=np.float64))


def pos_unity_to_bevy(p: np.ndarray) -> np.ndarray:
    return np.array([p[0], p[1], -p[2]], dtype=np.float64)


def dict_q(d: dict) -> np.ndarray:
    return qnorm(np.array([float(d["x"]), float(d["y"]), float(d["z"]), float(d["w"])], dtype=np.float64))


def dict_v3(d: dict) -> np.ndarray:
    return np.array([float(d["x"]), float(d["y"]), float(d["z"])], dtype=np.float64)


# ---------------------------------------------------------------------------
# Unity StreamedClip / DenseClip / ConstantClip Decoder
# ---------------------------------------------------------------------------
def decode_streamed_clip(streamed: dict) -> dict[int, list[tuple[float, float, float, float, float]]]:
    """Decode Unity's binary m_StreamedClip.data (u32 words) into per-curve Hermite segments.
    Each segment is (t0, c3, c2, c1, c0) evaluated as ((c3*dt + c2)*dt + c1)*dt + c0.
    """
    words = streamed.get("data", [])
    if not words:
        return {}
    raw = struct.pack(f"<{len(words)}I", *[w & 0xFFFFFFFF for w in words])
    pos = 0
    n = len(raw)
    curves: dict[int, list[tuple[float, float, float, float, float]]] = {}
    while pos + 8 <= n:
        time = struct.unpack_from("<f", raw, pos)[0]
        count = struct.unpack_from("<I", raw, pos + 4)[0]
        pos += 8
        if count > 2000 or pos + count * 20 > n:
            break
        for _ in range(count):
            idx = struct.unpack_from("<I", raw, pos)[0]
            c3, c2, c1, c0 = struct.unpack_from("<4f", raw, pos + 4)
            pos += 20
            curves.setdefault(idx, []).append((time, c3, c2, c1, c0))
    return curves


def eval_streamed_curve(segs: list[tuple[float, float, float, float, float]], t: float) -> float:
    if not segs:
        return 0.0
    # Find last segment with seg_t <= t (skipping sentinel -inf if needed)
    chosen = segs[0]
    for s in segs:
        if s[0] <= t + 1e-6:
            chosen = s
        else:
            break
    t0, c3, c2, c1, c0 = chosen
    if not math.isfinite(t0) or t0 < -1e10:
        return c0 if math.isfinite(c0) else 0.0
    dt = max(0.0, t - t0)
    val = ((c3 * dt + c2) * dt + c1) * dt + c0
    return val if math.isfinite(val) else c0


def sample_clip_curves(clip_tt: dict, t: float) -> list[float]:
    """Evaluate all curves (streamed + dense + constant) of an AnimationClip at time t."""
    data = clip_tt["m_MuscleClip"]["m_Clip"]["data"]
    sc = data["m_StreamedClip"]
    dc = data["m_DenseClip"]
    cc = data["m_ConstantClip"]

    s_count = int(sc.get("curveCount", 0))
    d_count = int(dc.get("m_CurveCount", 0))
    d_frames = int(dc.get("m_FrameCount", 0))
    d_rate = float(dc.get("m_SampleRate", 60.0)) or 60.0
    d_begin = float(dc.get("m_BeginTime", 0.0))
    d_arr = dc.get("m_SampleArray", [])
    c_arr = cc.get("data", [])

    # Cached streamed decode on clip_tt
    if "_decoded_streamed" not in clip_tt:
        clip_tt["_decoded_streamed"] = decode_streamed_clip(sc)
    s_curves = clip_tt["_decoded_streamed"]

    out = [0.0] * (s_count + d_count + len(c_arr))
    for i in range(s_count):
        segs = s_curves.get(i)
        if segs:
            out[i] = eval_streamed_curve(segs, t)

    if d_count > 0 and d_frames > 0 and d_arr:
        fpos = max(0.0, (t - d_begin) * d_rate)
        f0 = min(d_frames - 1, int(math.floor(fpos)))
        f1 = min(d_frames - 1, f0 + 1)
        frac = fpos - f0
        base0 = f0 * d_count
        base1 = f1 * d_count
        for i in range(d_count):
            v0 = float(d_arr[base0 + i])
            v1 = float(d_arr[base1 + i])
            out[s_count + i] = v0 + (v1 - v0) * frac

    for i, v in enumerate(c_arr):
        out[s_count + d_count + i] = float(v)

    return out


# Unity Humanoid muscle index (attr - 42) -> (bone_name, axis_index 0=X/twist, 1=Y/lr, 2=Z/fb)
# Matches Unity's official HumanTrait.MuscleName ordering (55 body muscles).
MUSCLE_TO_BONE_AXIS: dict[int, tuple[str, int]] = {
    # Spine / Chest / Upper Chest / Neck / Head
    0: ("Spine", 2),
    1: ("Spine", 1),
    2: ("Spine", 0),
    3: ("Chest", 2),
    4: ("Chest", 1),
    5: ("Chest", 0),
    6: ("Upper Chest", 2),
    7: ("Upper Chest", 1),
    8: ("Upper Chest", 0),
    9: ("Neck", 2),
    10: ("Neck", 1),
    11: ("Neck", 0),
    12: ("Head", 2),
    13: ("Head", 1),
    14: ("Head", 0),
    # Jaw
    19: ("Jaw_lower", 2),
    20: ("Jaw_lower", 1),
    # Left Leg (Unity HumanBone LeftUpperLeg=Leg.L, LeftLowerLeg=Foot.L, LeftFoot=Toe.L)
    21: ("Leg.L", 2),
    22: ("Leg.L", 1),
    23: ("Leg.L", 0),
    24: ("Foot.L", 2),
    25: ("Foot.L", 0),
    26: ("Toe.L", 2),
    27: ("Toe.L", 0),
    # Right Leg
    29: ("Leg.R", 2),
    30: ("Leg.R", 1),
    31: ("Leg.R", 0),
    32: ("Foot.R", 2),
    33: ("Foot.R", 0),
    34: ("Toe.R", 2),
    35: ("Toe.R", 0),
    # Left Arm
    37: ("Shoulder.L", 2),
    38: ("Shoulder.L", 1),
    39: ("Upper Arm.L", 2),
    40: ("Upper Arm.L", 1),
    41: ("Upper Arm.L", 0),
    42: ("Lower Arm.L", 2),
    43: ("Lower Arm.L", 0),
    44: ("Hand.L", 2),
    45: ("Hand.L", 1),
    # Right Arm
    46: ("Shoulder.R", 2),
    47: ("Shoulder.R", 1),
    48: ("Upper Arm.R", 2),
    49: ("Upper Arm.R", 1),
    50: ("Upper Arm.R", 0),
    51: ("Lower Arm.R", 2),
    52: ("Lower Arm.R", 0),
    53: ("Hand.R", 2),
    54: ("Hand.R", 1),
}


def slugify(name: str) -> str:
    return re.sub(r"[^a-z0-9]+", "_", name.lower()).strip("_")


def read_unity_string(raw: bytes, offset: int) -> tuple[str, int]:
    if offset + 4 > len(raw):
        return "", offset
    length = struct.unpack_from("<i", raw, offset)[0]
    if length < 0 or offset + 4 + length > len(raw):
        return "", offset + 4
    s = raw[offset + 4 : offset + 4 + length].decode("utf-8", "ignore")
    return s, offset + 4 + ((length + 3) & ~3)


def main() -> int:
    source = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_DATA
    dest = Path(sys.argv[2]) if len(sys.argv) > 2 else DEFAULT_OUT
    dest.mkdir(parents=True, exist_ok=True)
    tex_dir = dest / "textures"
    icon_dir = dest / "icons"
    tex_dir.mkdir(parents=True, exist_ok=True)
    icon_dir.mkdir(parents=True, exist_ok=True)

    env0 = UnityPy.load(str(source / "sharedassets0.assets"))
    lvl0 = UnityPy.load(str(source / "level0"))
    res = UnityPy.load(str(source / "resources.assets"))
    sa64 = UnityPy.load(str(source / "sharedassets64.assets"))
    sa0 = {o.path_id: o for o in env0.objects}
    l0 = {o.path_id: o for o in lvl0.objects}
    res_map = {o.path_id: o for o in res.objects}
    sa64_map = {o.path_id: o for o in sa64.objects}

    exported_tex: dict[tuple[str, int], str] = {}

    def save_tex(bank_tag: str, bank_map: dict, pid: int, target_dir: Path, max_dim: int = 512) -> str | None:
        if pid == 0:
            return None
        key = (bank_tag, pid)
        if key in exported_tex:
            return exported_tex[key]
        obj = bank_map.get(pid)
        if obj is None or obj.type.name != "Texture2D":
            return None
        try:
            t = obj.read()
            img = t.image.convert("RGBA")
            if max(img.width, img.height) > max_dim:
                s = max_dim / max(img.width, img.height)
                img = img.resize((max(1, int(img.width * s)), max(1, int(img.height * s))))
            fname = f"{bank_tag}_{slugify(t.m_Name or 'tex')}_{pid}.png"
            img.save(target_dir / fname, format="PNG")
            exported_tex[key] = fname
            return fname
        except Exception:
            return None

    def extract_material(bank_tag: str, bank_map: dict, pid: int) -> dict:
        if pid == 0 or pid not in bank_map or bank_map[pid].type.name != "Material":
            return {"name": "default", "color": [0.8, 0.8, 0.8], "glow": [0.0, 0.0, 0.0], "gloss": 0.35, "metallic": 0.0, "texture": None}
        tt = bank_map[pid].read_typetree()
        sp = tt.get("m_SavedProperties", {})
        colors = dict(sp.get("m_Colors", []))
        floats = dict(sp.get("m_Floats", []))
        texs = dict(sp.get("m_TexEnvs", []))
        c = colors.get("_Color", {"r": 0.82, "g": 0.82, "b": 0.82})
        e = colors.get("_EmissionColor", {"r": 0.0, "g": 0.0, "b": 0.0})
        tfile = None
        te = texs.get("_MainTex")
        if te:
            tr = te.get("m_Texture", {})
            if tr.get("m_PathID", 0) != 0:
                tbank = bank_map if tr.get("m_FileID", 0) == 0 else sa0
                ttag = bank_tag if tr.get("m_FileID", 0) == 0 else "sa0"
                tfile = save_tex(ttag, tbank, tr["m_PathID"], tex_dir)
        return {
            "name": tt.get("m_Name", "mat"),
            "color": [round(float(c["r"]), 4), round(float(c["g"]), 4), round(float(c["b"]), 4)],
            "glow": [round(float(e["r"]), 4), round(float(e["g"]), 4), round(float(e["b"]), 4)],
            "gloss": round(float(floats.get("_Glossiness", 0.35)), 4),
            "metallic": round(float(floats.get("_Metallic", 0.0)), 4),
            "texture": tfile,
        }

    # -----------------------------------------------------------------------
    # 1. Extract 26-bone Humanoid Rig from level0 CosmeticsPlayer + NewPlayerAvatar
    # -----------------------------------------------------------------------
    gos0 = {o.path_id: o.read().m_Name for o in lvl0.objects if o.type.name == "GameObject"}
    tfs0 = {o.path_id: o.read_typetree() for o in lvl0.objects if o.type.name == "Transform"}

    player_smr = None
    for o in lvl0.objects:
        if o.type.name == "SkinnedMeshRenderer":
            tt = o.read_typetree()
            if gos0.get(tt["m_GameObject"]["m_PathID"]) == "_PlayerModel":
                player_smr = tt
                break
    assert player_smr is not None, "_PlayerModel SkinnedMeshRenderer not found in level0"

    bone_tf_pids = [b["m_PathID"] for b in player_smr["m_Bones"]]
    bone_idx_by_tf = {pid: i for i, pid in enumerate(bone_tf_pids)}
    bone_names: list[str] = []
    bone_parents: list[int] = []
    bone_rest_unity: list[dict] = []
    bone_rest_bevy: list[dict] = []

    for i, tf_pid in enumerate(bone_tf_pids):
        tf = tfs0[tf_pid]
        gname = gos0[tf["m_GameObject"]["m_PathID"]]
        fpid = tf["m_Father"]["m_PathID"]
        pidx = bone_idx_by_tf.get(fpid, -1)
        lp = dict_v3(tf["m_LocalPosition"])
        lq = dict_q(tf["m_LocalRotation"])
        ls = dict_v3(tf["m_LocalScale"])
        bone_names.append(gname)
        bone_parents.append(pidx)
        bone_rest_unity.append({"pos": lp, "rot": lq, "scl": ls})
        bone_rest_bevy.append(
            {
                "name": gname,
                "parent": pidx,
                "pos": [round(float(x), 6) for x in pos_unity_to_bevy(lp)],
                "rot": [round(float(x), 6) for x in q_unity_to_bevy(lq)],
                "scl": [round(float(x), 6) for x in ls],
            }
        )

    bone_idx_by_name = {n: i for i, n in enumerate(bone_names)}

    # Get Armature transform scale (PlayerModel scale in Unity = 0.341 * Armature scale 1.0)
    hips_father_pid = tfs0[bone_tf_pids[0]]["m_Father"]["m_PathID"]
    armature_tf = tfs0[hips_father_pid]
    arm_pos = pos_unity_to_bevy(dict_v3(armature_tf["m_LocalPosition"]))
    arm_rot = q_unity_to_bevy(dict_q(armature_tf["m_LocalRotation"]))
    arm_scl = dict_v3(armature_tf["m_LocalScale"])

    # Extract 26 inverse bind poses from _PlayerModel Mesh (sa0#411) and Z-mirror into Bevy space!
    pm_mesh_tt = sa0[411].read_typetree()
    mirror4 = np.diag([1.0, 1.0, -1.0, 1.0])
    inv_bind_poses_bevy: list[list[float]] = []
    for bp in pm_mesh_tt["m_BindPose"]:
        # Unity Matrix4x4 fields e00..e33 (row-major in dict)
        m = np.array(
            [
                [bp["e00"], bp["e01"], bp["e02"], bp["e03"]],
                [bp["e10"], bp["e11"], bp["e12"], bp["e13"]],
                [bp["e20"], bp["e21"], bp["e22"], bp["e23"]],
                [bp["e30"], bp["e31"], bp["e32"], bp["e33"]],
            ],
            dtype=np.float64,
        )
        # Bevy bindpose: M * m * M (conjugate by Z-mirror) -> store column-major for glam::Mat4!
        mb = mirror4 @ m @ mirror4
        inv_bind_poses_bevy.append([float(x) for x in mb.T.reshape(-1)])

    # Extract NewPlayerAvatar (sa0#603) Humanoid axes & scale for muscle decoding
    av_tt = sa0[603].read_typetree()
    hum = av_tt["m_Avatar"]["m_Human"]["data"]
    h_scale = float(hum.get("m_Scale", 1.0))
    hnodes = hum["m_Skeleton"]["data"]["m_Node"]
    haxes = hum["m_Skeleton"]["data"]["m_AxesArray"]
    hidx = av_tt["m_Avatar"]["m_HumanSkeletonIndexArray"]
    av_ids = av_tt["m_Avatar"]["m_AvatarSkeleton"]["data"]["m_ID"]
    tos = dict(av_tt["m_TOS"]) if isinstance(av_tt["m_TOS"], list) else av_tt["m_TOS"]

    axis_by_bone: dict[str, dict] = {}
    for nd in hnodes:
        ax_id = int(nd["m_AxesId"])
        if ax_id < 0 or ax_id >= len(haxes):
            continue
        # Find node index in hnodes
    for ni, nd in enumerate(hnodes):
        ax_id = int(nd["m_AxesId"])
        if ax_id < 0 or ax_id >= len(haxes):
            continue
        bname = tos.get(av_ids[hidx[ni]], "?").split("/")[-1]
        ax = haxes[ax_id]
        axis_by_bone[bname] = {
            "preQ": dict_q(ax["m_PreQ"]),
            "postQ": dict_q(ax["m_PostQ"]),
            "sgn": dict_v3(ax["m_Sgn"]),
            "min": dict_v3(ax["m_Limit"]["m_Min"]),
            "max": dict_v3(ax["m_Limit"]["m_Max"]),
        }

    # -----------------------------------------------------------------------
    # 2. Export Skinned & Static Meshes into binary buffers
    # -----------------------------------------------------------------------
    # Skinned vertex format (56 bytes/vert):
    #   pos: f32x3, norm: f32x3, uv: f32x2, joints: u16x4, weights: f32x4
    skinned_chunks: list[bytes] = []
    skinned_offset = [0]

    def pack_skinned_mesh(mesh_obj, materials_list: list[dict], name_override: str | None = None) -> dict | None:
        raw_mesh = mesh_obj.read()
        mh = MeshHandler(raw_mesh)
        mh.process()
        if not mh.m_Vertices:
            return None
        verts = np.array(mh.m_Vertices, dtype=np.float64)[:, :3]
        if len(verts) == 0:
            return None
        norms = (
            np.array(mh.m_Normals, dtype=np.float64)[:, :3]
            if mh.m_Normals
            else np.tile([0.0, 1.0, 0.0], (len(verts), 1))
        )
        uvs = (
            np.array(mh.m_UV0, dtype=np.float64)[:, :2]
            if mh.m_UV0
            else np.zeros((len(verts), 2))
        )
        parts = [np.array(tris, dtype=int).reshape(-1, 3) for tris in mh.get_triangles()]
        has_skin = (
            hasattr(mh, "m_BoneIndices")
            and hasattr(mh, "m_BoneWeights")
            and mh.m_BoneIndices
            and mh.m_BoneWeights
            and len(mh.m_BoneIndices) == len(verts)
            and len(mh.m_BoneWeights) == len(verts)
        )
        bidx = np.zeros((len(verts), 4), dtype=np.uint16)
        bw = np.zeros((len(verts), 4), dtype=np.float32)
        if has_skin:
            for vi in range(len(verts)):
                bi_row = mh.m_BoneIndices[vi]
                bw_row = mh.m_BoneWeights[vi]
                if isinstance(bi_row, (int, np.integer)):
                    bi_row = (int(bi_row),)
                if isinstance(bw_row, (int, float, np.floating)):
                    bw_row = (float(bw_row),)
                for k in range(min(4, len(bi_row), len(bw_row))):
                    bidx[vi, k] = min(25, max(0, int(bi_row[k])))
                    bw[vi, k] = float(bw_row[k])
            wsum = bw.sum(axis=1, keepdims=True)
            bw = np.where(wsum > 1e-6, bw / np.maximum(wsum, 1e-6), np.array([1.0, 0.0, 0.0, 0.0], dtype=np.float32))
        else:
            bw[:, 0] = 1.0

        # Z-mirror positions & normals; flip triangle winding
        vb = np.column_stack([verts[:, 0], verts[:, 1], -verts[:, 2]]).astype(np.float32)
        nb = np.column_stack([norms[:, 0], norms[:, 1], -norms[:, 2]]).astype(np.float32)
        nlen = np.linalg.norm(nb, axis=1, keepdims=True)
        nb = nb / np.maximum(nlen, 1e-6)
        uvb = np.column_stack([uvs[:, 0], 1.0 - uvs[:, 1]]).astype(np.float32)

        submeshes = []
        for si, tris in enumerate(parts):
            if len(tris) == 0:
                continue
            flat = tris[:, [0, 2, 1]].reshape(-1)
            dt = np.dtype(
                [
                    ("p", "<f4", 3),
                    ("n", "<f4", 3),
                    ("u", "<f4", 2),
                    ("j", "<u2", 4),
                    ("w", "<f4", 4),
                ]
            )
            arr = np.empty(len(flat), dtype=dt)
            arr["p"] = vb[flat]
            arr["n"] = nb[flat]
            arr["u"] = uvb[flat]
            arr["j"] = bidx[flat]
            arr["w"] = bw[flat]
            raw_bytes = arr.tobytes()
            byte_off = skinned_offset[0]
            skinned_chunks.append(raw_bytes)
            skinned_offset[0] += len(raw_bytes)
            mat = materials_list[min(si, len(materials_list) - 1)] if materials_list else extract_material("sa0", sa0, 0)
            submeshes.append({"byte_offset": byte_off, "vert_count": int(len(flat)), "material": mat})

        return {
            "name": name_override or raw_mesh.m_Name,
            "is_skinned": bool(has_skin),
            "submeshes": submeshes,
        }

    # Static vertex format (32 bytes/vert): pos3, norm3, uv2
    static_chunks: list[bytes] = []
    static_offset = [0]

    def pack_static_mesh(mesh_obj, materials_list: list[dict], name_override: str | None = None, normalize_scale: float = 1.0) -> dict | None:
        raw_mesh = mesh_obj.read()
        mh = MeshHandler(raw_mesh)
        mh.process()
        if not mh.m_Vertices:
            return None
        verts = np.array(mh.m_Vertices, dtype=np.float64)[:, :3] * normalize_scale
        if len(verts) == 0:
            return None
        norms = (
            np.array(mh.m_Normals, dtype=np.float64)[:, :3]
            if mh.m_Normals
            else np.tile([0.0, 1.0, 0.0], (len(verts), 1))
        )
        uvs = (
            np.array(mh.m_UV0, dtype=np.float64)[:, :2]
            if mh.m_UV0
            else np.zeros((len(verts), 2))
        )
        parts = [np.array(tris, dtype=int).reshape(-1, 3) for tris in mh.get_triangles()]
        vb = np.column_stack([verts[:, 0], verts[:, 1], -verts[:, 2]]).astype(np.float32)
        nb = np.column_stack([norms[:, 0], norms[:, 1], -norms[:, 2]]).astype(np.float32)
        nlen = np.linalg.norm(nb, axis=1, keepdims=True)
        nb = nb / np.maximum(nlen, 1e-6)
        uvb = np.column_stack([uvs[:, 0], 1.0 - uvs[:, 1]]).astype(np.float32)
        bmin = vb.min(axis=0).tolist()
        bmax = vb.max(axis=0).tolist()

        submeshes = []
        for si, tris in enumerate(parts):
            if len(tris) == 0:
                continue
            flat = tris[:, [0, 2, 1]].reshape(-1)
            packed = np.hstack([vb[flat], nb[flat], uvb[flat]]).astype(np.float32)
            raw_bytes = packed.tobytes()
            byte_off = static_offset[0]
            static_chunks.append(raw_bytes)
            static_offset[0] += len(raw_bytes)
            mat = materials_list[min(si, len(materials_list) - 1)] if materials_list else extract_material("sa0", sa0, 0)
            submeshes.append({"byte_offset": byte_off, "vert_count": int(len(flat)), "material": mat})

        return {
            "name": name_override or raw_mesh.m_Name,
            "bounds_min": [round(x, 4) for x in bmin],
            "bounds_max": [round(x, 4) for x in bmax],
            "submeshes": submeshes,
        }

    # Export core player body + outfit + hair SkinnedMeshes from level0
    player_meshes: dict[str, dict] = {}
    for o in lvl0.objects:
        if o.type.name != "SkinnedMeshRenderer":
            continue
        tt = o.read_typetree()
        gname = gos0.get(tt["m_GameObject"]["m_PathID"], "")
        if gname not in ("_PlayerModel", "Sweater", "Shirt", "Pants", "Hair0", "Hair1", "Hair2", "Hair3", "Hair4", "ShoesRend", "BackpackRender"):
            continue
        mref = tt["m_Mesh"]
        if mref["m_PathID"] == 0:
            continue
        mobj = sa0.get(mref["m_PathID"]) if mref["m_FileID"] == 2 else l0.get(mref["m_PathID"])
        if mobj is None:
            continue
        mats = []
        for mr in tt.get("m_Materials", []):
            mbank = sa0 if mr["m_FileID"] == 2 else l0
            mtag = "sa0" if mr["m_FileID"] == 2 else "l0"
            mats.append(extract_material(mtag, mbank, mr["m_PathID"]))
        packed = pack_skinned_mesh(mobj, mats, gname)
        if packed:
            player_meshes[gname] = packed

    # -----------------------------------------------------------------------
    # 3. Export ALL 86 CosmeticItems from sharedassets0.assets (ggm#380)
    # -----------------------------------------------------------------------
    cosmetics: list[dict] = []
    for o in env0.objects:
        if o.type.name != "MonoBehaviour":
            continue
        raw = o.get_raw_data()
        if len(raw) < 48:
            continue
        _, gpid = struct.unpack_from("<iq", raw, 0)
        _, spid = struct.unpack_from("<iq", raw, 16)
        if gpid != 0 or spid != 380:
            continue
        asset_name, off = read_unity_string(raw, 28)
        item_id = struct.unpack_from("<i", raw, off)[0] if off + 4 <= len(raw) else 0
        display_name, _ = read_unity_string(raw, off + 4)
        display_name = display_name.strip() or asset_name

        # Scan PPtrs for icon Texture2D, Mesh, Materials
        icon_pid = 0
        mesh_pid = 0
        mat_pids: list[int] = []
        for pos in range(off, len(raw) - 11, 4):
            fid, pid = struct.unpack_from("<iq", raw, pos)
            if fid != 0 or pid not in sa0:
                continue
            tname = sa0[pid].type.name
            if tname == "Texture2D" and icon_pid == 0:
                icon_pid = pid
            elif tname == "Mesh" and mesh_pid == 0:
                mesh_pid = pid
            elif tname == "Material" and pid not in mat_pids:
                mat_pids.append(pid)

        icon_file = save_tex("icon", sa0, icon_pid, icon_dir, max_dim=200) if icon_pid else None
        mats = [extract_material("sa0", sa0, mp) for mp in mat_pids]
        # Classify slot from name/item_id
        low = (display_name + " " + asset_name).lower()
        if "box" in low or "crate" in low:
            slot = "Crate"
        elif "backpack" in low or "jetpack" in low or "wings" in low or "cape" in low:
            slot = "Back"
        elif "shoe" in low or "boot" in low or "slipper" in low or "socks" in low or "drip" in low:
            slot = "Shoes"
        elif any(k in low for k in ("glass", "shades", "mask", "beard", "mustache", "visor", "eye", "face", "nose", "blush")):
            slot = "Face"
        elif "hair" in low or "protagonist" in low:
            slot = "Hair"
        else:
            slot = "Hat"

        mesh_entry = None
        is_skinned = False
        if mesh_pid and mesh_pid in sa0:
            mtt = sa0[mesh_pid].read_typetree()
            if len(mtt.get("m_BindPose", [])) == 26:
                mesh_entry = pack_skinned_mesh(sa0[mesh_pid], mats, display_name)
                is_skinned = True
            else:
                mesh_entry = pack_static_mesh(sa0[mesh_pid], mats, display_name)

        cosmetics.append(
            {
                "id": item_id,
                "name": display_name,
                "slot": slot,
                "is_skinned": is_skinned,
                "icon": icon_file,
                "mesh": mesh_entry,
            }
        )
    cosmetics.sort(key=lambda c: (c["slot"], c["name"].lower()))

    # -----------------------------------------------------------------------
    # 4. Export ALL Weapons & Items from resources.assets
    # -----------------------------------------------------------------------
    res_gos = {o.path_id: o.read().m_Name for o in res.objects if o.type.name == "GameObject"}
    res_mrs = {}
    for o in res.objects:
        if o.type.name == "MeshRenderer":
            tt = o.read_typetree()
            res_mrs[tt["m_GameObject"]["m_PathID"]] = tt
    res_mfs = {}
    for o in res.objects:
        if o.type.name == "MeshFilter":
            tt = o.read_typetree()
            res_mfs[tt["m_GameObject"]["m_PathID"]] = tt["m_Mesh"]

    # Map each mesh path_id in resources.assets to its first MeshRenderer's materials
    res_mesh_mats: dict[int, list[dict]] = {}
    for gpid, mref in res_mfs.items():
        if mref["m_FileID"] == 0 and mref["m_PathID"] in res_map:
            mr = res_mrs.get(gpid)
            if mr and mref["m_PathID"] not in res_mesh_mats:
                mats = []
                for m in mr.get("m_Materials", []):
                    mbank = res_map if m["m_FileID"] == 0 else sa0
                    mtag = "res" if m["m_FileID"] == 0 else "sa0"
                    mats.append(extract_material(mtag, mbank, m["m_PathID"]))
                res_mesh_mats[mref["m_PathID"]] = mats

    weapons: list[dict] = []
    seen_w = set()
    for o in res.objects:
        if o.type.name != "Mesh":
            continue
        mname = o.read().m_Name
        if not mname or mname in seen_w:
            continue
        seen_w.add(mname)
        mats = res_mesh_mats.get(o.path_id, [])
        packed = pack_static_mesh(o, mats, mname)
        if packed and packed["submeshes"]:
            weapons.append(packed)
    weapons.sort(key=lambda w: w["name"].lower())

    # -----------------------------------------------------------------------
    # 5. Export CrabBoss & SingleSpike (sharedassets64) + ChristmasBox (sa0)
    # -----------------------------------------------------------------------
    boss_models: list[dict] = []
    sa64_mats = [extract_material("sa64", sa64_map, o.path_id) for o in sa64.objects if o.type.name == "Material"]
    crab_mat = [m for m in sa64_mats if "crab" in m["name"].lower() or "red" in m["name"].lower()] or sa64_mats[:1]
    for o in sa64.objects:
        if o.type.name == "Mesh":
            packed = pack_static_mesh(o, crab_mat, o.read().m_Name)
            if packed:
                boss_models.append(packed)

    # -----------------------------------------------------------------------
    # 6. Decode ALL 42 AnimationClips across sharedassets0 + sharedassets64!
    # -----------------------------------------------------------------------
    # Binary format of anims.bin:
    # - For "humanoid" clips: frame_count * 26 bones * 7 f32 (pos3 + quat4 xyzw in Bevy space!)
    # - For "generic" clips (CrabBoss / Crate): frame_count * 1 root * 10 f32 (pos3 + quat4 + scl3)
    anim_chunks: list[bytes] = []
    anim_offset = [0]
    animations_meta: list[dict] = []
    seen_clips: set[str] = set()

    def decode_humanoid_clip(name: str, clip_tt: dict) -> dict | None:
        mc = clip_tt["m_MuscleClip"]
        t_start = float(mc.get("m_StartTime", 0.0))
        t_stop = float(mc.get("m_StopTime", 1.0))
        dur = max(0.05, t_stop - t_start)
        fps = 30.0
        n_frames = max(2, int(round(dur * fps)) + 1)
        bindings = clip_tt["m_ClipBindingConstant"]["genericBindings"]

        # Map attribute -> curve_index
        attr_to_curve: dict[int, int] = {}
        for ci, b in enumerate(bindings):
            if int(b.get("typeID", 0)) == 95:
                attr_to_curve[int(b.get("attribute", -1))] = ci

        frames_arr = np.empty((n_frames, 26, 7), dtype=np.float32)

        # Measure clip's median RootT so character stays centered at origin with authentic vertical bounce
        rt_y_samples = []
        if 8 in attr_to_curve:
            for fi in range(0, n_frames, max(1, n_frames // 16)):
                t = t_start + (fi / max(1, n_frames - 1)) * (t_stop - t_start)
                v = sample_clip_curves(clip_tt, t)[attr_to_curve[8]]
                if math.isfinite(v):
                    rt_y_samples.append(v)
        rt_y_base = float(np.median(rt_y_samples)) if rt_y_samples else 0.92

        # Compute baseline RootQ at frame 0 so character always faces forward (+Z in Bevy)
        vals0 = sample_clip_curves(clip_tt, t_start)
        rq0 = (
            qnorm(
                np.array(
                    [
                        vals0[attr_to_curve[10]],
                        vals0[attr_to_curve[11]],
                        vals0[attr_to_curve[12]],
                        vals0[attr_to_curve[13]],
                    ],
                    dtype=np.float64,
                )
            )
            if all(a in attr_to_curve for a in (10, 11, 12, 13))
            else np.array([0.0, 0.0, 0.0, 1.0], dtype=np.float64)
        )
        rq0_inv = qconj(rq0)

        for fi in range(n_frames):
            t = t_start + (fi / max(1, n_frames - 1)) * (t_stop - t_start)
            vals = sample_clip_curves(clip_tt, t)

            # Start from rest pose in Unity space
            local_pos_u = [r["pos"].copy() for r in bone_rest_unity]
            local_rot_u = [r["rot"].copy() for r in bone_rest_unity]

            # RootT (7,8,9): Armature is rotated -90 deg X so Unity world +Y = Hips local +Z!
            if 7 in attr_to_curve and 8 in attr_to_curve and 9 in attr_to_curve:
                rtx = float(vals[attr_to_curve[7]])
                rty = float(vals[attr_to_curve[8]])
                rtz = float(vals[attr_to_curve[9]])
                if all(math.isfinite(v) for v in (rtx, rty, rtz)):
                    dy = max(-0.6, min(0.8, rty - rt_y_base))
                    # Subtle horizontal sway + vertical jump/bounce in Armature space
                    local_pos_u[0] = bone_rest_unity[0]["pos"] + np.array(
                        [
                            max(-0.5, min(0.5, rtx)) * h_scale * 1.2,
                            0.0,
                            dy * h_scale * 2.4,
                        ],
                        dtype=np.float64,
                    )

            # RootQ (10,11,12,13): apply relative root orientation cleanly atop Hips' upright rest rotation!
            if all(a in attr_to_curve for a in (10, 11, 12, 13)):
                rq = qnorm(
                    np.array(
                        [
                            vals[attr_to_curve[10]],
                            vals[attr_to_curve[11]],
                            vals[attr_to_curve[12]],
                            vals[attr_to_curve[13]],
                        ],
                        dtype=np.float64,
                    )
                )
                rq_rel = qnorm(qmul(rq, rq0_inv))
                local_rot_u[0] = qnorm(qmul(bone_rest_unity[0]["rot"], rq_rel))

            # Collect muscle DOFs per bone
            bone_muscles: dict[str, list[float]] = {}
            for m_idx, (bname, ax_i) in MUSCLE_TO_BONE_AXIS.items():
                attr = 42 + m_idx
                if attr in attr_to_curve:
                    v = float(vals[attr_to_curve[attr]])
                    if not math.isfinite(v):
                        v = 0.0
                    v = max(-1.5, min(1.5, v))
                    bone_muscles.setdefault(bname, [0.0, 0.0, 0.0])[ax_i] = v

            # Solve Unity Mecanim exact local rotation: local_rot = m_PreQ * (qz * qy * qx) * conj(m_PostQ)
            for bname, mvals in bone_muscles.items():
                bi = bone_idx_by_name.get(bname)
                ax = axis_by_bone.get(bname)
                if bi is None or ax is None:
                    continue
                angles = [0.0, 0.0, 0.0]
                for k in range(3):
                    mv = mvals[k]
                    lim = float(ax["max"][k]) if mv >= 0.0 else float(-ax["min"][k])
                    angles[k] = float(ax["sgn"][k]) * mv * lim
                qx = q_axis_angle(0, angles[0])
                qy = q_axis_angle(1, angles[1])
                qz = q_axis_angle(2, angles[2])
                q_zyx = qmul(qz, qmul(qy, qx))
                local_rot_u[bi] = qnorm(qmul(ax["preQ"], qmul(q_zyx, qconj(ax["postQ"]))))

            # Convert all 26 bones to Bevy right-handed Z-mirrored space
            for bi in range(26):
                pb = pos_unity_to_bevy(local_pos_u[bi])
                qb = q_unity_to_bevy(local_rot_u[bi])
                frames_arr[fi, bi, 0:3] = pb
                frames_arr[fi, bi, 3:7] = qb

        raw_bytes = frames_arr.tobytes()
        off = anim_offset[0]
        anim_chunks.append(raw_bytes)
        anim_offset[0] += len(raw_bytes)
        return {
            "name": name,
            "kind": "humanoid",
            "duration": round(dur, 4),
            "fps": fps,
            "frame_count": n_frames,
            "looping": bool(mc.get("m_LoopTime", True)),
            "byte_offset": off,
        }

    def decode_generic_clip(name: str, clip_tt: dict, kind: str) -> dict:
        mc = clip_tt["m_MuscleClip"]
        t_start = float(mc.get("m_StartTime", 0.0))
        t_stop = float(mc.get("m_StopTime", 1.0))
        dur = max(0.05, t_stop - t_start)
        fps = 30.0
        n_frames = max(2, int(round(dur * fps)) + 1)
        bindings = clip_tt["m_ClipBindingConstant"]["genericBindings"]

        # Map first Transform pos (attr 1: 3 curves), rot (attr 2: 4 curves), scale (attr 3: 3 curves), euler (attr 4: 3 curves)
        pos_c = None
        rot_c = None
        scl_c = None
        eul_c = None
        ci = 0
        for b in bindings:
            tid = int(b.get("typeID", 0))
            attr = int(b.get("attribute", 0))
            if tid == 4:
                if attr == 1 and pos_c is None:
                    pos_c = (ci, ci + 1, ci + 2)
                    ci += 3
                elif attr == 2 and rot_c is None:
                    rot_c = (ci, ci + 1, ci + 2, ci + 3)
                    ci += 4
                elif attr == 3 and scl_c is None:
                    scl_c = (ci, ci + 1, ci + 2)
                    ci += 3
                elif attr == 4 and eul_c is None:
                    eul_c = (ci, ci + 1, ci + 2)
                    ci += 3
                else:
                    ci += 4 if attr == 2 else (3 if attr in (1, 3, 4) else 1)
            else:
                ci += 1

        frames_arr = np.empty((n_frames, 10), dtype=np.float32)
        for fi in range(n_frames):
            t = t_start + (fi / max(1, n_frames - 1)) * (t_stop - t_start)
            vals = sample_clip_curves(clip_tt, t)
            p = np.array([vals[pos_c[0]], vals[pos_c[1]], vals[pos_c[2]]], dtype=np.float64) if pos_c and pos_c[2] < len(vals) else np.zeros(3)
            if rot_c and rot_c[3] < len(vals):
                q = qnorm(np.array([vals[rot_c[0]], vals[rot_c[1]], vals[rot_c[2]], vals[rot_c[3]]], dtype=np.float64))
            elif eul_c and eul_c[2] < len(vals):
                rx, ry, rz = math.radians(vals[eul_c[0]]), math.radians(vals[eul_c[1]]), math.radians(vals[eul_c[2]])
                q = qmul(q_axis_angle(1, ry), qmul(q_axis_angle(0, rx), q_axis_angle(2, rz)))
            else:
                q = np.array([0.0, 0.0, 0.0, 1.0], dtype=np.float64)
            s = np.array([vals[scl_c[0]], vals[scl_c[1]], vals[scl_c[2]]], dtype=np.float64) if scl_c and scl_c[2] < len(vals) else np.ones(3)
            frames_arr[fi, 0:3] = pos_unity_to_bevy(p)
            frames_arr[fi, 3:7] = q_unity_to_bevy(q)
            frames_arr[fi, 7:10] = np.clip(s, 0.01, 20.0)

        raw_bytes = frames_arr.tobytes()
        off = anim_offset[0]
        anim_chunks.append(raw_bytes)
        anim_offset[0] += len(raw_bytes)
        return {
            "name": name,
            "kind": kind,
            "duration": round(dur, 4),
            "fps": fps,
            "frame_count": n_frames,
            "looping": bool(mc.get("m_LoopTime", True)),
            "byte_offset": off,
        }

    # Scan ALL AnimationClips in sharedassets0.assets, resources.assets, and sharedassets64.assets
    for bank_tag, bank_env in [("sa0", env0), ("res", res), ("sa64", sa64)]:
        for o in bank_env.objects:
            if o.type.name != "AnimationClip":
                continue
            tt = o.read_typetree()
            cname = tt.get("m_Name", f"Clip_{o.path_id}")
            key = f"{bank_tag}:{cname}" if cname in seen_clips else cname
            if cname in seen_clips and bank_tag != "sa64":
                continue
            seen_clips.add(cname)
            bindings = tt.get("m_ClipBindingConstant", {}).get("genericBindings", [])
            is_humanoid = any(int(b.get("typeID", 0)) == 95 for b in bindings)
            if is_humanoid:
                meta = decode_humanoid_clip(key, tt)
            else:
                kind = "crab_boss" if bank_tag == "sa64" else "crate"
                meta = decode_generic_clip(key, tt, kind)
            if meta:
                animations_meta.append(meta)

    animations_meta.sort(key=lambda a: (a["kind"], a["name"].lower()))

    # Write binary files
    (dest / "skinned_meshes.bin").write_bytes(b"".join(skinned_chunks))
    (dest / "static_meshes.bin").write_bytes(b"".join(static_chunks))
    (dest / "anims.bin").write_bytes(b"".join(anim_chunks))

    manifest = {
        "version": "1",
        "rig": {
            "armature_pos": [round(float(x), 6) for x in arm_pos],
            "armature_rot": [round(float(x), 6) for x in arm_rot],
            "armature_scl": [round(float(x), 6) for x in arm_scl],
            "player_model_scale": 0.341,
            "bones": bone_rest_bevy,
            "inv_bind_poses": inv_bind_poses_bevy,
        },
        "player_meshes": player_meshes,
        "animations": animations_meta,
        "cosmetics": cosmetics,
        "weapons": weapons,
        "boss_models": boss_models,
    }
    (dest / "models.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(
        f"Exported ALL 3D Models & Animations -> {dest}:\n"
        f"  Player rig: {len(bone_rest_bevy)} bones, {len(player_meshes)} skinned body/outfit/hair meshes\n"
        f"  Animations: {len(animations_meta)} decoded clips "
        f"({sum(1 for a in animations_meta if a['kind']=='humanoid')} humanoid, "
        f"{sum(1 for a in animations_meta if a['kind']=='crab_boss')} crab_boss, "
        f"{sum(1 for a in animations_meta if a['kind']=='crate')} crate)\n"
        f"  Cosmetics:  {len(cosmetics)} items ({sum(1 for c in cosmetics if c['mesh'])} with 3D meshes)\n"
        f"  Weapons:    {len(weapons)} 3D models\n"
        f"  Boss/Props: {len(boss_models)} 3D models"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
