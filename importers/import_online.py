"""Convert what online play shows and lets us hear into local data under target/online: the
pictures of the windows, letters, the texts of the modes, and sounds."""
import json
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image

from import_fx import append_clip
from unity_assets import BankLoader, Fields, Scene, Scripts
from unity_films import as_shown, read_film
from unity_fonts import draw_font, read_font

FORMAT = 9

COMMON = "sharedassets0.assets"
GAME = "sharedassets2.assets"
ITEMS = "resources.assets"
STATUE = "sharedassets3.assets"
BLOCKS = "sharedassets19.assets"
STAGE = "sharedassets43.assets"
LAVA = "sharedassets47.assets"
CRAB = "sharedassets64.assets"
WIN_SCREEN = "sharedassets55.assets"

# Bank, path id and name of a texture, and our name for it.
PICTURES = [
    (COMMON, 244, "ExitBtn", "exit"),
    (COMMON, 208, "Arrow", "arrow"),
    (COMMON, 167, "HollowCircle", "ring"),
    (COMMON, 261, "Circle", "disc"),
    (COMMON, 368, "TickIcon", "tick"),
    (COMMON, 173, "MicIcon", "microphone"),
    (COMMON, 191, "MicIconOff", "no_microphone"),
    (COMMON, 144, "GradientBottLong", "fade_down"),
    (COMMON, 393, "GradientLeft", "fade_left"),
    (COMMON, 339, "Jeff_icon", "player"),
    (COMMON, 268, "CircleOuterFade", "dark_edge"),
    (GAME, 56, "GradientFade", "fade_box"),
    (GAME, 59, "HollowCircle_thin", "thin_ring"),
    (GAME, 51, "Jeff_good", "good"),
    (GAME, 52, "Jeff_evil", "evil"),
    (GAME, 63, "MoreButton", "more"),
    # Marks and sparks of the effects
    (ITEMS, 110, "CircleFade", "hole"),
    (ITEMS, 82, "MeleeDecal", "cut"),
    ("sharedassets50.assets", 4, "plusParticle", "plus"),
]

# The arrow of a list that opens (the sprite "DropdownArrow"): bank, path id and name of its
# texture, and its place there. Unity counts from the lower left corner.
DROP_DOWN, DROP_DOWN_PLACE = (COMMON, 129, "DropdownArrow"), (12, 12, 40, 40)

# Bank of the font, its path id and family, bank and path id of the atlas, and our name.
FONTS = [
    (COMMON, 1085, "Roboto", COMMON, 407, "regular"),
    (GAME, 844, "Roboto", GAME, 70, "light"),
    (GAME, 843, "Roboto", GAME, 71, "black"),
    (GAME, 842, "Atkinson Hyperlegible", GAME, 69, "atkinson"),
    (COMMON, 1082, "Share Tech Mono", COMMON, 126, "mono"),
]

# The film "Buffering", which turns while something is on its way, and how many of its pictures
# stand side by side on our sheet.
WAITING = (COMMON, 620)
WAITING_COLUMNS = 8

# `LiberationSans`, from which TextMesh Pro takes the letters that its own fonts lack.
OTHER_LETTERS = (COMMON, 606)
# `Chatbox.profanityList`: one word per line.
CHAT_WORDS = (COMMON, 532)

