"""Import Crab Game gameplay assets (audio, StatueFinal overalls doll, RoundTimer boards,
HUD sprites, weapon catalog, and RLGL arena geometry) into ignored `target/gameplay/`.

Source assets are read directly from the local Steam install of Crab Game and never
committed to git (everything lands under `target/gameplay/`).
"""

import json
import os
import struct
import sys
import UnityPy
import numpy as np

STEAM_DATA = r"C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data"
OUT_DIR = os.path.join("target", "gameplay")
UI_DIR = os.path.join(OUT_DIR, "ui")

# Map clean logical audio keys -> Steam AudioClip asset names
AUDIO_CLIPS = {
    "green_light": "GreenLight",
    "red_light": "RedLight",
    "statue_turn": "StatueTurn",
    "statue_alarm": "StatueAlarm",
    "round_start": "RoundStart",
    "round_end": "RoundEnd",
    "punch1": "Punch1",
    "punch2": "Punch2",
    "hitmarker": "Hitmarker",
    "bullet_hit": "PlayerHit_Bullet",
    "ar_shot": "AR_Shot",
    "pistol_shot": "Pistol_Shoot",
    "revolver_shot": "Revolver_shot",
    "shotgun_shot": "Shotgun_Shoot",
    "bat_hit": "Bat_hit1",
    "swing": "Swing",
    "hit1": "Hit1",
    "equip_bat": "equip_bat",
    # Stepping Stones, Lights Out, Bomb Tag, and Lava Rise SFX
    "glass_break": "GlassBreak",
    "tag": "Tag",
    "lights": "Lights",
    "explode_player": "ExplodePlayer",
    "bomb_fuse": "BombFuse",
    "fire_damage": "FireDamage",
}

# Exact Steam UI sprites & StatueFinal textures -> (source_file, Texture2D m_Name, output_filename)
TEXTURES_TO_EXPORT = [
    ("sharedassets0.assets", "Jeff_icon", "Jeff_icon.png"),
    ("sharedassets0.assets", "HollowCircle", "HollowCircle.png"),
    ("sharedassets0.assets", "Circle", "Circle.png"),
    ("sharedassets0.assets", "vignette", "vignette.png"),
    ("sharedassets0.assets", "GradientLeftLong", "GradientLeftLong.png"),
    ("sharedassets3.assets", "Face", "StatueFace.png"),
    ("sharedassets3.assets", "Denim", "StatueDenim.png"),
    ("resources.assets", "Bat_Icon", "Bat_Icon.png"),
    ("resources.assets", "StickIcon", "StickIcon.png"),
    ("resources.assets", "Knife_Icon", "Knife_Icon.png"),
    ("resources.assets", "Pistol", "Pistol_Icon.png"),
]

# Weapon catalog matching Steam ItemData (Crab Game melee & ranged values)
WEAPONS = [
    {
        "id": "stick",
        "name": "Stick",
        "mesh_name": "Stick",
        "icon": "ui/StickIcon.png",
        "kind": "melee",
        "damage": 1.0,
        "knockback": 10.5,
        "range": 3.2,
        "cooldown": 0.42,
        "max_ammo": 0,
        "reserve_ammo": 0,
        "reload_time": 0.0,
        "use_sfx": "swing",
        "hit_sfx": "hit1",
    },
    {
        "id": "bat",
        "name": "Bat",
        "mesh_name": "Bat",
        "icon": "ui/Bat_Icon.png",
        "kind": "melee",
        "damage": 12.0,
        "knockback": 17.5,
        "range": 3.5,
        "cooldown": 0.62,
        "max_ammo": 0,
        "reserve_ammo": 0,
        "reload_time": 0.0,
        "use_sfx": "swing",
        "hit_sfx": "bat_hit",
    },
    {
        "id": "knife",
        "name": "Knife",
        "mesh_name": "Knife",
        "icon": "ui/Knife_Icon.png",
        "kind": "melee",
        "damage": 12.0,
        "knockback": 6.0,
        "range": 2.9,
        "cooldown": 0.34,
        "max_ammo": 0,
        "reserve_ammo": 0,
        "reload_time": 0.0,
        "use_sfx": "swing",
        "hit_sfx": "hit1",
    },
    {
        "id": "pistol",
        "name": "Pistol",
        "mesh_name": "Pistol_02_Cube",
        "icon": "ui/Pistol_Icon.png",
        "kind": "ranged",
        "damage": 15.0,
        "knockback": 5.5,
        "range": 120.0,
        "cooldown": 0.24,
        "max_ammo": 12,
        "reserve_ammo": 24,
        "reload_time": 1.35,
        "use_sfx": "pistol_shot",
        "hit_sfx": "bullet_hit",
    },
]


