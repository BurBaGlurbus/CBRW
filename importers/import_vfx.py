"""Import ALL Crab Game VFX ParticleSystem prefabs & emitters into target/vfx/.

Scans resources.assets, sharedassets0.assets, and all sharedassets*.assets for every unique
ParticleSystem hierarchy, preserving exact Unity module settings:
- InitialModule (duration, looping, lifetime, speed, size, startColor, gravity, maxParticles)
- EmissionModule (rateOverTime, bursts)
- ShapeModule (sphere/hemisphere/cone/box/circle/edge, radius, angle, scale)
- SizeModule (size-over-lifetime curve sampled into 8 LUT points)
- ColorModule (color-over-lifetime RGBA gradient sampled into 8 LUT points)
- ForceModule & NoiseModule & ClampVelocityModule (drag/dampen)
- ParticleSystemRenderer (renderMode, material color/emission/blend/texture)
"""
from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path

import UnityPy

DEFAULT_DATA = Path(r"C:\Program Files (x86)\Steam\steamapps\common\Crab Game\Crab Game_Data")
DEFAULT_OUT = Path("target/vfx")


def eval_minmax_curve_range(mc: dict, default_min=0.0, default_max=0.0) -> list[float]:
    if not isinstance(mc, dict):
        return [float(default_min), float(default_max)]
    state = int(mc.get("minMaxState", 0))
    hi = float(mc.get("scalar", default_max))
    lo = float(mc.get("minScalar", hi))
    if state == 0:  # Constant
        return [hi, hi]
    if state == 3:  # RandomBetweenTwoConstants
        return [min(lo, hi), max(lo, hi)]
    # Curve or TwoCurves: evaluate average/range from keyframes scaled by scalar
    keys = mc.get("maxCurve", {}).get("m_Curve", [])
    if keys:
        vals = [float(k.get("value", 1.0)) * hi for k in keys]
        return [min(vals), max(vals)]
    return [min(lo, hi), max(lo, hi)]


def sample_curve_lut(mc: dict, n: int = 8) -> list[float]:
    if not isinstance(mc, dict):
        return [1.0] * n
    state = int(mc.get("minMaxState", 0))
    scalar = float(mc.get("scalar", 1.0))
    if state == 0:
        return [round(scalar, 4)] * n
    keys = mc.get("maxCurve", {}).get("m_Curve", [])
    if not keys:
        return [round(scalar, 4)] * n
    pts = sorted((float(k.get("time", 0.0)), float(k.get("value", 1.0))) for k in keys)
    out = []
    for i in range(n):
        t = i / max(1, n - 1)
        if t <= pts[0][0]:
            v = pts[0][1]
        elif t >= pts[-1][0]:
            v = pts[-1][1]
        else:
            v = pts[-1][1]
            for j in range(len(pts) - 1):
                t0, v0 = pts[j]
                t1, v1 = pts[j + 1]
                if t0 <= t <= t1:
                    f = (t - t0) / max(t1 - t0, 1e-6)
                    v = v0 + (v1 - v0) * f
                    break
        out.append(round(max(0.0, v * scalar), 4))
    return out


def sample_gradient_lut(grad: dict, n: int = 8) -> list[list[float]]:
    if not isinstance(grad, dict):
        return [[1.0, 1.0, 1.0, 1.0]] * n
    nc = max(1, min(8, int(grad.get("m_NumColorKeys", 2))))
    na = max(1, min(8, int(grad.get("m_NumAlphaKeys", 2))))
    ckeys = []
    for i in range(nc):
        c = grad.get(f"key{i}", {"r": 1, "g": 1, "b": 1, "a": 1})
        t = float(grad.get(f"ctime{i}", 0)) / 65535.0
        ckeys.append((t, float(c["r"]), float(c["g"]), float(c["b"])))
    akeys = []
    for i in range(na):
        c = grad.get(f"key{i}", {"r": 1, "g": 1, "b": 1, "a": 1})
        t = float(grad.get(f"atime{i}", 0)) / 65535.0
        akeys.append((t, float(c["a"])))
    ckeys.sort(key=lambda x: x[0])
    akeys.sort(key=lambda x: x[0])

    def eval_c(t):
        if t <= ckeys[0][0]:
            return ckeys[0][1:]
        if t >= ckeys[-1][0]:
            return ckeys[-1][1:]
        for j in range(len(ckeys) - 1):
            t0, r0, g0, b0 = ckeys[j]
            t1, r1, g1, b1 = ckeys[j + 1]
            if t0 <= t <= t1:
                f = (t - t0) / max(t1 - t0, 1e-6)
                return (r0 + (r1 - r0) * f, g0 + (g1 - g0) * f, b0 + (b1 - b0) * f)
        return ckeys[-1][1:]

    def eval_a(t):
        if t <= akeys[0][0]:
            return akeys[0][1]
        if t >= akeys[-1][0]:
            return akeys[-1][1]
        for j in range(len(akeys) - 1):
            t0, a0 = akeys[j]
            t1, a1 = akeys[j + 1]
            if t0 <= t <= t1:
                f = (t - t0) / max(t1 - t0, 1e-6)
                return a0 + (a1 - a0) * f
        return akeys[-1][1]

    out = []
    for i in range(n):
        t = i / max(1, n - 1)
        r, g, b = eval_c(t)
        a = eval_a(t)
        out.append([round(r, 4), round(g, 4), round(b, 4), round(a, 4)])
    return out