# Bank, path id and name of a clip, and our name for it if that is another one.
SOUNDS = [
    # Rounds (`GameAudio`)
    (GAME, 95, "Riser0"),
    (GAME, 98, "Riser1"),
    (GAME, 96, "Clock"),
    (GAME, 97, "Score"),
    (GAME, 108, "RoundStart"),
    (GAME, 109, "RoundEnd"),
    (GAME, 106, "Reward"),
    (GAME, 113, "Lights"),
    (COMMON, 598, "Tag"),
    (GAME, 115, "The Chris Alan - 8-Bit SFX & UI - Button Open Menu 2", "Ready"),
    # Players
    (GAME, 100, "Punch1"),
    (GAME, 107, "Punch2"),
    (GAME, 105, "ExplodePlayer"),
    (COMMON, 575, "Hitmarker"),
    (ITEMS, 189, "PlayerHit_Bullet"),
    # Items
    (GAME, 103, "Empty_Shot"),
    (ITEMS, 181, "Armor2"),
    (ITEMS, 180, "Bat_hit1"),
    (ITEMS, 182, "Bat_hit0"),
    (ITEMS, 198, "Bat_hit2"),
    (ITEMS, 188, "Pistol_Equip"),
    (ITEMS, 190, "Pistol_Shoot"),
    (ITEMS, 183, "Revolver_shot"),
    (ITEMS, 191, "equip_bat"),
    (ITEMS, 192, "Swing"),
    (ITEMS, 193, "BombFuse"),
    (ITEMS, 194, "Katana_Equip"),
    (ITEMS, 196, "Katana_use"),
    (ITEMS, 200, "Katana_use1"),
    (ITEMS, 197, "Katana_hitObject1"),
    (ITEMS, 204, "Katana_hitObject"),
    (ITEMS, 199, "SnowballHit"),
    (ITEMS, 201, "Metal_swing"),
    (ITEMS, 203, "BulletHit_object"),
    (ITEMS, 179, "AR_equip"),
    (ITEMS, 185, "AR_Shot"),
    (ITEMS, 195, "Shotgun_Equip"),
    (ITEMS, 206, "Shotgun_Shoot"),
    # Things of the maps
    (COMMON, 593, "GlassBreak"),
    ("sharedassets6.assets", 25, "IceBreak"),
    ("sharedassets6.assets", 24, "Water Splash"),
    (STATUE, 37, "GreenLight"),
    (STATUE, 38, "StatueSounds"),
    (STATUE, 39, "RedLight"),
    (STATUE, 40, "StatueTurn"),
    (STATUE, 41, "StatueAlarm"),
    (STATUE, 42, "StatueScan"),
    ("sharedassets8.assets", 13, "onTile"),
    ("sharedassets10.assets", 4, "Rock_Breaking"),
    (BLOCKS, 18, "Move Fast"),
    (BLOCKS, 19, "Move 1"),
    (BLOCKS, 20, "HitGroundHard"),
    (STAGE, 20, "ButtonClick"),
    (STAGE, 21, "Timer_Fast_clock"),
    (STAGE, 22, "ButtonMove"),
    (STAGE, 23, "PM_LFT_117 UI, HUD, Short, Terminal, Beep, Lofi, Reto, Scifi, Menu, Action,", "NextPlayer"),
    (LAVA, 14, "FireDamage"),
    (LAVA, 15, "RockSlide"),
    (LAVA, 16, "siren"),
    (CRAB, 25, "BallSpawn"),
    (CRAB, 26, "Fireball_ambient"),
    (CRAB, 27, "CrabRain"),
    (CRAB, 28, "SpikesStart"),
    (CRAB, 29, "SlamWindup"),
    (CRAB, 30, "CrabBallExplode"),
    (CRAB, 31, "CrabAmbience"),
    (CRAB, 32, "CrabJump"),
    (CRAB, 33, "SpikesRumbling"),
    (CRAB, 34, "CrabDeath"),
    # Music (`MusicController`)
    (COMMON, 588, "Intense1"),
    (COMMON, 583, "Intense2"),
    (COMMON, 578, "SmallFunky"),
    (COMMON, 576, "BigFunky"),
    (COMMON, 584, "CrabFunk"),
    (COMMON, 582, "CrabGroove"),
    (COMMON, 585, "Scary"),
    (COMMON, 579, "Karslonvibe"),
    (GAME, 111, "crabtheme1"),
    (WIN_SCREEN, 5, "Cheering"),
    # The win screen
    (WIN_SCREEN, 4, "Pickup"),
]

# `ItemData` in `resources.assets`, in the order of the numbers that packets use.
ITEM_DATA = [499, 502, 505, 508, 511, 514, 517, 520, 523, 526, 529, 532, 533, 534]

# `CosmeticItem.rarity`
RARITIES = ["common", "uncommon", "rare", "extraordinary", "legendary", "original", "unique"]
# `CosmeticItem.type`
KINDS = ["none", "hair", "hat", "face", "shoes", "other", "box", "top", "backpack", "rags"]
# Width and height of the picture of something that players can own. All of them are on one sheet.
GOOD = 200
GOOD_COLUMNS = 10

MAP_COUNT = 62
MODE_COUNT = 19
THUMBNAIL = (240, 135)
THUMBNAIL_COLUMNS = 8


