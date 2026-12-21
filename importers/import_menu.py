"""Convert Crab Game's Main Menu (level0) into local render, font, and audio data under target/menu."""
import json
import struct
import sys
import wave
import io
from collections import defaultdict
from functools import cache
from pathlib import Path

import numpy as np
import UnityPy
from PIL import Image
from UnityPy.helpers.MeshHelper import MeshHandler

source, dest = map(Path, sys.argv[1:])
dest.mkdir(exist_ok=True, parents=True)


envs = []


def load_objects(name):
    env = UnityPy.load(str(source / name))
    envs.append(env)
    return {o.path_id: o for o in env.objects}


level0 = load_objects("level0")
sa0 = load_objects("sharedassets0.assets")
ggm = UnityPy.load(str(source / "globalgamemanagers"))
files = {0: level0, 2: sa0}
mirror = np.diag([1.0, 1.0, -1.0, 1.0])


def bundle_version():
    for o in ggm.objects:
        if o.type.name == "PlayerSettings":
            return o.read_typetree().get("bundleVersion", "1.362")
    return "1.362"


def components(kind):
    return [o.read_typetree() for o in level0.values() if o.type.name == kind]


def xyz(v):
    return np.array([v["x"], v["y"], v["z"]], dtype=np.float64)


def quat_mat(q):
    x, y, z, w = q["x"], q["y"], q["z"], q["w"]
    return np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ], dtype=np.float64)


def euler_quat_unity(rx, ry, rz):
    """Unity Quaternion.Euler(x, y, z) applies Z, then X, then Y (intrinsic YXZ)."""
    cx, sx = np.cos(np.radians(rx) * 0.5), np.sin(np.radians(rx) * 0.5)
    cy, sy = np.cos(np.radians(ry) * 0.5), np.sin(np.radians(ry) * 0.5)
    cz, sz = np.cos(np.radians(rz) * 0.5), np.sin(np.radians(rz) * 0.5)
    return {
        "x": cy * sx * cz + sy * cx * sz,
        "y": sy * cx * cz - cy * sx * sz,
        "z": cy * cx * sz - sy * sx * cz,
        "w": cy * cx * cz + sy * sx * sz,
    }


def qmul(a, b):
    return {
        "x": a["w"] * b["x"] + a["x"] * b["w"] + a["y"] * b["z"] - a["z"] * b["y"],
        "y": a["w"] * b["y"] - a["x"] * b["z"] + a["y"] * b["w"] + a["z"] * b["x"],
        "z": a["w"] * b["z"] + a["x"] * b["y"] - a["y"] * b["x"] + a["z"] * b["w"],
        "w": a["w"] * b["w"] - a["x"] * b["x"] - a["y"] * b["y"] - a["z"] * b["z"],
    }


gos = {pid: o.read_typetree() for pid, o in level0.items() if o.type.name == "GameObject"}
transforms_by_pid = {}
transforms_by_go = {}
for pid, o in level0.items():
    if o.type.name in ("Transform", "RectTransform"):
        tt = o.read_typetree()
        transforms_by_pid[pid] = tt
        transforms_by_go[tt["m_GameObject"]["m_PathID"]] = (pid, tt)

filters_by_go = {f["m_GameObject"]["m_PathID"]: f["m_Mesh"] for f in components("MeshFilter")}


@cache
def world_go(gpid):
    _, t = transforms_by_go[gpid]
    mat = np.eye(4)
    mat[:3, :3] = quat_mat(t["m_LocalRotation"]) * xyz(t["m_LocalScale"])
    mat[:3, 3] = xyz(t["m_LocalPosition"])
    active = bool(gos[gpid]["m_IsActive"])
    fpid = t["m_Father"]["m_PathID"]
    if fpid:
        pgpid = transforms_by_pid[fpid]["m_GameObject"]["m_PathID"]
        pmat, pactive = world_go(pgpid)
        mat = pmat @ mat
        active &= pactive
    return mat, active


