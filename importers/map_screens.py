"""Films on screens that stand in a map: a `VideoPlayer` draws its film into a texture, and a
`RawImage` in the world shows that. `source/map/screen.rs` plays them."""
import numpy as np

from map_signs import Canvas, standing
from unity_films import read_film

# `VideoRenderMode.RenderTexture`
INTO_A_TEXTURE = 2
# All pictures lie on one sheet, which must not be wider or higher than this many pixels.
WIDEST = 8192
# Blocks of 4x4 pixels take 16 bytes (BC7), a quarter of what the pixels take. BC1 would be half
# of that again, but bright plain colours get steps and rough edges (32 to 35 dB instead of 41 to
# 48 dB for the film of the original).
BLOCK, BYTES = 4, 16
# How many of the 64 ways to divide a block are tried. With 16 of them the pictures are 1 to 2 dB
# better, but the packer lets only one thread work at a time: the film would take 25 s instead of
# 14 s on a busy computer, and whoever loads its map for more than 21 s misses the round.
DIVISIONS = 1


def screens_of(scene, rules):
    """Every screen with its film: the owner of the `VideoPlayer`, the player, the texture and the
    transform of the `RawImage`."""
    players = {}
    for pid in scene.all("VideoPlayer"):
        player = scene.tree(pid)
        texture = player["m_TargetTexture"]
        is_shown = rules.is_shown(player["m_GameObject"]["m_PathID"])
        if is_shown and player["m_RenderMode"] == INTO_A_TEXTURE:
            players[texture["m_FileID"], texture["m_PathID"]] = player
    for _, gpid, fields in rules.scripts.of("RawImage") if players else ():
        # The material, the colour, whether clicks reach it and where, and whether a mask cuts it.
        fields.pointer(), fields.color(), fields.bool(), fields.color(), fields.bool()
        if fields.int():
            raise ValueError("a picture with listeners")
        player = players.get(fields.pointer())
        if player is not None and rules.is_shown(gpid):
            yield player, scene.place_of(gpid)


def in_blocks(picture):
    """The blocks of a picture for the graphics card, row by row."""
    import etcpak  # comes with UnityPy

    way = etcpak.BC7CompressBlockParams()
    way.init_linear_weights()
    way.m_max_partitions = DIVISIONS
    way.m_try_least_squares = False
    height, width = picture.shape[:2]
    blocks = etcpak.compress_bc7(picture.tobytes(), width, height, way)
    return np.frombuffer(blocks, np.uint8).reshape(height // BLOCK, width // BLOCK, BYTES)


def read_sheet(source, clip, width, height):
    """All pictures of a film side by side, as many in a row as there is room for."""
    is_half = (clip["Width"], clip["Height"]) == (2 * width, 2 * height)
    assert is_half or (clip["Width"], clip["Height"]) == (width, height), "other sizes do not occur"
    assert width % BLOCK == height % BLOCK == 0
    pictures = list(read_film(source, clip, is_half, in_blocks))
    columns = WIDEST // width
    rows = -(-len(pictures) // columns)
    assert rows * height <= WIDEST, "too many pictures"
    down, across = height // BLOCK, width // BLOCK
    sheet = np.zeros((rows * down, columns * across, BYTES), np.uint8)
    for number, picture in enumerate(pictures):
        row, column = divmod(number, columns)
        sheet[row * down :, column * across :][:down, :across] = picture
    lies = {"count": len(pictures), "columns": columns, "rows": rows, "picture": [width, height]}
    return sheet, lies


def read_screens(source, scene, rules, write):
    """The section `screens`; `write` saves a file beside the map. Where nothing can decode a film,
    the wall behind its screen stays as it is."""
    canvas = Canvas(scene)
    screens = []
    for player, transform in screens_of(scene, rules):
        stands = standing(*canvas.rectangle(transform))
        if stands is None:
            continue
        clip = _follow(scene, player["m_VideoClip"])
        texture = _follow(scene, player["m_TargetTexture"])
        try:
            sheet, film = read_sheet(source, clip, texture["m_Width"], texture["m_Height"])
        except (ImportError, OSError) as error:
            print("Nothing here can read films:", error)
            continue
        file = f"film{len(screens)}.bc7"
        write(file, sheet.tobytes())
        film["rate"] = clip["m_FrameRate"] * player["m_PlaybackSpeed"]
        screens.append({"file": file, "film": film, **stands[0]})
        print("Film", clip["m_Name"], film["count"], "pictures", sheet.nbytes, "bytes")
    return screens


def _follow(scene, pointer):
    _, obj = scene.loader.get_obj(scene.key, pointer["m_FileID"], pointer["m_PathID"])
    return obj.read_typetree()
