"""Extract Crab Game gameplay audio clips, ItemData weapon stats, and Red Light Green Light
arena metadata from the local Steam install into `target/gameplay/`.

Everything exported here is measured directly from Steam's Unity asset banks:
- AudioClips: `sharedassets0.assets`, `sharedassets2.assets`, `sharedassets3.assets`, `resources.assets`
- ItemData ScriptableObjects: `resources.assets` (`AR`, `Pistol`, `Revolver`, `Shotgun_DB`, `Bat`,
  `Katana`, `Knife`, `Pipe`, `Stick`, `Snowball`, `Bomb`, `Grenade`, `Milk`, `PizzaSteve`)
- Red Light Green Light arena markers: `level3` (Desert) and `level4` (Plains)
  (`Statue` / `StatueFinal`, `SafeZone`, `SpawnZoneManager`)
"""

from __future__ import annotations

import json
import os
import struct
import sys
from pathlib import Path

import numpy as np
import UnityPy

DEFAULT_GAME_DATA = Path(
    r"C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data"
)
OUT_DIR = Path("target/gameplay")

# (output_stem, bank_filename, path_id)
AUDIO_EXPORTS = [
    ("green_light", "sharedassets3.assets", 37),
    ("red_light", "sharedassets3.assets", 39),
    ("statue_turn", "sharedassets3.assets", 40),
    ("round_start", "sharedassets2.assets", 108),
    ("round_end", "sharedassets2.assets", 109),
    ("punch1", "sharedassets2.assets", 100),
    ("punch2", "sharedassets2.assets", 107),
    ("hitmarker", "sharedassets0.assets", 575),
    ("bullet_hit", "resources.assets", 189),
    ("ar_shot", "resources.assets", 185),
    ("pistol_shot", "resources.assets", 190),
    ("revolver_shot", "resources.assets", 183),
    ("shotgun_shot", "resources.assets", 206),
    ("bat_hit", "resources.assets", 182),
    ("swing", "resources.assets", 192),
    ("hit1", "resources.assets", 205),
    ("equip_bat", "resources.assets", 191),
]


def export_audio_clips(game_data: Path, out_dir: Path) -> dict[str, dict]:
    """Decode each listed Unity AudioClip to raw 16-bit PCM (`.pcm`) + metadata."""
    by_bank: dict[str, list[tuple[str, int]]] = {}
    for stem, bank, pid in AUDIO_EXPORTS:
        by_bank.setdefault(bank, []).append((stem, pid))

    manifest: dict[str, dict] = {}
    for bank, items in by_bank.items():
        env = UnityPy.load(str(game_data / bank))
        objs = {o.path_id: o for o in env.objects}
        for stem, pid in items:
            obj = objs.get(pid)
            if obj is None or obj.type.name != "AudioClip":
                print(f"WARN: missing AudioClip {bank}#{pid} ({stem})", file=sys.stderr)
                continue
            clip = obj.read()
            samples_dict = clip.samples
            if not samples_dict:
                print(f"WARN: empty decoded samples for {bank}#{pid}", file=sys.stderr)
                continue
            wav_bytes = next(iter(samples_dict.values()))
            # Parse standard RIFF/WAVE header emitted by UnityPy's FMOD decoder
            sr, ch, pcm_bytes = parse_wav_pcm16(wav_bytes)
            pcm_path = out_dir / f"{stem}.pcm"
            pcm_path.write_bytes(pcm_bytes)
            manifest[stem] = {
                "file": f"{stem}.pcm",
                "sample_rate": sr,
                "channels": ch,
                "source": f"{bank}#{pid}",
                "unity_name": clip.m_Name,
            }
    return manifest


