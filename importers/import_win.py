"""Convert Crab Game's Victory Screen (level55) into local render & audio data under target/win.

Exports:
- Static playground environment batches (vertices.bin + mip-chained .rgba textures)
- Exact 4-stage camera sequence (3 spotlight cams + final reveal zoom cam) & Spot/Directional lights
- Decoded PCM audio.bin: [0]=Lights spotlight SFX, [1]=Cheering ambience, [2]=Karlsonvibe music
- OnlinePlayer spawn transform (the live skeletal Shuffling dancer comes from target/models)
"""
from __future__ import annotations

import io
import json
import os
import struct
import sys
import wave
from collections import defaultdict
from functools import cache
from pathlib import Path

import numpy as np
import UnityPy
from PIL import Image
from UnityPy.helpers.MeshHelper import MeshHandler

DEFAULT_DATA = Path(r"C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data")
DEFAULT_OUT = Path("target/win")


def xyz(v) -> np.ndarray:
    return np.array([v["x"], v["y"], v["z"]], dtype=np.float64)


def quat_mat(q) -> np.ndarray:
    x, y, z, w = q["x"], q["y"], q["z"], q["w"]
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ],
        dtype=np.float64,
    )


def mat3_to_quat_xyzw(m: np.ndarray) -> list[float]:
    tr = m[0, 0] + m[1, 1] + m[2, 2]
    if tr > 0.0:
        s = np.sqrt(tr + 1.0) * 2.0
        w = 0.25 * s
        x = (m[2, 1] - m[1, 2]) / s
        y = (m[0, 2] - m[2, 0]) / s
        z = (m[1, 0] - m[0, 1]) / s
    elif m[0, 0] > m[1, 1] and m[0, 0] > m[2, 2]:
        s = np.sqrt(1.0 + m[0, 0] - m[1, 1] - m[2, 2]) * 2.0
        w = (m[2, 1] - m[1, 2]) / s
        x = 0.25 * s
        y = (m[0, 1] + m[1, 0]) / s
        z = (m[0, 2] + m[2, 0]) / s
    elif m[1, 1] > m[2, 2]:
        s = np.sqrt(1.0 + m[1, 1] - m[0, 0] - m[2, 2]) * 2.0
        w = (m[0, 2] - m[2, 0]) / s
        x = (m[0, 1] + m[1, 0]) / s
        y = 0.25 * s
        z = (m[1, 2] + m[2, 1]) / s
    else:
        s = np.sqrt(1.0 + m[2, 2] - m[0, 0] - m[1, 1]) * 2.0
        w = (m[1, 0] - m[0, 1]) / s
        x = (m[0, 2] + m[2, 0]) / s
        y = (m[1, 2] + m[2, 1]) / s
        z = 0.25 * s
    q = np.array([x, y, z, w], dtype=np.float64)
    q /= max(np.linalg.norm(q), 1e-12)
    return [float(q[0]), float(q[1]), float(q[2]), float(q[3])]


def unity_world_to_bevy_transform(mat: np.ndarray) -> dict:
    """Convert Unity left-handed world 4x4 matrix to Bevy right-handed pos + quat(xyzw) + scale.
    Matches CBRW's Z-mirror convention: Bevy (x, y, z) = Unity (x, y, -z).
    """
    pos = [float(mat[0, 3]), float(mat[1, 3]), float(-mat[2, 3])]
    # Extract column scales & orthonormal rotation
    cols = mat[:3, :3].copy()
    sx = float(np.linalg.norm(cols[:, 0]))
    sy = float(np.linalg.norm(cols[:, 1]))
    sz = float(np.linalg.norm(cols[:, 2]))
    r_u = np.column_stack(
        [
            cols[:, 0] / max(sx, 1e-9),
            cols[:, 1] / max(sy, 1e-9),
            cols[:, 2] / max(sz, 1e-9),
        ]
    )
    # Mirror Z in basis: for a camera/light/object facing +Z in Unity, Bevy faces -Z.
    # In Bevy right-handed space with Z-mirror M = diag(1,1,-1):
    #   right_b   = M * right_u
    #   up_b      = M * up_u
    #   forward_b = M * forward_u  (so Bevy's local -Z axis = forward_b => local +Z = -forward_b)
    right_b = np.array([r_u[0, 0], r_u[1, 0], -r_u[2, 0]])
    up_b = np.array([r_u[0, 1], r_u[1, 1], -r_u[2, 1]])
    fwd_b = np.array([r_u[0, 2], r_u[1, 2], -r_u[2, 2]])
    # Bevy camera/light looks along -Z, so basis columns are (+X=right, +Y=up, +Z=-forward)
    # Wait: ensure right-handed det = +1!
    back_b = -fwd_b
    # Check det([right_b, up_b, back_b]):
    # In Unity (LH): right x up = -fwd -> after M (det -1): right_b x up_b = +fwd_b -> det([right_b, up_b, back_b]) = -1!
    # Wait: in Unity LH, X=right, Y=up, Z=forward: (1,0,0) x (0,1,0) = (0,0,1) = +fwd.
    # Under Z-mirror (x,y,-z): right_b=(1,0,0), up_b=(0,1,0), fwd_b=(0,0,-1) -> back_b=(0,0,+1).
    # Then right_b x up_b = (0,0,+1) = back_b -> det = +1! RIGHT-HANDED!
    r_cam = np.column_stack([right_b, up_b, back_b])
    if np.linalg.det(r_cam) < 0:
        r_cam[:, 0] = -r_cam[:, 0]
    return {
        "pos": pos,
        "rot_cam": mat3_to_quat_xyzw(r_cam),
        "forward": [float(fwd_b[0]), float(fwd_b[1]), float(fwd_b[2])],
        "scale": [sx, sy, sz],
    }