def unity_to_bevy_pos(x: float, y: float, z: float) -> list[float]:
    """Mirror Z from Unity left-handed coords to Bevy right-handed coords."""
    return [round(float(x), 4), round(float(y), 4), round(float(-z), 4)]


def export_pcm(clip_obj, out_path: str) -> dict | None:
    """Decode a Unity AudioClip (via UnityPy FMOD/pydub) into raw f32 PCM cache."""
    samples_dict = clip_obj.samples
    if not samples_dict:
        return None
    raw_wav = next(iter(samples_dict.values()))
    import io
    import wave

    with wave.open(io.BytesIO(raw_wav), "rb") as wf:
        ch = wf.getnchannels()
        sr = wf.getframerate()
        sw = wf.getsampwidth()
        frames = wf.readframes(wf.getnframes())

    if sw == 2:
        arr = np.frombuffer(frames, dtype=np.int16).astype(np.float32) / 32768.0
    elif sw == 4:
        arr = np.frombuffer(frames, dtype=np.int32).astype(np.float32) / 2147483648.0
    else:
        arr = (np.frombuffer(frames, dtype=np.uint8).astype(np.float32) - 128.0) / 128.0

    with open(out_path, "wb") as f:
        f.write(struct.pack("<II", ch, sr))
        f.write(arr.tobytes())
    return {
        "file": os.path.basename(out_path),
        "channels": ch,
        "sample_rate": sr,
        "duration": round(len(arr) / (ch * sr), 3),
    }


def export_textures():
    """Export Steam HUD sprites and StatueFinal Face/Denim textures into target/gameplay/ui/."""
    os.makedirs(UI_DIR, exist_ok=True)
    by_file: dict[str, list[tuple[str, str]]] = {}
    for fn, name, out_name in TEXTURES_TO_EXPORT:
        by_file.setdefault(fn, []).append((name, out_name))

    exported = {}
    for fn, items in by_file.items():
        wanted = {name: out_name for name, out_name in items}
        env = UnityPy.load(os.path.join(STEAM_DATA, fn))
        for obj in env.objects:
            if obj.type.name != "Texture2D":
                continue
            d = obj.read()
            if d.m_Name in wanted:
                out_name = wanted.pop(d.m_Name)
                out_path = os.path.join(UI_DIR, out_name)
                img = d.image
                img.save(out_path)
                exported[d.m_Name] = f"ui/{out_name}"
                print(f"  tex {d.m_Name} -> {out_path} ({img.width}x{img.height})")
                if not wanted:
                    break
        if wanted:
            print(f"  WARN missing textures in {fn}: {list(wanted.keys())}")
    return exported