def go_path(gpid):
    parts = []
    cur = gpid
    while cur in gos:
        parts.append(gos[cur]["m_Name"])
        _, t = transforms_by_go.get(cur, (None, None))
        if not t or not t["m_Father"]["m_PathID"]:
            break
        cur = transforms_by_pid[t["m_Father"]["m_PathID"]]["m_GameObject"]["m_PathID"]
    return "/".join(reversed(parts))


@cache
def geometry(file_id, path_id):
    raw_mesh = files[file_id][path_id].read()
    mesh = MeshHandler(raw_mesh)
    mesh.process()
    verts = np.array(mesh.m_Vertices, dtype=np.float64)
    norms = np.array(mesh.m_Normals, dtype=np.float64)
    uvs = np.array(mesh.m_UV0, dtype=np.float64) if mesh.m_UV0 else np.zeros((len(verts), 2))
    parts = [np.array(tris, dtype=int).reshape(-1, 3) for tris in mesh.get_triangles()]
    return raw_mesh, verts, norms, uvs, parts


@cache
def export_mip_texture(bank_id, path_id):
    pixels = files[bank_id][path_id].read().image.convert("RGBA")
    descriptor = [path_id, *pixels.size]
    with (dest / f"{path_id}.rgba").open("wb") as output:
        while True:
            output.write(pixels.tobytes())
            if pixels.size == (1, 1):
                return descriptor
            pixels = pixels.resize(tuple(max(1, n // 2) for n in pixels.size), Image.Resampling.BOX)


@cache
def read_material(file_id, path_id):
    obj = files[file_id][path_id]
    tt = obj.read_typetree()
    keywords = set(tt.get("m_ShaderKeywords", "").split())
    settings = tt["m_SavedProperties"]
    colors = dict(settings["m_Colors"])
    def rgb(k, default):
        return [colors[k][c] for c in "rgb"] if k in colors else [default] * 3
    tex_envs = dict(settings["m_TexEnvs"])
    main_env = tex_envs.get("_MainTex", {})
    scale = main_env.get("m_Scale", {"x": 1.0, "y": 1.0})
    values = dict(settings["m_Floats"])
    info = dict(
        name=obj.peek_name(),
        color=rgb("_Color", 1.0),
        glow=rgb("_EmissionColor", 0.0) if "_EMISSION" in keywords else [0.0, 0.0, 0.0],
        gloss=float(values.get("_Glossiness", 0.0)),
        metallic=float(values.get("_Metallic", 0.0)),
        bump=float(values.get("_BumpScale", 1.0)),
        parallax=float(values.get("_Parallax", 0.0)),
        ao=float(values.get("_OcclusionStrength", 1.0)),
        specular=float(values.get("_SpecularHighlights", 1.0)),
        texture=None,
        normal=None,
        height=None,
        occlusion=None,
    )
    slots = {
        "_MainTex": "texture",
        "_BumpMap": "normal",
        "_OcclusionMap": "occlusion",
        "_ParallaxMap": "height",
    }
    for slot, key in slots.items():
        ptr = tex_envs.get(slot, {}).get("m_Texture", {})
        if ptr.get("m_PathID"):
            # Materials in sharedassets0 (file_id=2) reference local textures with m_FileID=0
            bank = file_id if ptr["m_FileID"] == 0 else ptr["m_FileID"]
            info[key] = export_mip_texture(bank, ptr["m_PathID"])
    return info, [float(scale["x"]), float(scale["y"])]


def transform_positions(mat, verts):
    return verts @ mat[:3, :3].T + mat[:3, 3]


def transform_normals(mat, norms):
    inv = np.linalg.inv(mat[:3, :3])
    n = norms[:, :3] @ inv
    return n / np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-8)


# 1. Static 3D Menu environment meshes (excluding CrateRoom / InspectRoom / Recycle / CosmeticsPlayer)
env_groups = defaultdict(list)
for r in components("MeshRenderer"):
    gpid = r["m_GameObject"]["m_PathID"]
    matrix, active = world_go(gpid)
    if not active or not r["m_Enabled"]:
        continue
    p = go_path(gpid)
    if any(skip in p for skip in ("CrateRoom", "InspectRoom", "Recycle", "CosmeticsPlayer")):
        continue
    ref = filters_by_go.get(gpid)
    if not ref or not ref["m_PathID"]:
        continue
    batch = r["m_StaticBatchInfo"]
    mat = mirror if batch["subMeshCount"] else mirror @ matrix
    _, verts, norms, uvs, parts = geometry(ref["m_FileID"], ref["m_PathID"])
    for idx, ptr in enumerate(r["m_Materials"]):
        fid = (ptr["m_FileID"], ptr["m_PathID"])
        tris = parts[batch["firstSubMesh"] + idx]
        if not len(tris):
            continue
        inds = tris[:, ::-1].flatten() if np.linalg.det(mat[:3, :3]) < 0 else tris.flatten()
        pos = transform_positions(mat, verts[inds])
        nrm = transform_normals(mat, norms[inds])
        uv = uvs[inds, :2] * read_material(*fid)[1]
        uv[:, 1] = 1.0 - uv[:, 1]
        env_groups[fid].append(np.hstack([pos, nrm, uv]))


# 2. CosmeticsPlayer default outfit skinned into standing idle pose (centered in CosmeticsPlayer local space)
# Default outfit measured from CosmeticsPlayer1 (#4367): _PlayerModel, Sweater, Pants, Hair1.
# Apply natural standing arm pose matching Idle2 / reference menu screenshot (arms lowered alongside body).
cosmetics_go = next(pid for pid, g in gos.items() if g["m_Name"] == "CosmeticsPlayer")
cosmetics_world, _ = world_go(cosmetics_go)
cosmetics_inv = np.linalg.inv(cosmetics_world)

# Bone local-rotation overrides (in Unity local bone space) to lower T-pose arms into Idle2 standing pose.
# Shoulder.L/R have local +Y pointing along the arm (away from torso); rotating around local Z lowers the arm.
BONE_ROT_OVERRIDES = {
    "Shoulder.L": euler_quat_unity(0.0, 0.0, 8.0),
    "Shoulder.R": euler_quat_unity(0.0, 0.0, -8.0),
    "Upper Arm.L": euler_quat_unity(0.0, -4.0, 76.0),
    "Upper Arm.R": euler_quat_unity(0.0, 4.0, -76.0),
    "Lower Arm.L": euler_quat_unity(0.0, 0.0, -8.0),
    "Lower Arm.R": euler_quat_unity(0.0, 0.0, 8.0),
    "Hand.L": euler_quat_unity(0.0, 0.0, 4.0),
    "Hand.R": euler_quat_unity(0.0, 0.0, -4.0),
}


@cache
def posed_bone_world(tf_pid):
    t = transforms_by_pid[tf_pid]
    gpid = t["m_GameObject"]["m_PathID"]
    gname = gos[gpid]["m_Name"]
    rot = t["m_LocalRotation"]
    if gname in BONE_ROT_OVERRIDES:
        rot = qmul(rot, BONE_ROT_OVERRIDES[gname])
    mat = np.eye(4)
    mat[:3, :3] = quat_mat(rot) * xyz(t["m_LocalScale"])
    mat[:3, 3] = xyz(t["m_LocalPosition"])
    fpid = t["m_Father"]["m_PathID"]
    if fpid:
        mat = posed_bone_world(fpid) @ mat
    return mat


def read_bindposes(mesh_tt):
    bps = []
    for bp in mesh_tt["m_BindPose"]:
        m = np.array([
            [bp["e00"], bp["e01"], bp["e02"], bp["e03"]],
            [bp["e10"], bp["e11"], bp["e12"], bp["e13"]],
            [bp["e20"], bp["e21"], bp["e22"], bp["e23"]],
            [bp["e30"], bp["e31"], bp["e32"], bp["e33"]],
        ], dtype=np.float64)
        bps.append(m)
    return bps


def skin_smr(smr_pid):
    smr = level0[smr_pid].read_typetree()
    mp = smr["m_Mesh"]
    raw_mesh, verts, norms, uvs, parts = geometry(mp["m_FileID"], mp["m_PathID"])
    mtt = files[mp["m_FileID"]][mp["m_PathID"]].read_typetree()
    bindposes = read_bindposes(mtt)
    bone_mats = []
    for i, bp_ref in enumerate(smr["m_Bones"]):
        bw = posed_bone_world(bp_ref["m_PathID"])
        # Express in CosmeticsPlayer local space, then mirror Z for Bevy!
        local_m = cosmetics_inv @ bw @ bindposes[i]
        bone_mats.append(local_m)
    bone_mats = np.array(bone_mats)  # (B, 4, 4)

    # Extract 4-bone weights & indices from m_Skin or VertexData
    n = len(verts)
    weights = np.zeros((n, 4), dtype=np.float64)
    indices = np.zeros((n, 4), dtype=np.int32)
    skin_list = mtt.get("m_Skin", [])
    if skin_list:
        for i, s in enumerate(skin_list):
            weights[i] = [s["weight[0]"], s["weight[1]"], s["weight[2]"], s["weight[3]"]]
            indices[i] = [s["boneIndex[0]"], s["boneIndex[1]"], s["boneIndex[2]"], s["boneIndex[3]"]]
    else:
        # Unity 2019+ stores skinning in m_BoneWeights / m_VariableBoneCountWeights or VertexData channels 12 & 13
        vdata = mtt["m_VertexData"]
        channels = vdata["m_Channels"]
        raw_bytes = bytes(vdata["m_DataSize"])
        # Compute stream strides and offsets
        stream_sizes = defaultdict(int)
        # Unity 2019+/2020 VertexAttributeFormat sizes (format 10 = UInt32, 11 = SInt32)
        fmt_size = {0: 4, 1: 2, 2: 1, 3: 1, 4: 2, 5: 2, 6: 1, 7: 1, 8: 2, 9: 2, 10: 4, 11: 4}
        for ch in channels:
            if ch["dimension"] > 0:
                end = ch["offset"] + ch["dimension"] * fmt_size[ch["format"]]
                stream_sizes[ch["stream"]] = max(stream_sizes[ch["stream"]], end)
        stream_offsets = {}
        cur = 0
        for s in sorted(stream_sizes):
            stream_offsets[s] = cur
            cur += stream_sizes[s] * n
            cur = (cur + 15) & ~15
        ch_w, ch_i = channels[12], channels[13]
        dim = ch_w["dimension"]
        idx_code = {6: "B", 7: "b", 8: "H", 9: "h", 10: "I", 11: "i"}[ch_i["format"]]
        w_fmt = f"<{dim}f"
        i_fmt = f"<{dim}{idx_code}"
        for v in range(n):
            wo = stream_offsets[ch_w["stream"]] + v * stream_sizes[ch_w["stream"]] + ch_w["offset"]
            io_ = stream_offsets[ch_i["stream"]] + v * stream_sizes[ch_i["stream"]] + ch_i["offset"]
            weights[v, :dim] = struct.unpack_from(w_fmt, raw_bytes, wo)
            indices[v, :dim] = struct.unpack_from(i_fmt, raw_bytes, io_)

    # Normalize weights
    wsum = np.maximum(weights.sum(axis=1, keepdims=True), 1e-8)
    weights /= wsum

    # Apply linear blend skinning in CosmeticsPlayer local space
    v_h = np.hstack([verts, np.ones((n, 1))])  # (N, 4)
    n_h = norms[:, :3]
    out_v = np.zeros((n, 3), dtype=np.float64)
    out_n = np.zeros((n, 3), dtype=np.float64)
    for k in range(4):
        idx = np.clip(indices[:, k], 0, len(bone_mats) - 1)
        w = weights[:, k:k+1]
        mats = bone_mats[idx]  # (N, 4, 4)
        out_v += w * np.einsum("nij,nj->ni", mats[:, :3, :4], v_h)
        out_n += w * np.einsum("nij,nj->ni", mats[:, :3, :3], n_h)
    out_n /= np.maximum(np.linalg.norm(out_n, axis=1, keepdims=True), 1e-8)

    # Mirror Z into Bevy right-handed local space (and flip triangle winding)
    out_v[:, 2] *= -1.0
    out_n[:, 2] *= -1.0

    chunks_by_mat = defaultdict(list)
    for idx, ptr in enumerate(smr["m_Materials"]):
        if idx >= len(parts):
            continue
        fid = (ptr["m_FileID"], ptr["m_PathID"])
        tris = parts[idx]
        if not len(tris):
            continue
        inds = tris[:, ::-1].flatten()
        uv = uvs[inds, :2] * read_material(*fid)[1]
        uv[:, 1] = 1.0 - uv[:, 1]
        chunks_by_mat[fid].append(np.hstack([out_v[inds], out_n[inds], uv]))
    return chunks_by_mat, out_v


player_groups = defaultdict(list)
all_player_v = []
for smr_pid in (1669, 1674, 1677, 1675):  # _PlayerModel, Sweater, Pants, Hair1
    by_mat, pv = skin_smr(smr_pid)
    all_player_v.append(pv)
    for fid, chs in by_mat.items():
        player_groups[fid].extend(chs)

all_pv = np.vstack(all_player_v)
# Ground check: CosmeticsPlayer world position in Unity is (0, -2.057, -1.0), floor is y = -4.0.
print("Skinned player local bbox:",
      f"x=[{all_pv[:,0].min():.3f},{all_pv[:,0].max():.3f}]",
      f"y=[{all_pv[:,1].min():.3f},{all_pv[:,1].max():.3f}]",
      f"z=[{all_pv[:,2].min():.3f},{all_pv[:,2].max():.3f}]")

# Write vertices.bin (env batches then player batches, 8 floats = 32 bytes per vertex)
scene = dict(
    version=bundle_version(),
    env_batches=[],
    player_batches=[],
    fonts={},
)
with (dest / "vertices.bin").open("wb") as out:
    for target_list, group_map in [(scene["env_batches"], env_groups), (scene["player_batches"], player_groups)]:
        for fid, chunks in group_map.items():
            verts = np.concatenate(chunks).astype("<f4")
            verts.tofile(out)
            info = dict(read_material(*fid)[0])
            info["count"] = len(verts)
            target_list.append(info)


# 3. Export UI textures and snow circle sprite
for bank, key, expected, filename in [
    (sa0, 340, "Logo_Full_Glow", "logo"),
    (sa0, 267, "GradientLeftLong", "gradient_left"),
    (sa0, 307, "vignette", "vignette"),
    (sa0, 222, "SquareShadow", "square_shadow"),
    (sa0, 261, "Circle", "snow_circle"),
    (sa0, 403, "Roboto-Bold SDF Atlas", "roboto_bold"),
    (sa0, 405, "Roboto-Italic SDF Atlas", "roboto_italic"),
]:
    tex = bank[key].read()
    if tex.m_Name != expected:
        raise ValueError(f"Expected texture {expected}, got {tex.m_Name}")
    img = tex.image.convert("RGBA")
    (dest / f"{filename}.rgba").write_bytes(img.tobytes())
    scene.setdefault("ui_textures", {})[filename] = list(img.size)


# 4. Parse TMP_FontAsset glyph tables (Roboto-Bold SDF sa0#1079 & Roboto-Italic SDF sa0#1081)
def parse_tmp_font(pid):
    raw = sa0[pid].get_raw_data()
    idx = raw.find(b"Roboto", 60)
    pos = idx - 4

    def r_u32():
        nonlocal pos
        v = struct.unpack_from("<I", raw, pos)[0]
        pos += 4
        return v

    def r_i32():
        nonlocal pos
        v = struct.unpack_from("<i", raw, pos)[0]
        pos += 4
        return v

    def r_f32():
        nonlocal pos
        v = struct.unpack_from("<f", raw, pos)[0]
        pos += 4
        return v

    def r_str():
        nonlocal pos
        n = r_u32()
        s = raw[pos:pos + n].decode("utf-8", errors="replace")
        pos += (n + 3) & ~3
        return s

    fam = r_str()
    style = r_str()
    point_size = r_i32()
    scale = r_f32()
    line_height = r_f32()
    ascent = r_f32()
    cap = r_f32()
    mean = r_f32()
    baseline = r_f32()
    descent = r_f32()
    pos += 9 * 4  # skip remaining FaceInfo fields (ends at +68)

    gcount = r_u32()
    glyphs = {}
    for _ in range(gcount):
        gidx = r_u32()
        mw, mh, bx, by, adv = struct.unpack_from("<5f", raw, pos)
        pos += 20
        rx, ry, rw, rh = struct.unpack_from("<4i", raw, pos)
        pos += 16
        gscale = r_f32()
        _aidx = r_i32()
        glyphs[gidx] = dict(w=mw, h=mh, bx=bx, by=by, adv=adv, rx=rx, ry=ry, rw=rw, rh=rh, scale=gscale)

    ccount = r_u32()
    chars = {}
    for _ in range(ccount):
        _et = r_u32()
        uni = r_u32()
        gidx = r_u32()
        cscale = r_f32()
        if gidx in glyphs and 32 <= uni < 127:
            g = dict(glyphs[gidx])
            g["cscale"] = cscale
            chars[str(uni)] = g

    return dict(
        family=fam,
        style=style,
        point_size=point_size,
        line_height=line_height,
        ascent=ascent,
        descent=descent,
        atlas_size=512,
        padding=5,
        chars=chars,
    )


scene["fonts"]["roboto_bold"] = parse_tmp_font(1079)
scene["fonts"]["roboto_italic"] = parse_tmp_font(1081)
print("Parsed fonts: bold", len(scene["fonts"]["roboto_bold"]["chars"]),
      "italic", len(scene["fonts"]["roboto_italic"]["chars"]))


# 5. Export Menu Audio clips: BtnPress (sa0#581), Lobby (sa0#591), MainTheme (sa0#597)
audio_env = UnityPy.load(str(source / "sharedassets0.assets"))
audio_objs = {o.path_id: o for o in audio_env.objects}
audio_data = bytearray(b"MA01")
for key, expected in [(581, "BtnPress"), (591, "Lobby"), (597, "MainTheme")]:
    clip = audio_objs[key].read()
    if clip.m_Name != expected:
        raise ValueError(f"Expected audio {expected}, got {clip.m_Name}")
    with wave.open(io.BytesIO(next(iter(clip.samples.values())))) as sound:
        if sound.getsampwidth() != 2 or not sound.getnframes():
            raise ValueError(f"Expected 16-bit PCM for {expected}")
        pcm = sound.readframes(sound.getnframes())
        audio_data.extend(struct.pack("<HII", sound.getnchannels(), sound.getframerate(), len(pcm)))
        audio_data.extend(pcm)
        print("Audio", expected, sound.getnchannels(), "ch", sound.getframerate(), "Hz", sound.getnframes(), "frames")

tmp_audio = dest / "audio.tmp"
tmp_audio.write_bytes(audio_data)
tmp_audio.replace(dest / "audio.bin")

tmp_scene = dest / "scene.tmp"
tmp_scene.write_text(json.dumps(scene, allow_nan=False))
tmp_scene.replace(dest / "scene.json")
print("Menu import OK:", len(scene["env_batches"]), "env batches,", len(scene["player_batches"]), "player batches")