class Files:
    def __init__(self, source: Path):
        self.source = source
        self.loader = BankLoader(source)

    def object(self, bank, path_id):
        key = self.loader.load_file(self.source / bank)
        return self.loader.objects(key)[path_id]

    def picture(self, bank, path_id, name=None):
        texture = self.object(bank, path_id).read()
        if name is not None and texture.m_Name != name:
            raise ValueError(f"Unsupported Steam build, expected {name}, got {texture.m_Name}")
        return texture.image.convert("RGBA")

    def script(self, bank, path_id):
        """Name and fields of a script."""
        fields = Fields(self.object(bank, path_id).get_raw_data())
        fields.pointer()
        fields.bool()
        fields.pointer()
        return fields.text(), fields


def find_list(files, count, first_class_is):
    """The first list of `count` pointers of a manager in the menu's scene."""
    key = files.loader.load_file(files.source / "level0")
    for obj in files.loader.objects(key).values():
        if obj.type.name != "MonoBehaviour":
            continue
        raw = obj.get_raw_data()
        for at in range(28, min(len(raw) - 4, 80), 4):
            if struct.unpack_from("<i", raw, at)[0] != count or at + 4 + 12 * count > len(raw):
                continue
            pointers = [struct.unpack_from("<iq", raw, at + 4 + 12 * i) for i in range(count)]
            if len({bank for bank, _ in pointers}) == 1 and first_class_is(pointers[0][1]):
                return [path_id for _, path_id in pointers]
    raise ValueError(f"Unsupported Steam build, no list of {count} objects")


