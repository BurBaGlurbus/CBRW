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

from menu_snow import read_snow
from unity_fonts import read_font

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


# 2. The figure of the player ("CosmeticsPlayer"), in the axes of that object. It only stands in for
# the real one of `source/lobby/figures/menu.rs` until that can be drawn, for example while
# `import_models.py` runs at the first start. Then one takes the place of the other, so both have to
# look alike: the usual clothes in the first moment of the clip "Idle2".
cosmetics_go = next(pid for pid, g in gos.items() if g["m_Name"] == "CosmeticsPlayer")
cosmetics_world, _ = world_go(cosmetics_go)
cosmetics_inv = np.linalg.inv(cosmetics_world)

# The clip only knows muscles. Unity turns them into bones, and `source/lobby/figures/human.rs` does the
# same. These are its results for that moment, in Unity's axes: how every bone is turned against its
# parent, and the place of the hips.
IDLE_HIPS = (0.00844, 0.09845, 0.35128)
IDLE_TURNS = {
    "Hips": (0.70195, -0.02092, -0.00545, 0.71189),
    "Leg.L": (-0.03675, 0.09452, 0.99263, 0.06630),
    "Foot.L": (-0.14867, 0.72508, -0.13463, 0.65881),
    "Toe.L": (0.51508, -0.39570, 0.52804, 0.54708),
    "Leg.R": (0.05309, 0.08920, 0.99240, -0.06603),
    "Foot.R": (-0.13736, -0.71745, 0.10791, 0.67436),
    "Toe.R": (0.48766, 0.42582, -0.53443, 0.54337),
    "Spine": (-0.01534, 0.00318, -0.00244, 0.99987),
    "Chest": (0.01879, 0.02550, 0.00054, 0.99950),
    "Upper Chest": (0.01500, 0.02551, -0.00021, 0.99956),
    "Neck": (-0.02617, -0.01256, 0.01459, 0.99947),
    "Head": (0.07651, 0.00230, -0.03392, 0.99649),
    "Jaw_lower": (0.76616, 0.00000, 0.00000, 0.64265),
    "Shoulder.L": (-0.02930, -0.04195, 0.75019, 0.65924),
    "Upper Arm.L": (0.11535, -0.16672, 0.54651, 0.81254),
    "Lower Arm.L": (0.21470, 0.64093, 0.19818, 0.70981),
    "Hand.L": (-0.08981, -0.00105, -0.13308, 0.98703),
    "Shoulder.R": (0.03061, -0.02338, -0.75092, 0.65927),
    "Upper Arm.R": (0.10652, 0.15110, -0.54041, 0.82084),
    "Lower Arm.R": (0.22143, -0.66029, -0.20450, 0.68787),
    "Hand.R": (0.00261, -0.01512, 0.14670, 0.98906),
}


@cache
def posed_bone_world(tf_pid):
    t = transforms_by_pid[tf_pid]
    gpid = t["m_GameObject"]["m_PathID"]
    gname = gos[gpid]["m_Name"]
    rot = dict(zip("xyzw", IDLE_TURNS[gname])) if gname in IDLE_TURNS else t["m_LocalRotation"]
    mat = np.eye(4)
    mat[:3, :3] = quat_mat(rot) * xyz(t["m_LocalScale"])
    mat[:3, 3] = IDLE_HIPS if gname == "Hips" else xyz(t["m_LocalPosition"])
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


# The scene still wears the hair "Protagonist". `OnlinePlayerCosmetics.SetHair` 0xFA7100 puts the usual
# one ("Jeff Hair", sa0#937) in its place at once if the player has not chosen any: its mesh and material.
USUAL_HAIR = dict(
    m_Mesh=dict(m_FileID=2, m_PathID=480),
    m_Materials=[dict(m_FileID=2, m_PathID=61)],
)


def skin_smr(smr_pid, usual):
    smr = level0[smr_pid].read_typetree() | usual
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

    # Every corner follows its strongest bone alone, as in `build_skin` of `figures/models.rs`.
    strongest = indices[np.arange(n), np.argmax(weights, axis=1)]
    mats = bone_mats[np.clip(strongest, 0, len(bone_mats) - 1)]  # (N, 4, 4)
    v_h = np.hstack([verts, np.ones((n, 1))])  # (N, 4)
    out_v = np.einsum("nij,nj->ni", mats[:, :3, :4], v_h)
    out_n = np.einsum("nij,nj->ni", mats[:, :3, :3], norms[:, :3])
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
for smr_pid, usual in ((1669, {}), (1674, {}), (1677, {}), (1675, USUAL_HAIR)):  # _PlayerModel, Sweater, Pants, Hair1
    by_mat, pv = skin_smr(smr_pid, usual)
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


# 3. Export UI textures
for bank, key, expected, filename in [
    (sa0, 340, "Logo_Full_Glow", "logo"),
    (sa0, 267, "GradientLeftLong", "gradient_left"),
    (sa0, 307, "vignette", "vignette"),
    (sa0, 222, "SquareShadow", "square_shadow"),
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
scene["fonts"]["roboto_bold"] = read_font(sa0[1079].get_raw_data(), "Roboto")
scene["fonts"]["roboto_italic"] = read_font(sa0[1081].get_raw_data(), "Roboto")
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

# 6. The snow
scene["snow"] = read_snow(source, dest)

tmp_scene = dest / "scene.tmp"
tmp_scene.write_text(json.dumps(scene, allow_nan=False))
tmp_scene.replace(dest / "scene.json")
print("Menu import OK:", len(scene["env_batches"]), "env batches,", len(scene["player_batches"]), "player batches")
