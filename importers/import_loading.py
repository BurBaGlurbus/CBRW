"""Import Crab Game's Loading Screen (level1), all 62 Map thumbnails, and all 19 GameModeData rules.

Writes only into the ignored target/loading/ cache directory (no proprietary assets in git).
"""
from __future__ import annotations

import json
import os
import re
import struct
import sys
from pathlib import Path

import UnityPy

DEFAULT_DATA = Path(r"C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data")
OUT_DIR = Path("target/loading")


def read_unity_string(raw: bytes, offset: int) -> tuple[str, int]:
    if offset + 4 > len(raw):
        return "", offset
    length = struct.unpack_from("<i", raw, offset)[0]
    if length < 0 or offset + 4 + length > len(raw):
        return "", offset + 4
    s = raw[offset + 4 : offset + 4 + length].decode("utf-8", "ignore")
    aligned = offset + 4 + ((length + 3) & ~3)
    return s, aligned


def save_texture(obj, out_path: Path, max_dim: int | None = None) -> tuple[int, int]:
    tex = obj.read()
    img = tex.image
    if max_dim and max(img.width, img.height) > max_dim:
        scale = max_dim / max(img.width, img.height)
        img = img.resize(
            (max(1, int(img.width * scale)), max(1, int(img.height * scale)))
        )
    out_path.parent.mkdir(parents=True, exist_ok=True)
    img.save(out_path, format="PNG", optimize=False)
    return img.width, img.height


def slugify(name: str) -> str:
    return re.sub(r"[^a-z0-9]+", "_", name.lower()).strip("_")


