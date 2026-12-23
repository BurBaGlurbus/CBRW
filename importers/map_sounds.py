"""The sounds that a map has of its own: its ambience, radios, the hum of the walls of light in
King of the Hill and of the statue, and the music of a film. `import_map.py` writes them into
`scene.json`; `source/map/sounds/mod.rs` plays them.

Only sources that play by themselves count (`m_PlayOnAwake`). Whatever a script starts is part of
the script's work, see `source/lobby/effects/sounds.rs`."""
import os

from import_fx import append_clip
from unity_assets import BankLoader

# A boulder comes later and brings its sound with it: `source/lobby/effects/maps.rs`.
ROLLS_IN = "boulder"

# `AudioSource.rolloffMode`
LOGARITHMIC, LINEAR, CUSTOM = range(3)

# Pitch of a low pass whose curve has the value 1, in Hz (`AudioLowPassFilter`).
HIGHEST_EDGE = 22000.0

# Names of the settings of an `AudioReverbFilter` in `source/sound/reverb.rs`. The room's level for
# low tones is 0 everywhere, so it is left out.
ACOUSTICS = {
    "dry": "m_DryLevel",
    "room": "m_Room",
    "room_hf": "m_RoomHF",
    "decay": "m_DecayTime",
    "decay_hf_ratio": "m_DecayHFRatio",
    "reflections": "m_ReflectionsLevel",
    "reflections_delay": "m_ReflectionsDelay",
    "reverb": "m_ReverbLevel",
    "reverb_delay": "m_ReverbDelay",
    "diffusion": "m_Diffusion",
    "density": "m_Density",
    "hf_edge": "m_HFReference",
}


class Clips:
    """Writes every clip once for all maps, as `[channels u16][rate u32][bytes u32][samples i16]`."""

    def __init__(self, source, folder):
        self.source = source
        self.folder = folder
        # UnityPy mixes up the files behind textures and sounds if both come from one loader.
        self._loader = None

    def keep(self, bank, path_id):
        """Name of the file with a clip."""
        name = f"{bank.stem}_{path_id}"
        file = self.folder / f"{name}.pcm"
        if not file.exists():
            self._loader = self._loader or BankLoader(self.source)
            clip = self._loader.objects(self._loader.load_file(bank))[path_id]
            content = bytearray()
            append_clip(content, clip, clip.peek_name())
            self.folder.mkdir(parents=True, exist_ok=True)
            # Two importers can meet at a clip that their maps share.
            tmp = file.with_suffix(f".{os.getpid()}.tmp")
            tmp.write_bytes(content)
            tmp.replace(file)
        return name


def reach_of(source):
    """How loud a source is over the distance."""
    near, far = float(source["MinDistance"]), float(source["MaxDistance"])
    if source["rolloffMode"] == LOGARITHMIC:
        return {"kind": "falling", "near": near}
    if source["rolloffMode"] == LINEAR:
        slope = -far / (far - near)
        return {"kind": "curve", "far": far, "keys": [[near / far, 1.0, slope], [1.0, 0.0, slope]]}
    keys = source["rolloffCustomCurve"]["m_Curve"]
    if any(key["inSlope"] != key["outSlope"] or key["weightedMode"] for key in keys):
        raise ValueError("A curve of an AudioSource has a corner or weights")
    return {
        "kind": "curve",
        "far": far,
        "keys": [[float(key[name]) for name in ("time", "value", "outSlope")] for key in keys],
    }


def filter_of(scene, gpid):
    """The filter behind a source. No source of the maps has two."""
    for kind, pid in scene.parts_of(gpid):
        if not (kind.startswith("Audio") and kind.endswith("Filter")):
            continue
        values = scene.tree(pid)
        if not values["m_Enabled"]:
            continue
        if kind == "AudioReverbFilter":
            return {"kind": "reverb"} | {
                name: float(values[field]) for name, field in ACOUSTICS.items()
            }
        if kind == "AudioHighPassFilter":
            edge, quality = values["m_CutoffFrequency"], values["m_HighpassResonanceQ"]
            return {"kind": "high_pass", "edge": float(edge), "quality": float(quality)}
        if kind == "AudioLowPassFilter":
            edge = HIGHEST_EDGE * values["lowpassLevelCustomCurve"]["m_Curve"][0]["value"]
            quality = float(values["m_LowpassResonanceQ"])
            return {"kind": "low_pass", "edge": edge, "quality": quality}
        raise ValueError(f"Unknown filter {kind}")
    return None


def walls_of(rules):
    """What walls do to a source with the script `DiffuseAudio`, by its object."""
    found = {}
    for _, gpid, fields in rules.scripts.of("DiffuseAudio"):
        starts_silent, behind = fields.bool(), fields.float()
        found[gpid] = {"starts_silent": starts_silent, "volume": behind}
    return found


def map_sounds(source, rules, folder):
    """All sounds that a map plays by itself."""
    clips, walls = Clips(source, folder), walls_of(rules)
    sounds = []
    for scene, component, _, gpid, part, matrix in rules.components("AudioSource"):
        clip = component["m_audioClip"]
        if not component["m_PlayOnAwake"] or not clip["m_PathID"]:
            continue
        if part is not None and rules.parts[part]["kind"] == ROLLS_IN:
            continue
        bank = scene.loader.external(scene.key, clip["m_FileID"])
        name = scene.loader.get_obj(scene.key, clip["m_FileID"], clip["m_PathID"])[1].peek_name()
        sounds.append(
            {
                "name": name,
                "clip": clips.keep(bank, clip["m_PathID"]),
                "volume": float(component["m_Volume"]),
                "pitch": float(component["m_Pitch"]),
                "loops": bool(component["Loop"]),
                "blend": float(component["panLevelCustomCurve"]["m_Curve"][0]["value"]),
                "doppler": float(component["DopplerLevel"]),
                "reach": reach_of(component),
                # In the axes of its part, if it has one.
                "position": matrix[:3, 3].tolist(),
                "part": part,
                "filter": filter_of(scene, gpid),
                "walls": walls.get(gpid) if scene is rules.scene else None,
            }
        )
    return sounds