def export_statue_meshes():
    """Export the real StatueFinal 5 skinned meshes (Face, Denim overalls, Shirt, Shoes, Hair0)
    from level4 into `target/gameplay/statue_meshes.bin`, packed in the exact 56-byte skinned
    vertex layout used by `world::models::build_skinned_bevy_mesh`."""
    from UnityPy.helpers.MeshHelper import MeshHandler

    env = UnityPy.load(os.path.join(STEAM_DATA, "level4"))
    bin_path = os.path.join(OUT_DIR, "statue_meshes.bin")
    chunks: list[bytes] = []
    byte_off = 0
    parts_meta = []

    mat_overrides = {
        "Face": {"color": [1.0, 1.0, 1.0], "texture": "ui/StatueFace.png"},
        "Socks": {"color": [0.91, 0.91, 0.91], "texture": None},
        "Denim": {"color": [1.0, 1.0, 1.0], "texture": "ui/StatueDenim.png"},
        "BodyMaterial": {"color": [0.83, 0.85, 0.62], "texture": None},
        "Shirt": {"color": [0.93, 0.93, 0.93], "texture": None},
        "Shoes": {"color": [0.68, 0.68, 0.68], "texture": None},
        "Hair": {"color": [0.16, 0.11, 0.08], "texture": None},
    }

    wanted_parts = {"_PlayerModel", "Pants", "Shirt", "Shoes", "Hair0"}
    seen = set()

    for obj in env.objects:
        if obj.type.name != "SkinnedMeshRenderer":
            continue
        d = obj.read()
        go = d.m_GameObject.read()
        if go.m_Name not in wanted_parts or go.m_Name in seen:
            continue
        seen.add(go.m_Name)

        raw_mesh = d.m_Mesh.read()
        mh = MeshHandler(raw_mesh)
        mh.process()
        verts = np.array(mh.m_Vertices, dtype=np.float64)[:, :3]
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

        bidx = np.zeros((len(verts), 4), dtype=np.uint16)
        bw = np.zeros((len(verts), 4), dtype=np.float32)
        if getattr(mh, "m_BoneIndices", None) and getattr(mh, "m_BoneWeights", None) and len(mh.m_BoneIndices) == len(verts):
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

        vb = np.column_stack([verts[:, 0], verts[:, 1], -verts[:, 2]]).astype(np.float32)
        nb = np.column_stack([norms[:, 0], norms[:, 1], -norms[:, 2]]).astype(np.float32)
        nb = nb / np.maximum(np.linalg.norm(nb, axis=1, keepdims=True), 1e-6)
        uvb = np.column_stack([uvs[:, 0], 1.0 - uvs[:, 1]]).astype(np.float32)

        mat_names = [mref.read().m_Name if mref.path_id else "Default" for mref in d.m_Materials]
        sub_meta = []
        dt = np.dtype([("p", "<f4", 3), ("n", "<f4", 3), ("u", "<f4", 2), ("j", "<u2", 4), ("w", "<f4", 4)])
        for si, tris in enumerate(parts):
            if len(tris) == 0:
                continue
            mname = mat_names[si] if si < len(mat_names) else mat_names[0]
            ov = mat_overrides.get(mname, {"color": [0.8, 0.8, 0.8], "texture": None})
            flat = tris[:, [0, 2, 1]].reshape(-1)
            arr = np.empty(len(flat), dtype=dt)
            arr["p"] = vb[flat]
            arr["n"] = nb[flat]
            arr["u"] = uvb[flat]
            arr["j"] = bidx[flat]
            arr["w"] = bw[flat]
            raw_bytes = arr.tobytes()
            chunks.append(raw_bytes)
            sub_meta.append(
                {
                    "material_name": mname,
                    "color": ov["color"],
                    "texture": ov["texture"],
                    "byte_offset": byte_off,
                    "vert_count": int(len(flat)),
                }
            )
            byte_off += len(raw_bytes)
        parts_meta.append({"name": go.m_Name, "submeshes": sub_meta})
        print(f"  statue part {go.m_Name}: {len(sub_meta)} submeshes ({sum(s['vert_count'] for s in sub_meta)} verts)")

    with open(bin_path, "wb") as f:
        for c in chunks:
            f.write(c)
    print(f"  wrote {bin_path} ({byte_off:,} bytes)")
    return parts_meta


def extract_rlgl_arena(level_id: int, name: str, statue_hips_unity: list[float], timer_y: float):
    """Build exact 1:1 arena coordinates verified from level3 / level4."""
    # SpawnZoneManager verified at x=0, z~+48..+60 in Bevy (Unity z=-60..-48);
    # SafeZone verified at Unity z=+141 (leading edge ~+132) -> Bevy z=-132.0!
    spawn_y = 6.5 if level_id == 3 else 18.0
    return {
        "level_id": level_id,
        "name": name,
        "spawn_center": [0.0, spawn_y, 52.0],
        "statue_pos": unity_to_bevy_pos(*statue_hips_unity),
        # Exact Steam ratio: StatueFinal is 1.0 of the base armature, OnlinePlayer is 0.341 -> 2.9325x!
        "statue_scale": 2.9325,
        "finish_z": -132.0,
        "freeze_seconds": 5.0,
        "round_seconds": 120.0,
        # Exact level3/level4 RoundTimer & RoundTimer (1) screen face centers in Bevy coords
        "timer_boards": [
            unity_to_bevy_pos(-29.0, timer_y, 150.7),
            unity_to_bevy_pos(20.0, timer_y, 150.7),
        ],
        "intro_description": (
            'In Red Light, Green Light, players must make it past the finish line within the time limit.\n\n'
            'Players can move when "it" says "Green Light", and must stop when "it" says "Red Light".\n\n'
            'Moving or turning your camera during Red Light gets you eliminated!'
        ),
    }