def main() -> int:
    data_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_DATA
    out_dir = Path(sys.argv[2]) if len(sys.argv) > 2 else OUT_DIR
    out_dir.mkdir(parents=True, exist_ok=True)
    thumbs_dir = out_dir / "thumbs"
    ui_dir = out_dir / "ui"
    thumbs_dir.mkdir(parents=True, exist_ok=True)
    ui_dir.mkdir(parents=True, exist_ok=True)

    env0 = UnityPy.load(str(data_dir / "sharedassets0.assets"))
    by_pid0 = {o.path_id: o for o in env0.objects}

    # 1. Export Loading Screen + Win Screen UI textures from sharedassets0.assets
    ui_tex_ids = {
        "GradientLeftLong": 267,
        "GradientLeft": 393,
        "GradientBottLong": 144,
        "vignette": 307,
        "HollowCircle": 167,
        "Circle": 261,
        "Logo_Full_Glow": 340,
    }
    ui_textures: dict[str, list[int]] = {}
    for key, pid in ui_tex_ids.items():
        obj = by_pid0.get(pid)
        if obj and obj.type.name == "Texture2D":
            w, h = save_texture(obj, ui_dir / f"{key}.png")
            ui_textures[key] = [w, h]

    # 2. Export all 19 GameModeData ScriptableObjects (ggm#1081)
    # Binary layout after asset_name:
    #   int32 mode_id, int32 max_players, int32 short_time, int32 med_time, int32 long_time, int32 is_team (24 bytes)
    #   string mode_name, string mode_description, Array<PPtr<Map>> compatible_maps
    game_modes: list[dict] = []
    map_pid_to_modes: dict[int, list[str]] = {}
    for o in env0.objects:
        if o.type.name != "MonoBehaviour":
            continue
        raw = o.get_raw_data()
        if len(raw) < 60:
            continue
        _, gpid = struct.unpack_from("<iq", raw, 0)
        _, spid = struct.unpack_from("<iq", raw, 16)
        if gpid != 0 or spid != 1081:
            continue
        asset_name, off = read_unity_string(raw, 28)
        mode_id = struct.unpack_from("<i", raw, off)[0] if off + 4 <= len(raw) else 0
        # Scan forward after the 6 header ints (off + 24) for the first valid printable string
        name_off = off + 24
        display_name, off2 = read_unity_string(raw, name_off)
        if not display_name or not all(32 <= ord(c) < 127 for c in display_name):
            # Fallback: scan 4-byte aligned offsets
            display_name, off2 = asset_name, name_off
            for cand in range(off + 4, min(len(raw) - 8, off + 48), 4):
                s, nxt = read_unity_string(raw, cand)
                if 2 <= len(s) <= 48 and all(32 <= ord(c) < 127 for c in s):
                    display_name, off2 = s, nxt
                    break
        desc, off3 = read_unity_string(raw, off2)
        display_name = display_name.strip() or asset_name
        desc = desc.replace("\r\n", "\n").replace("\r", "\n").strip()
        lines = []
        for line in desc.split("\n"):
            s = line.strip()
            if not s:
                continue
            s = s.lstrip("\u2022\u00b7\ufffd-*• ").strip()
            if s:
                lines.append(f"- {s}")
        # Read compatible Map PPtrs after description
        compat_pids: list[int] = []
        if off3 + 4 <= len(raw):
            cnt = struct.unpack_from("<i", raw, off3)[0]
            if 0 < cnt < 100 and off3 + 4 + cnt * 12 <= len(raw):
                for i in range(cnt):
                    fid, mpid = struct.unpack_from("<iq", raw, off3 + 4 + i * 12)
                    if fid == 0 and mpid in by_pid0:
                        compat_pids.append(mpid)
                        map_pid_to_modes.setdefault(mpid, []).append(display_name)
        entry = {
            "path_id": o.path_id,
            "asset_name": asset_name,
            "mode_id": mode_id,
            "name": display_name,
            "description": "\n\n".join(lines) if lines else "- Explore the map freely",
            "compatible_map_pids": compat_pids,
        }
        game_modes.append(entry)
    game_modes.sort(key=lambda m: m["name"].lower())

    # 3. Export all 62 Map ScriptableObjects (ggm#288) and their 1920x1080 thumbnails
    maps: list[dict] = []
    exported_thumbs: dict[int, str] = {}
    for o in env0.objects:
        if o.type.name != "MonoBehaviour":
            continue
        raw = o.get_raw_data()
        if len(raw) < 40:
            continue
        _, gpid = struct.unpack_from("<iq", raw, 0)
        _, spid = struct.unpack_from("<iq", raw, 16)
        if gpid != 0 or spid != 288:
            continue
        asset_name, off = read_unity_string(raw, 28)
        display_name, off2 = read_unity_string(raw, off)
        if not display_name and off + 4 < len(raw):
            display_name, off2 = read_unity_string(raw, off + 4)
        display_name = display_name.strip() or asset_name

        tex_pid = None
        tex_name = None
        for pos in range(off, len(raw) - 11, 4):
            fid, pid = struct.unpack_from("<iq", raw, pos)
            if fid != 0:
                continue
            target = by_pid0.get(pid)
            if target is not None and target.type.name == "Texture2D":
                tex_pid = pid
                tex_name = target.read().m_Name
                break

        thumb_file = None
        if tex_pid is not None:
            if tex_pid not in exported_thumbs:
                fname = f"{slugify(tex_name or display_name)}_{tex_pid}.png"
                save_texture(by_pid0[tex_pid], thumbs_dir / fname, max_dim=1920)
                exported_thumbs[tex_pid] = fname
            thumb_file = exported_thumbs[tex_pid]

        maps.append(
            {
                "path_id": o.path_id,
                "asset_name": asset_name,
                "name": display_name,
                "slug": slugify(display_name),
                "thumb": thumb_file,
                "modes": map_pid_to_modes.get(o.path_id, []),
            }
        )

    # Also ensure Winter Dorm thumbnail (`MapImages_0017_Dorm`) is registered for Waiting room
    dorm_thumb = next(
        (m["thumb"] for m in maps if m["thumb"] and "dorm" in m["thumb"].lower()), None
    )
    if dorm_thumb is None:
        for o in env0.objects:
            if o.type.name == "Texture2D" and "dorm" in o.read().m_Name.lower():
                fname = f"{slugify(o.read().m_Name)}_{o.path_id}.png"
                save_texture(o, thumbs_dir / fname, max_dim=1920)
                exported_thumbs[o.path_id] = fname
                dorm_thumb = fname
                break
    if dorm_thumb and not any(m["slug"] == "waiting_room" for m in maps):
        maps.append(
            {
                "path_id": 0,
                "asset_name": "Dorm",
                "name": "Waiting room",
                "slug": "waiting_room",
                "thumb": dorm_thumb,
                "modes": ["Waiting Room"],
            }
        )

    manifest = {
        "version": "1",
        "ui_textures": ui_textures,
        "game_modes": game_modes,
        "maps": maps,
    }
    (out_dir / "loading.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(
        f"Exported Loading Screen assets: {len(ui_textures)} UI textures, "
        f"{len(game_modes)} game modes, {len(maps)} maps ({len(exported_thumbs)} thumbnails) -> {out_dir}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
