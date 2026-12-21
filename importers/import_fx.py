"""Read the supported Steam build, writing only the local movement cache."""
import io
import struct
import sys
import wave
from pathlib import Path

import UnityPy


def objects(folder, index):
    path = folder / f"sharedassets{index}.assets"
    return {o.path_id: o for o in UnityPy.load(str(path)).objects}


def extract(folder):
    common = objects(folder, 0)
    level = objects(folder, 2)
    data = bytearray(b"FX01")
    # PlayerStep component 1209 has two clip arrays, wood then grass.
    refs = common[1209].get_raw_data()
    for i, name in enumerate(["wood1", "wood2", "wood3", "wood4", "grass1", "grass2"]):
        offset = 52 + 12*i + (4 if i >= 4 else 0)
        file_id, key = struct.unpack_from("<iq", refs, offset)
        if file_id != 0:
            raise ValueError("External step clip")
        append_clip(data, common[key], "Footstep_" + name)
    for key, name in [(117, "StartSlide"), (116, "Sliding"), (110, "FallDamage")]:
        append_clip(data, level[key], name)

    renderer = common[728].read_typetree()
    mesh = common[renderer["m_Mesh"]["m_PathID"]].read()
    if mesh.m_Name != "Icosphere" or common[692].peek_name() != "PlayerStep":
        raise ValueError("Unsupported PlayerStep prefab")
    # UnityPy exports right-handed OBJ coordinates and winding.
    vertices = []
    for line in mesh.export().splitlines():
        fields = line.split()
        if line.startswith("v "):
            vertices.append(struct.pack("<3f", *map(float, fields[1:])))
        elif line.startswith("f "):
            if len(fields) != 4:
                raise ValueError("Expected triangles")
            for item in fields[1:]:
                data.extend(vertices[int(item.split("/")[0])-1])
    return data


def append_clip(data, obj, name):
    clip = obj.read()
    if clip.m_Name != name:
        raise ValueError(f"Unsupported Steam build, expected {name}, got {clip.m_Name}")
    with wave.open(io.BytesIO(next(iter(clip.samples.values())))) as sound:
        if sound.getsampwidth() != 2 or not sound.getnframes():
            raise ValueError(f"Expected 16-bit PCM for {name}")
        pcm = sound.readframes(sound.getnframes())
        data.extend(struct.pack("<HII", sound.getnchannels(), sound.getframerate(), len(pcm)))
        data.extend(pcm)
        print(name, sound.getnframes(), "frames")


if __name__ == "__main__":
    result = extract(Path(sys.argv[1]))
    dest = Path(sys.argv[2])
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_suffix(".tmp")
    tmp.write_bytes(result)
    tmp.replace(dest)