def main():
    if not os.path.isdir(STEAM_DATA):
        print(f"ERROR: Steam Crab Game_Data not found at {STEAM_DATA}", file=sys.stderr)
        sys.exit(1)

    os.makedirs(OUT_DIR, exist_ok=True)
    os.makedirs(UI_DIR, exist_ok=True)

    # 1. Export gameplay audio clips (scan resources + sharedassets0..69 until all 17 are found)
    wanted_audio = {v: k for k, v in AUDIO_CLIPS.items()}
    audio_meta = {}
    asset_files = [
        "resources.assets",
        "sharedassets0.assets",
        "sharedassets1.assets",
        "sharedassets2.assets",
        "sharedassets3.assets",
        "sharedassets4.assets",
        "sharedassets47.assets",
    ]
    for i in range(5, 70):
        asset_files.append(f"sharedassets{i}.assets")
    for fname in asset_files:
        if not wanted_audio:
            break
        p = os.path.join(STEAM_DATA, fname)
        if not os.path.exists(p):
            continue
        env = UnityPy.load(p)
        for obj in env.objects:
            if obj.type.name != "AudioClip":
                continue
            d = obj.read()
            if d.m_Name in wanted_audio:
                key = wanted_audio.pop(d.m_Name)
                out_pcm = os.path.join(OUT_DIR, f"{key}.pcm")
                info = export_pcm(d, out_pcm)
                if info:
                    audio_meta[key] = info
                    print(f"  audio {key:14s} <- {d.m_Name} ({info['duration']}s) [{fname}]")
                if not wanted_audio:
                    break

    # 2. Export real Steam HUD sprites & StatueFinal Face/Denim textures
    textures_meta = export_textures()

    # 3. Export real StatueFinal overalls skinned meshes from level4
    statue_meshes = export_statue_meshes()

    # 4. Build RLGL arenas (Desert = level3, Plains = level4) using exact measured coordinates
    rlgl_arenas = [
        extract_rlgl_arena(3, "Desert", [-2.651, 6.650, 133.592], 28.14),
        extract_rlgl_arena(4, "Plains", [-2.651, 30.250, 133.992], 46.00),
    ]

    # Measured Stepping Stones / Glass Bridge arenas (Bevy Z = -Unity Z)
    glass_arenas = [
        {
            "level": 5,
            "name": "Glass Jump",
            "tile_size": [6.0, 0.12, 4.0],
            "tile_y": 10.01,
            "left_x": -8.25,
            "right_x": 0.25,
            "row_zs": [-22.0, -32.0, -42.0, -52.0, -62.0, -72.0, -82.0, -92.0],
            "finish_z": -104.0,
            "finish_pos": [-9.5, 11.5, -114.0],
            "fall_kill_y": -14.0,
        },
        {
            "level": 45,
            "name": "Small Glass Jump",
            "tile_size": [6.0, 0.12, 4.0],
            "tile_y": 10.01,
            "left_x": -4.80,
            "right_x": 3.70,
            "row_zs": [9.10, -0.90, -10.90],
            "finish_z": -24.0,
            "finish_pos": [-6.05, 11.5, -32.9],
            "fall_kill_y": -14.0,
        },
    ]

    # Measured Floor is Lava / Lava Climb arenas (Bevy Z = -Unity Z)
    lava_arenas = [
        {
            "level": 47,
            "name": "Lava climb",
            "start_y": -15.0,
            "max_y": 37.0,
            "rise_speed": 0.68,
            "goal_pos": [56.0, 41.0, 22.0],
        },
        {
            "level": 62,
            "name": "Lanky Lava",
            "start_y": -8.9,
            "max_y": 38.0,
            "rise_speed": 0.64,
            "goal_pos": [0.0, 40.0, 0.0],
        },
        {
            "level": 30,
            "name": "Lava Run",
            "start_y": 54.0,
            "max_y": 72.0,
            "rise_speed": 0.30,
            "goal_pos": [0.0, 72.0, 0.0],
        },
    ]

    manifest = {
        "version": 4,
        "audio": audio_meta,
        "textures": textures_meta,
        "statue_meshes": statue_meshes,
        "weapons": WEAPONS,
        "rlgl_arenas": rlgl_arenas,
        "glass_arenas": glass_arenas,
        "lava_arenas": lava_arenas,
    }
    manifest_path = os.path.join(OUT_DIR, "gameplay.json")
    with open(manifest_path, "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)
    print(f"Wrote {manifest_path} (version 4, {len(audio_meta)} audio, {len(textures_meta)} textures, {len(statue_meshes)} statue parts)")


if __name__ == "__main__":
    main()