def slugify(name: str) -> str:
    return re.sub(r"[^a-z0-9]+", "_", name.lower()).strip("_")


def main() -> int:
    source = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_DATA
    dest = Path(sys.argv[2]) if len(sys.argv) > 2 else DEFAULT_OUT
    tex_dir = dest / "textures"
    tex_dir.mkdir(parents=True, exist_ok=True)

    file_cache: dict[str, dict] = {}
    envs = []

    def load_bank(fname: str) -> dict:
        if fname in file_cache:
            return file_cache[fname]
        p = source / fname
        if not p.exists():
            file_cache[fname] = {}
            return {}
        e = UnityPy.load(str(p))
        envs.append(e)
        d = {o.path_id: o for o in e.objects}
        file_cache[fname] = d
        return d

    exported_tex: dict[tuple[str, int], str] = {}

    def resolve_tex(bank_names: dict[int, str], fid: int, pid: int) -> str | None:
        if pid == 0:
            return None
        bname = bank_names.get(fid)
        if not bname:
            return None
        key = (bname, pid)
        if key in exported_tex:
            return exported_tex[key]
        obj = load_bank(bname).get(pid)
        if obj is None or obj.type.name != "Texture2D":
            return None
        try:
            t = obj.read()
            img = t.image.convert("RGBA")
            fname = f"{slugify(t.m_Name or 'ptex')}_{pid}.png"
            img.save(tex_dir / fname, format="PNG")
            exported_tex[key] = fname
            return fname
        except Exception:
            return None

    def extract_mat(bank_names: dict[int, str], fid: int, pid: int) -> dict:
        default = {
            "color": [1.0, 1.0, 1.0, 1.0],
            "emission": [0.0, 0.0, 0.0],
            "additive": False,
            "texture": None,
            "mat_name": "Default-Particle",
        }
        if pid == 0:
            return default
        bname = bank_names.get(fid)
        if not bname:
            return default
        obj = load_bank(bname).get(pid)
        if obj is None or obj.type.name != "Material":
            return default
        tt = obj.read_typetree()
        mname = tt.get("m_Name", "mat")
        sp = tt.get("m_SavedProperties", {})
        colors = dict(sp.get("m_Colors", []))
        floats = dict(sp.get("m_Floats", []))
        texs = dict(sp.get("m_TexEnvs", []))
        c = colors.get("_Color", colors.get("_TintColor", {"r": 1, "g": 1, "b": 1, "a": 1}))
        em = colors.get("_EmissionColor", {"r": 0, "g": 0, "b": 0})
        dst_blend = floats.get("_DstBlend", 10.0)
        additive = (
            abs(dst_blend - 1.0) < 0.1
            or "add" in mname.lower()
            or "glow" in mname.lower()
            or "fire" in mname.lower()
            or "muzzle" in mname.lower()
            or "spark" in mname.lower()
            or "laser" in mname.lower()
        )
        tex_file = None
        te = texs.get("_MainTex")
        if te:
            tref = te.get("m_Texture", {})
            tex_file = resolve_tex(bank_names, tref.get("m_FileID", 0), tref.get("m_PathID", 0))
        return {
            "color": [round(c["r"], 4), round(c["g"], 4), round(c["b"], 4), round(c["a"], 4)],
            "emission": [round(em["r"], 4), round(em["g"], 4), round(em["b"], 4)],
            "additive": additive,
            "texture": tex_file,
            "mat_name": mname,
        }

    # Scan resources.assets + sharedassets0.assets + all sharedassets*.assets + scene ParticleSystems (level0..level69)
    banks_to_scan = ["resources.assets", "sharedassets0.assets"]
    for p in sorted(source.glob("sharedassets*.assets")):
        if p.name not in banks_to_scan:
            banks_to_scan.append(p.name)
    for lv in range(0, 70):
        lp = source / f"level{lv}"
        if lp.exists():
            banks_to_scan.append(lp.name)

    vfx_effects: dict[str, dict] = {}

    for bname in banks_to_scan:
        p = source / bname
        if not p.exists():
            continue
        env = UnityPy.load(str(p))
        envs.append(env)
        objs = {o.path_id: o for o in env.objects}
        file_cache[bname] = objs
        sf = list(env.files.values())[0]
        bank_names = {0: bname}
        for i, ext in enumerate(sf.externals, 1):
            bank_names[i] = os.path.basename(ext.path)

        ps_objs = [o for o in objs.values() if o.type.name == "ParticleSystem"]
        if not ps_objs:
            continue

        gos = {pid: o.read_typetree() for pid, o in objs.items() if o.type.name == "GameObject"}
        tfs_by_pid = {}
        tfs_by_go = {}
        for pid, o in objs.items():
            if o.type.name in ("Transform", "RectTransform"):
                tt = o.read_typetree()
                tfs_by_pid[pid] = tt
                tfs_by_go[tt["m_GameObject"]["m_PathID"]] = (pid, tt)

        psrs = {}
        for o in objs.values():
            if o.type.name == "ParticleSystemRenderer":
                tt = o.read_typetree()
                psrs[tt["m_GameObject"]["m_PathID"]] = tt

        def root_go(gpid: int) -> int:
            cur = gpid
            seen = set()
            while cur in tfs_by_go and cur not in seen:
                seen.add(cur)
                _, tf = tfs_by_go[cur]
                fpid = tf["m_Father"]["m_PathID"]
                if not fpid or fpid not in tfs_by_pid:
                    break
                cur = tfs_by_pid[fpid]["m_GameObject"]["m_PathID"]
            return cur

        def local_offset_from_root(gpid: int) -> list[float]:
            pos = [0.0, 0.0, 0.0]
            cur = gpid
            seen = set()
            while cur in tfs_by_go and cur not in seen:
                seen.add(cur)
                _, tf = tfs_by_go[cur]
                fpid = tf["m_Father"]["m_PathID"]
                if not fpid or fpid not in tfs_by_pid:
                    break
                lp = tf["m_LocalPosition"]
                pos[0] += float(lp["x"])
                pos[1] += float(lp["y"])
                pos[2] -= float(lp["z"])  # Z-mirror to Bevy
                cur = tfs_by_pid[fpid]["m_GameObject"]["m_PathID"]
            return [round(x, 4) for x in pos]

        # Group ParticleSystems by root prefab GameObject
        grouped: dict[int, list] = {}
        for ps in ps_objs:
            tt = ps.read_typetree()
            gpid = tt["m_GameObject"]["m_PathID"]
            rg = root_go(gpid)
            grouped.setdefault(rg, []).append((gpid, tt))

        for rg, emitters in grouped.items():
            rname = gos.get(rg, {}).get("m_Name", f"Vfx_{rg}")
            if not rname or rname in vfx_effects:
                continue
            em_list = []
            for gpid, tt in emitters:
                ename = gos.get(gpid, {}).get("m_Name", rname)
                im = tt.get("InitialModule", {})
                em = tt.get("EmissionModule", {})
                sm = tt.get("ShapeModule", {})
                sz = tt.get("SizeModule", {})
                cm = tt.get("ColorModule", {})
                fm = tt.get("ForceModule", {})
                nm = tt.get("NoiseModule", {})
                vm = tt.get("VelocityModule", {})
                cv = tt.get("ClampVelocityModule", {})

                sc = im.get("startColor", {})
                cmin = sc.get("minColor", {"r": 1, "g": 1, "b": 1, "a": 1})
                cmax = sc.get("maxColor", {"r": 1, "g": 1, "b": 1, "a": 1})
                if int(sc.get("minMaxState", 0)) == 0:
                    cmin = cmax

                bursts = []
                for b in em.get("m_Bursts", []):
                    bc = eval_minmax_curve_range(b.get("countCurve", {}), 10, 10)
                    bursts.append(
                        {
                            "time": round(float(b.get("time", 0.0)), 4),
                            "min_count": int(round(bc[0])),
                            "max_count": int(round(bc[1])),
                            "cycles": int(b.get("cycleCount", 1)),
                            "interval": round(float(b.get("repeatInterval", 0.01)), 4),
                        }
                    )

                psr = psrs.get(gpid, {})
                mats = psr.get("m_Materials", [])
                mat_info = (
                    extract_mat(bank_names, mats[0]["m_FileID"], mats[0]["m_PathID"])
                    if mats
                    else extract_mat(bank_names, 0, 0)
                )

                shape_scale = sm.get("m_Scale", {"x": 1.0, "y": 1.0, "z": 1.0})
                rad_field = sm.get("radius", 0.5)
                radius = float(rad_field["value"]) if isinstance(rad_field, dict) else float(rad_field)

                em_list.append(
                    {
                        "name": ename,
                        "offset": local_offset_from_root(gpid),
                        "duration": round(float(tt.get("lengthInSec", 1.0)), 4),
                        "looping": bool(tt.get("looping", False)),
                        "prewarm": bool(tt.get("prewarm", False)),
                        "sim_speed": round(float(tt.get("simulationSpeed", 1.0)), 4),
                        "max_particles": int(im.get("maxNumParticles", 200)),
                        "lifetime": [round(x, 4) for x in eval_minmax_curve_range(im.get("startLifetime", {}), 0.5, 1.0)],
                        "speed": [round(x, 4) for x in eval_minmax_curve_range(im.get("startSpeed", {}), 1.0, 5.0)],
                        "size": [round(x, 4) for x in eval_minmax_curve_range(im.get("startSize", {}), 0.1, 0.2)],
                        "gravity": round(eval_minmax_curve_range(im.get("gravityModifier", {}), 0.0, 0.0)[1], 4),
                        "start_color_min": [round(cmin["r"], 4), round(cmin["g"], 4), round(cmin["b"], 4), round(cmin["a"], 4)],
                        "start_color_max": [round(cmax["r"], 4), round(cmax["g"], 4), round(cmax["b"], 4), round(cmax["a"], 4)],
                        "rate_over_time": round(eval_minmax_curve_range(em.get("rateOverTime", {}), 0.0, 0.0)[1], 4) if em.get("enabled", True) else 0.0,
                        "bursts": bursts if em.get("enabled", True) else [],
                        "shape_type": int(sm.get("type", 0)) if sm.get("enabled", True) else -1,
                        "shape_radius": round(radius, 4),
                        "shape_angle": round(float(sm.get("angle", 25.0)), 4),
                        "shape_scale": [round(float(shape_scale["x"]), 4), round(float(shape_scale["y"]), 4), round(float(shape_scale["z"]), 4)],
                        "size_over_life": sample_curve_lut(sz.get("curve", {})) if sz.get("enabled", False) else [1.0] * 8,
                        "color_over_life": sample_gradient_lut(cm.get("gradient", {}).get("maxGradient", {})) if cm.get("enabled", False) else [[1.0, 1.0, 1.0, 1.0]] * 8,
                        "force": [
                            round(eval_minmax_curve_range(fm.get("x", {}), 0.0, 0.0)[1], 4),
                            round(eval_minmax_curve_range(fm.get("y", {}), 0.0, 0.0)[1], 4),
                            round(-eval_minmax_curve_range(fm.get("z", {}), 0.0, 0.0)[1], 4),
                        ] if fm.get("enabled", False) else [0.0, 0.0, 0.0],
                        "velocity": [
                            round(eval_minmax_curve_range(vm.get("x", {}), 0.0, 0.0)[1], 4),
                            round(eval_minmax_curve_range(vm.get("y", {}), 0.0, 0.0)[1], 4),
                            round(-eval_minmax_curve_range(vm.get("z", {}), 0.0, 0.0)[1], 4),
                        ] if vm.get("enabled", False) else [0.0, 0.0, 0.0],
                        "noise_strength": round(eval_minmax_curve_range(nm.get("strength", {}), 0.0, 0.0)[1], 4) if nm.get("enabled", False) else 0.0,
                        "noise_freq": round(float(nm.get("frequency", 0.5)), 4) if nm.get("enabled", False) else 0.5,
                        "dampen": round(float(cv.get("dampen", 0.0)), 4) if cv.get("enabled", False) else 0.0,
                        "render_mode": int(psr.get("m_RenderMode", 0)),
                        "material": mat_info,
                    }
                )

            vfx_effects[rname] = {
                "name": rname,
                "source": bname,
                "emitters": em_list,
            }

    effects_sorted = sorted(vfx_effects.values(), key=lambda e: e["name"].lower())
    manifest = {
        "version": "1",
        "count": len(effects_sorted),
        "effects": effects_sorted,
    }
    (dest / "vfx.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(
        f"Exported {len(effects_sorted)} VFX prefabs "
        f"({sum(len(e['emitters']) for e in effects_sorted)} total ParticleSystem emitters, "
        f"{len(exported_tex)} textures) -> {dest}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