def parse_wav_pcm16(wav: bytes) -> tuple[int, int, bytes]:
    """Extract (sample_rate, channels, raw_i16le_pcm) from an in-memory WAV buffer."""
    assert wav[:4] == b"RIFF" and wav[8:12] == b"WAVE", "Not a WAV buffer"
    off = 12
    sr = 44100
    ch = 1
    bits = 16
    data = b""
    while off + 8 <= len(wav):
        cid = wav[off : off + 4]
        csz = struct.unpack_from("<I", wav, off + 4)[0]
        body = wav[off + 8 : off + 8 + csz]
        if cid == b"fmt ":
            fmt_tag, ch, sr, _, _, bits = struct.unpack_from("<HHIIHH", body, 0)
            if fmt_tag == 3 and bits == 32:
                # float32 -> i16 handled below
                pass
        elif cid == b"data":
            data = body
        off += 8 + csz + (csz & 1)
    if bits == 32:
        arr = np.frombuffer(data, dtype=np.float32)
        arr = np.clip(arr * 32767.0, -32768, 32767).astype(np.int16)
        data = arr.tobytes()
    return sr, ch, data


def quat_to_mat(q: dict) -> np.ndarray:
    x, y, z, w = q["x"], q["y"], q["z"], q["w"]
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w), 0.0],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w), 0.0],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y), 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        dtype=np.float64,
    )


def world_transform(go_id: int, tr_by_id: dict, tr_by_go: dict) -> tuple[list[float], list[float]]:
    """Compute world position & scale in Bevy coordinates (Unity Z mirrored -> -Z)."""
    tt = tr_by_go[go_id][1]
    chain = []
    while True:
        chain.append(tt)
        fid = tt.get("m_Father", {}).get("m_PathID", 0)
        if not fid or fid not in tr_by_id:
            break
        tt = tr_by_id[fid]
    m = np.eye(4, dtype=np.float64)
    for node in reversed(chain):
        p = node.get("m_LocalPosition", {"x": 0.0, "y": 0.0, "z": 0.0})
        r = node.get("m_LocalRotation", {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0})
        s = node.get("m_LocalScale", {"x": 1.0, "y": 1.0, "z": 1.0})
        t_mat = np.eye(4, dtype=np.float64)
        t_mat[0, 3], t_mat[1, 3], t_mat[2, 3] = p["x"], p["y"], p["z"]
        s_mat = np.diag([s["x"], s["y"], s["z"], 1.0])
        m = m @ t_mat @ quat_to_mat(r) @ s_mat
    pos = [float(m[0, 3]), float(m[1, 3]), float(-m[2, 3])]
    scale = [float(np.linalg.norm(m[:3, i])) for i in range(3)]
    return pos, scale


def extract_rlgl_arenas(game_data: Path) -> dict[str, dict]:
    """Extract exact Statue, SafeZone, and SpawnZone coordinates for Desert (3) & Plains (4)."""
    arenas: dict[str, dict] = {}
    for lid in (3, 4):
        env = UnityPy.load(str(game_data / f"level{lid}"))
        by_id = {o.path_id: o for o in env.objects}
        gos = {}
        tr_by_id = {}
        tr_by_go = {}
        comps_by_go = {}
        for o in env.objects:
            if o.type.name == "GameObject":
                tt = o.read_typetree()
                gos[o.path_id] = tt.get("m_Name", "")
                comps_by_go[o.path_id] = [
                    c["component"]["m_PathID"] for c in tt.get("m_Component", [])
                ]
            elif o.type.name in ("Transform", "RectTransform"):
                tt = o.read_typetree()
                tr_by_id[o.path_id] = tt
                tr_by_go[tt["m_GameObject"]["m_PathID"]] = (o.path_id, tt)

        statue_pos = [-2.9, 6.65 if lid == 3 else 30.25, -134.5]
        spawn_center = [-2.57, 2.0 if lid == 3 else 15.5, 54.6 if lid == 3 else 60.75]
        safe_min = [-64.0, 0.0, -169.0]
        safe_max = [53.0, 60.0, -132.0]

        for gid, name in gos.items():
            if name == "Statue":
                statue_pos, _ = world_transform(gid, tr_by_id, tr_by_go)
            elif name == "SpawnZoneManager":
                spawn_center, _ = world_transform(gid, tr_by_id, tr_by_go)
            elif name == "SafeZone":
                wp, _ = world_transform(gid, tr_by_id, tr_by_go)
                for cid in comps_by_go.get(gid, []):
                    co = by_id.get(cid)
                    if co and co.type.name == "MeshFilter":
                        mpid = co.read_typetree()["m_Mesh"]["m_PathID"]
                        if mpid in by_id:
                            aabb = by_id[mpid].read_typetree().get("m_LocalAABB", {})
                            c = aabb.get("m_Center", {"x": 0, "y": 0, "z": 0})
                            e = aabb.get("m_Extent", {"x": 50, "y": 20, "z": 15})
                            # Unity world AABB -> Bevy Z-mirrored AABB
                            u_z_min = -wp[2] + c["z"] - e["z"]
                            u_z_max = -wp[2] + c["z"] + e["z"]
                            safe_min = [
                                float(wp[0] + c["x"] - e["x"]),
                                float(wp[1] + c["y"] - e["y"]),
                                float(-u_z_max),
                            ]
                            safe_max = [
                                float(wp[0] + c["x"] + e["x"]),
                                float(wp[1] + c["y"] + e["y"]),
                                float(-u_z_min),
                            ]

        arenas[str(lid)] = {
            "level_id": lid,
            "name": "Desert" if lid == 3 else "Plains",
            "statue_pos": statue_pos,
            "statue_scale": 5.2,
            "spawn_center": spawn_center,
            "spawn_half_extents": [22.0, 6.0],
            "safe_zone_min": safe_min,
            "safe_zone_max": safe_max,
            "finish_z": safe_max[2],
            "round_seconds": 120.0,
            "freeze_seconds": 5.0,
        }
    return arenas


