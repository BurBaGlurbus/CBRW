"""Read the pictures that the original's post-processing works with: dirt on the lens, noise
against steps in smooth colours, and the two tables with which edges are smoothed."""
import struct
import sys
from pathlib import Path

import numpy as np

from unity_assets import BankLoader

BANK = "sharedassets0.assets"
# The script "PostProcessResources" lists everything that the stack needs: 64 pictures of blue
# noise, after some more numbers the two tables of the smoothing of edges.
RESOURCES = 1086
NOISES = 64
FIRST_NOISE = 56
TABLES = 924
# `Bloom.dirtTexture` of the profile "GamePP" (sharedassets0 #901).
DIRT = (350, "DirtyLensFlare", (1024, 512))


def main(source: Path, dest: Path):
    dest.mkdir(exist_ok=True, parents=True)
    loader = BankLoader(source)
    key = loader.load_file(source / BANK)
    objects = loader.objects(key)
    resources = objects[RESOURCES].get_raw_data()

    def picture(path_id, name, size):
        """Its pixels from the top row on, with four numbers each."""
        texture = objects[path_id].read()
        if texture.m_Name != name or (texture.m_Width, texture.m_Height) != size:
            raise ValueError(f"Unsupported Steam build, expected {name}, got {texture.m_Name}")
        return np.asarray(texture.image.convert("RGBA"))

    def listed(at, name, size):
        bank, path_id = struct.unpack_from("<iq", resources, at)
        if bank != 0:
            raise ValueError(f"Unsupported Steam build, {name} is elsewhere")
        return picture(path_id, name, size)

    def save(name, pixels):
        """The program takes a file of the right size for a complete one."""
        file = dest / f"{name}.bin"
        tmp = file.with_suffix(".tmp")
        tmp.write_bytes(np.ascontiguousarray(pixels).tobytes())
        tmp.replace(file)
        print(name, pixels.shape)

    save("dirt", picture(*DIRT))
    # These two have their numbers in the alpha channel only.
    noise = [
        listed(FIRST_NOISE + 12 * i, f"LDR_LLL1_{i}", (64, 64))[..., 3] for i in range(NOISES)
    ]
    save("noise", np.stack(noise))
    # The shader counts the rows as they are in the file, which is from the lowest one on.
    save("edge_areas", listed(TABLES, "AreaTex", (160, 560))[::-1])
    save("edge_lengths", listed(TABLES + 12, "SearchTex", (64, 16))[::-1, :, 3])


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