def decode_audio_clip(obj) -> bytes:
    clip = obj.read()
    samples = clip.samples
    if not samples:
        raise RuntimeError(f"No samples decoded for AudioClip {clip.m_Name}")
    wav_bytes = next(iter(samples.values()))
    with wave.open(io.BytesIO(wav_bytes), "rb") as w:
        ch = w.getnchannels()
        rate = w.getframerate()
        sw = w.getsampwidth()
        raw = w.readframes(w.getnframes())
    if sw != 2:
        raise RuntimeError(f"Unexpected sample width {sw} for {clip.m_Name}")
    return struct.pack("<HII", ch, rate, len(raw)) + raw


def main() -> int:
    source = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_DATA
    dest = Path(sys.argv[2]) if len(sys.argv) > 2 else DEFAULT_OUT
    dest.mkdir(parents=True, exist_ok=True)

    envs = []

    def load_file(name: str):
        p = source / name
        if not p.exists():
            return {}
        e = UnityPy.load(str(p))
        envs.append(e)
        return {o.path_id: o for o in e.objects}

    env55 = UnityPy.load(str(source / "level55"))
    envs.append(env55)
    level55 = {o.path_id: o for o in env55.objects}
    sf = list(env55.files.values())[0]
    ext_names = [os.path.basename(e.path) for e in sf.externals]
    files = {0: level55}
    for idx, ename in enumerate(ext_names, 1):
        files[idx] = load_file(ename)

    mirror = np.diag([1.0, 1.0, -1.0, 1.0])

    gos = {pid: o.read_typetree() for pid, o in level55.items() if o.type.name == "GameObject"}
    transforms_by_pid = {}
    transforms_by_go = {}
    for pid, o in level55.items():
        if o.type.name in ("Transform", "RectTransform"):
            tt = o.read_typetree()
            transforms_by_pid[pid] = tt
            transforms_by_go[tt["m_GameObject"]["m_PathID"]] = (pid, tt)

    @cache
    def world_go(gpid: int):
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

    def go_path(gpid: int) -> str:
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
    def geometry(file_id: int, path_id: int):
        raw_mesh = files[file_id][path_id].read()
        mesh = MeshHandler(raw_mesh)
        mesh.process()
        verts = np.array(mesh.m_Vertices, dtype=np.float64)[:, :3]
        norms = (
            np.array(mesh.m_Normals, dtype=np.float64)[:, :3]
            if mesh.m_Normals
            else np.tile([0.0, 1.0, 0.0], (len(verts), 1))
        )
        uvs = (
            np.array(mesh.m_UV0, dtype=np.float64)[:, :2]
            if mesh.m_UV0
            else np.zeros((len(verts), 2))
        )
        parts = [np.array(tris, dtype=int).reshape(-1, 3) for tris in mesh.get_triangles()]
        return verts, norms, uvs, parts

    tex_counter = [0]

    @cache
    def export_mip_texture(file_id: int, path_id: int):
        obj = files.get(file_id, {}).get(path_id)
        if obj is None or obj.type.name != "Texture2D":
            return None
        pixels = obj.read().image.convert("RGBA")
        tid = tex_counter[0]
        tex_counter[0] += 1
        descriptor = [tid, pixels.size[0], pixels.size[1]]
        with (dest / f"tex_{tid}.rgba").open("wb") as output:
            while True:
                output.write(pixels.tobytes())
                if pixels.size == (1, 1):
                    break
                pixels = pixels.resize(
                    (max(1, pixels.width // 2), max(1, pixels.height // 2)),
                    Image.Resampling.BOX,
                )
        return descriptor

    def get_material_props(fid: int, pid: int):
        obj = files.get(fid, {}).get(pid)
        if obj is None or obj.type.name != "Material":
            return ("default", (0.7, 0.7, 0.7), (0.0, 0.0, 0.0), None, None, None, 0.25, 0.0, 1.0, 1.0, 0.5)
        tt = obj.read_typetree()
        sp = tt.get("m_SavedProperties", {})
        colors = dict(sp.get("m_Colors", []))
        floats = dict(sp.get("m_Floats", []))
        texs = dict(sp.get("m_TexEnvs", []))
        c = colors.get("_Color", {"r": 0.8, "g": 0.8, "b": 0.8})
        e = colors.get("_EmissionColor", {"r": 0.0, "g": 0.0, "b": 0.0})

        def tex_ref(name):
            te = texs.get(name)
            if not te:
                return None
            t = te.get("m_Texture", {})
            tf, tp = t.get("m_FileID", 0), t.get("m_PathID", 0)
            if tp == 0:
                return None
            # Textures on a Material inside external file `fid` use m_FileID=0 to mean that same file!
            resolved_fid = fid if tf == 0 else tf
            return export_mip_texture(resolved_fid, tp)

        return (
            tt.get("m_Name", "mat"),
            (round(c["r"], 4), round(c["g"], 4), round(c["b"], 4)),
            (round(e["r"], 4), round(e["g"], 4), round(e["b"], 4)),
            tex_ref("_MainTex"),
            tex_ref("_BumpMap"),
            tex_ref("_OcclusionMap"),
            round(floats.get("_Glossiness", 0.35), 4),
            round(floats.get("_Metallic", 0.0), 4),
            round(floats.get("_BumpScale", 1.0), 4),
            round(floats.get("_OcclusionStrength", 1.0), 4),
            round(floats.get("_SpecularHighlights", 0.5), 4),
        )

    filters_by_go = {}
    for o in level55.values():
        if o.type.name == "MeshFilter":
            tt = o.read_typetree()
            filters_by_go[tt["m_GameObject"]["m_PathID"]] = tt["m_Mesh"]

    # Batch all static playground environment meshes (exclude OnlinePlayer so we animate it live!)
    batches_data: dict[tuple, list[np.ndarray]] = defaultdict(list)
    for o in level55.values():
        if o.type.name != "MeshRenderer":
            continue
        tt = o.read_typetree()
        if not tt.get("m_Enabled", 1):
            continue
        gpid = tt["m_GameObject"]["m_PathID"]
        path = go_path(gpid)
        if "OnlinePlayer" in path or "UI" in path or "Snow" in path:
            continue
        mesh_ref = filters_by_go.get(gpid)
        if not mesh_ref or mesh_ref["m_PathID"] == 0:
            continue
        mat_world, active = world_go(gpid)
        if not active:
            continue
        try:
            verts, norms, uvs, parts = geometry(mesh_ref["m_FileID"], mesh_ref["m_PathID"])
        except Exception:
            continue
        mats = tt.get("m_Materials", [])
        # Transform Unity world -> Bevy Z-mirrored world
        m_bevy = mirror @ mat_world
        # Normal matrix = inverse transpose of upper 3x3
        nmat = np.linalg.inv(m_bevy[:3, :3]).T
        det_neg = np.linalg.det(m_bevy[:3, :3]) < 0
        v_h = np.hstack([verts, np.ones((len(verts), 1))])
        v_b = (v_h @ m_bevy.T)[:, :3]
        n_b = norms @ nmat.T
        n_len = np.linalg.norm(n_b, axis=1, keepdims=True)
        n_b = n_b / np.maximum(n_len, 1e-9)
        uv_b = np.column_stack([uvs[:, 0], 1.0 - uvs[:, 1]])

        for si, tris in enumerate(parts):
            if len(tris) == 0:
                continue
            mref = mats[min(si, len(mats) - 1)] if mats else {"m_FileID": 0, "m_PathID": 0}
            mkey = get_material_props(mref["m_FileID"], mref["m_PathID"])
            # Make texture descriptor hashable
            hkey = (
                mkey[0],
                mkey[1],
                mkey[2],
                tuple(mkey[3]) if mkey[3] else None,
                tuple(mkey[4]) if mkey[4] else None,
                tuple(mkey[5]) if mkey[5] else None,
                mkey[6],
                mkey[7],
                mkey[8],
                mkey[9],
                mkey[10],
            )
            t_idx = tris[:, [0, 2, 1]] if det_neg else tris
            flat = t_idx.reshape(-1)
            packed = np.hstack([v_b[flat], n_b[flat], uv_b[flat]]).astype(np.float32)
            batches_data[hkey].append(packed)

    # Write vertices.bin and batch descriptors
    env_batches = []
    with (dest / "vertices.bin").open("wb") as vf:
        for hkey, chunks in batches_data.items():
            arr = np.vstack(chunks)
            vf.write(arr.tobytes())
            env_batches.append(
                {
                    "name": hkey[0],
                    "color": list(hkey[1]),
                    "glow": list(hkey[2]),
                    "count": int(len(arr)),
                    "texture": list(hkey[3]) if hkey[3] else None,
                    "normal": list(hkey[4]) if hkey[4] else None,
                    "occlusion": list(hkey[5]) if hkey[5] else None,
                    "gloss": hkey[6],
                    "metallic": hkey[7],
                    "bump": hkey[8],
                    "ao": hkey[9],
                    "specular": hkey[10],
                }
            )

    # Extract all 4 cameras + all Spot/Directional lights + OnlinePlayer + Snow (1)
    cameras = {}
    for o in level55.values():
        if o.type.name == "Camera":
            tt = o.read_typetree()
            gpid = tt["m_GameObject"]["m_PathID"]
            name = gos[gpid]["m_Name"]
            wmat, _ = world_go(gpid)
            tf = unity_world_to_bevy_transform(wmat)
            tf["fov"] = float(tt.get("field of view", 60.0))
            tf["path"] = go_path(gpid)
            cameras[name] = tf

    lights = []
    for o in level55.values():
        if o.type.name == "Light":
            tt = o.read_typetree()
            gpid = tt["m_GameObject"]["m_PathID"]
            wmat, _ = world_go(gpid)
            tf = unity_world_to_bevy_transform(wmat)
            c = tt.get("m_Color", {"r": 1, "g": 1, "b": 1})
            lights.append(
                {
                    "name": gos[gpid]["m_Name"],
                    "path": go_path(gpid),
                    "type": int(tt.get("m_Type", 1)),  # 0=Spot, 1=Directional, 2=Point
                    "color": [float(c["r"]), float(c["g"]), float(c["b"])],
                    "intensity": float(tt.get("m_Intensity", 1.0)),
                    "range": float(tt.get("m_Range", 30.0)),
                    "spot_angle": float(tt.get("m_SpotAngle", 30.0)),
                    "pos": tf["pos"],
                    "rot_cam": tf["rot_cam"],
                    "forward": tf["forward"],
                }
            )

    player_tf = None
    snow_pos = [0.5, 8.0, 4.0]
    for gpid, g in gos.items():
        if g["m_Name"] == "OnlinePlayer":
            wmat, _ = world_go(gpid)
            player_tf = unity_world_to_bevy_transform(wmat)
        elif g["m_Name"] == "Snow (1)":
            wmat, _ = world_go(gpid)
            snow_pos = [float(wmat[0, 3]), float(wmat[1, 3]), float(-wmat[2, 3])]

    # Decode 3 PCM AudioClips: Lights (sa2#113), Cheering (sa55#5), Karlsonvibe (sa7#7)
    sa0 = load_file("sharedassets0.assets")
    sa2 = load_file("sharedassets2.assets")
    sa55 = load_file("sharedassets55.assets")
    sa7 = load_file("sharedassets7.assets")
    audio_clips = [
        ("Lights", sa2[113]),
        ("Cheering", sa55[5]),
        ("Karlsonvibe", sa7[7]),
    ]
    with (dest / "audio.bin").open("wb") as af:
        for cname, obj in audio_clips:
            af.write(decode_audio_clip(obj))

    # Export official Jeff Dollar Bill (`sharedassets55.assets#3: Money`) & soft round snow (`sa0#261: Circle`)
    if 3 in sa55 and sa55[3].type.name == "Texture2D":
        sa55[3].read().image.convert("RGBA").save(dest / "money.png", format="PNG")
    if 261 in sa0 and sa0[261].type.name == "Texture2D":
        sa0[261].read().image.convert("RGBA").save(dest / "snow_circle.png", format="PNG")

    manifest = {
        "version": "1",
        "env_batches": env_batches,
        "cameras": cameras,
        "lights": lights,
        "player": player_tf,
        "snow_pos": snow_pos,
    }
    (dest / "win.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(
        f"Exported Victory Screen (level55): {len(env_batches)} env batches, "
        f"{len(cameras)} cameras, {len(lights)} lights, 3 PCM clips -> {dest}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