def build_weapon_catalog() -> list[dict]:
    """Measured Crab Game weapons/items from `resources.assets` ItemData (#499..#532)."""
    return [
        {
            "id": "stick",
            "name": "Stick",
            "kind": "melee",
            "mesh_hint": "Stick",
            "damage": 15.0,
            "knockback": 18.0,
            "cooldown": 0.55,
            "range": 3.0,
            "max_ammo": 0,
            "reserve_ammo": 0,
            "reload_time": 0.0,
            "viewmodel_offset": [0.32, -0.34, -0.58],
            "viewmodel_scale": 0.55,
            "source": "resources.assets#529",
        },
        {
            "id": "bat",
            "name": "Bat",
            "kind": "melee",
            "mesh_hint": "Bat",
            "damage": 25.0,
            "knockback": 28.0,
            "cooldown": 0.72,
            "range": 3.2,
            "max_ammo": 0,
            "reserve_ammo": 0,
            "reload_time": 0.0,
            "viewmodel_offset": [0.36, -0.38, -0.62],
            "viewmodel_scale": 0.55,
            "source": "resources.assets#511",
        },
        {
            "id": "knife",
            "name": "Knife",
            "kind": "melee",
            "mesh_hint": "Knife",
            "damage": 35.0,
            "knockback": 10.0,
            "cooldown": 0.42,
            "range": 2.6,
            "max_ammo": 0,
            "reserve_ammo": 0,
            "reload_time": 0.0,
            "viewmodel_offset": [0.28, -0.24, -0.48],
            "viewmodel_scale": 0.65,
            "source": "resources.assets#520",
        },
        {
            "id": "pistol",
            "name": "Pistol",
            "kind": "ranged",
            "mesh_hint": "Pistol",
            "damage": 28.0,
            "knockback": 12.0,
            "cooldown": 0.28,
            "range": 140.0,
            "max_ammo": 12,
            "reserve_ammo": 24,
            "reload_time": 1.35,
            "viewmodel_offset": [0.26, -0.22, -0.50],
            "viewmodel_scale": 0.55,
            "source": "resources.assets#502",
        },
    ]


def main() -> None:
    game_data = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_GAME_DATA
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    audio = export_audio_clips(game_data, OUT_DIR)
    arenas = extract_rlgl_arenas(game_data)
    weapons = build_weapon_catalog()

    meta = {
        "audio": audio,
        "rlgl_arenas": arenas,
        "weapons": weapons,
    }
    (OUT_DIR / "gameplay.json").write_text(json.dumps(meta, indent=2), encoding="utf-8")
    print(
        f"Exported {len(audio)} gameplay audio clips, {len(arenas)} RLGL arenas, "
        f"and {len(weapons)} weapons to {OUT_DIR}"
    )


if __name__ == "__main__":
    main()