def read_maps(files, dest):
    """The pictures of all maps, in the order of their numbers."""
    def is_map(path_id):
        try:
            _, fields = files.script(COMMON, path_id)
            return fields.int() in range(4) and 0 < len(fields.text()) < 40
        except (KeyError, struct.error):
            return False

    folder = dest / "maps"
    folder.mkdir(exist_ok=True)
    columns, rows = THUMBNAIL_COLUMNS, -(-MAP_COUNT // THUMBNAIL_COLUMNS)
    sheet = Image.new("RGBA", (columns * THUMBNAIL[0], rows * THUMBNAIL[1]))
    names = []
    for number, path_id in enumerate(find_list(files, MAP_COUNT, is_map)):
        _, fields = files.script(COMMON, path_id)
        fields.int()
        names.append(fields.text())
        _, texture = fields.pointer()
        picture = files.picture(COMMON, texture)
        write(folder / f"{number}.png", picture.convert("RGB").resize((1280, 720), Image.Resampling.LANCZOS))
        place = (number % columns * THUMBNAIL[0], number // columns * THUMBNAIL[1])
        sheet.paste(picture.resize(THUMBNAIL, Image.Resampling.LANCZOS), place)
    save_pixels(dest, "thumbnails", sheet)
    return names


def read_modes(files):
    """Names and descriptions of all modes, in the order of their numbers."""
    def is_mode(path_id):
        try:
            _, fields = files.script(COMMON, path_id)
            fields.skip(8)
            fields.bool()
            return 0 < len(fields.text()) < 40
        except (KeyError, struct.error):
            return False

    modes = []
    for path_id in find_list(files, MODE_COUNT, is_mode):
        _, fields = files.script(COMMON, path_id)
        fields.int()  # type
        music = fields.int()
        fields.skip(6)  # numbers of players and seconds
        fields.bool()
        modes.append(dict(name=fields.text(), description=fields.text().strip(), music=music))
    return modes


def read_items(files, dest):
    items = []
    for number, path_id in enumerate(ITEM_DATA):
        _, fields = files.script(ITEMS, path_id)
        fields.skip(3)  # numbers and type
        fields.pointer()  # prefab
        bank, icon = fields.pointer()
        fields.pointer()  # a larger icon
        name = fields.text()
        if bank == 0 and icon:
            save_pixels(dest, f"item_{number}", files.picture(ITEMS, icon))
        items.append(name)
    return items


def part(picture, left, bottom, width, height):
    top = picture.height - bottom - height
    return picture.crop((left, top, left + width, top + height))


def read_goods(files, dest):
    """What players can own, by the number that Steam gives each thing, and a sheet with the
    pictures. Only the usual suit, which nobody can get, has none."""
    key = files.loader.load_file(files.source / COMMON)
    goods, pictures = {}, []
    for _, _, fields in Scripts(Scene(files.loader, key)).of("CosmeticItem"):
        number, name, description = fields.int(), fields.text(), fields.text()
        kind, rarity = KINDS[fields.int()], RARITIES[fields.int()]
        _, icon = fields.pointer()
        good = dict(name=name, description=description, kind=kind, rarity=rarity)
        if icon:
            good["place"] = len(pictures)
            pictures.append(files.picture(COMMON, icon))
        goods[number] = good
    if not pictures or {picture.size for picture in pictures} != {(GOOD, GOOD)}:
        raise ValueError("Unsupported Steam build, other pictures of what players can own")
    rows = -(-len(pictures) // GOOD_COLUMNS)
    sheet = Image.new("RGBA", (GOOD_COLUMNS * GOOD, rows * GOOD))
    for place, picture in enumerate(pictures):
        sheet.paste(picture, (place % GOOD_COLUMNS * GOOD, place // GOOD_COLUMNS * GOOD))
    save_pixels(dest, "goods", sheet)
    return goods


def store(path, data):
    """Another program may be reading the old file, or have a hard link to it."""
    tmp = path.with_suffix(".tmp")
    tmp.write_bytes(data)
    tmp.replace(path)


def write(path, picture):
    tmp = path.with_suffix(".tmp")
    picture.save(tmp, "PNG")
    tmp.replace(path)


sizes = {}


def save_pixels(dest, name, picture):
    """Keeps transparent pixels white, because the game filters straight alpha."""
    pixels = np.array(picture)
    if pixels[..., 3].min() == 0 and not pixels[pixels[..., 3] > 0][:, :3].min() < 255:
        pixels[..., :3] = 255
    store(dest / f"{name}.rgba", pixels.tobytes())
    sizes[name] = list(picture.size)


def read_waiting(files, dest):
    """All pictures of the film on one sheet. Without them the windows show a ring of their own."""
    clip = files.object(*WAITING).read_typetree()
    try:
        pictures = [as_shown(picture) for picture in read_film(files.source, clip)]
    except OSError as error:
        print("Nothing here can decode films:", error)
        return
    width, height = clip["Width"], clip["Height"]
    rows = -(-len(pictures) // WAITING_COLUMNS)
    sheet = np.zeros((rows * height, WAITING_COLUMNS * width, 4), dtype=np.uint8)
    for number, picture in enumerate(pictures):
        row, column = divmod(number, WAITING_COLUMNS)
        sheet[row * height :, column * width :][:height, :width] = picture
    save_pixels(dest, "waiting", Image.fromarray(sheet))
    print("Film waiting", len(pictures), "pictures")


def read_chat_words(files):
    """The words that the original replaces in the lines of its player."""
    lines = files.object(*CHAT_WORDS).read_typetree()["m_Script"].split("\n")
    return ["".join(line.split()) for line in lines]


def main(source: Path, dest: Path):
    dest.mkdir(exist_ok=True, parents=True)
    files = Files(source)
    for bank, path_id, name, ours in PICTURES:
        save_pixels(dest, ours, files.picture(bank, path_id, name))
    save_pixels(dest, "drop_down", part(files.picture(*DROP_DOWN), *DROP_DOWN_PLACE))

    read_waiting(files, dest)

    fonts = {}
    for bank, path_id, family, atlas_bank, atlas, ours in FONTS:
        fonts[ours] = read_font(files.object(bank, path_id).get_raw_data(), family)
        picture = files.picture(atlas_bank, atlas)
        fonts[ours]["atlas_size"] = picture.width
        save_pixels(dest, f"font_{ours}", picture)
        print("Font", ours, fonts[ours]["style"], len(fonts[ours]["chars"]), "letters")

    data = bytes(files.object(*OTHER_LETTERS).read().m_FontData)
    fonts["others"], picture = draw_font(data, "Liberation Sans")
    save_pixels(dest, "font_others", picture)
    print("Font others", len(fonts["others"]["chars"]), "letters")

    scene = dict(
        format=FORMAT,
        maps=read_maps(files, dest),
        modes=read_modes(files),
        items=read_items(files, dest),
        goods=read_goods(files, dest),
        chat_words=read_chat_words(files),
        fonts=fonts,
        sounds=[sound[-1] for sound in SOUNDS],
        pictures=sizes,
    )

    sounds = bytearray()
    # UnityPy mixes up the files behind textures and sounds if both come from one loader.
    files = Files(source)
    for bank, path_id, name, *_ in SOUNDS:
        append_clip(sounds, files.object(bank, path_id), name)
    store(dest / "sounds.bin", sounds)
    store(dest / "scene.json", json.dumps(scene, allow_nan=False).encode())
    print("Online import OK:", len(scene["maps"]), "maps,", len(scene["modes"]), "modes")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
