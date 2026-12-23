"""Convert the figures of online play into local data under target/models: the other players,
their motions and everything that they can wear, the crab of Crab Fight, the items that players
hold, throw and find, and all effects."""
import json
import struct
import sys
from functools import cache
from pathlib import Path

import numpy as np

from import_online import ITEM_DATA, ITEMS
from unity_animation import FRAME, Clip, human_clip, node_clip, path_number, read_avatar
from unity_assets import MIRROR, Assets, BankLoader, Fields, Scene, Scripts, quat_mat, xyz
from unity_particles import mirrored, read_effect

FORMAT = 9

COMMON = "sharedassets0.assets"
GAME = "sharedassets2.assets"
CRAB_LEVEL, CRAB_ASSETS = "level64", "sharedassets64.assets"
WIN_SCREEN = "level55"

# The prefab "OnlinePlayer": the object with the animator, and what the players wear.
PLAYER_MODEL = 177
PLAYER_SKINS = [(712, "body"), (722, "sweater"), (726, "trousers"), (723, "hair"), (719, "shirt")]
CROWN = 178
# Materials: "HairMaterial" and "Shirt".
HAIR, SHIRT = 61, 16
# Nodes that carry no skin but have a use. The elbows point to the poles.
HAT = "HatRend  (1)"
PLAYER_NODES = [
    "NamePosition", "Crown2", "PoleLeft", "PoleRight", "Fingers.L_end", "Fingers.R_end", HAT,
]
# What players can own and wear (`CosmeticItem`): the numbers of the kinds that bend with the
# body, and the renderer that shows each. The other kinds are the hat and boxes.
GARMENTS = {1: ("hair", 723), 3: ("face", 716), 4: ("shoes", 725), 7: ("top", 722), 8: ("backpack", 705)}
HAT_KIND = 2
# "White" and "BlackBrighter", which a brand adds to the materials of an item.
BRAND = [(0, 81), (0, 67)]
AVATAR = 603

# Bank, path id and name of every motion of the players that the game uses.
PLAYER_CLIPS = [
    (COMMON, 561, "Idle2"),
    (COMMON, 573, "Walking"),
    (COMMON, 568, "Running"),
    (COMMON, 572, "Walk Backwards"),
    (COMMON, 567, "Running Backwards"),
    (COMMON, 564, "Left Walk"),
    (COMMON, 563, "Left Run"),
    (COMMON, 566, "Right Walk"),
    (COMMON, 565, "Right Run"),
    (COMMON, 550, "Back Left"),
    (COMMON, 551, "Back Right"),
    (COMMON, 559, "Forward Left"),
    (COMMON, 560, "Forward Right"),
    (COMMON, 554, "Crouch Idle"),
    (COMMON, 553, "Crouch Forward"),
    (COMMON, 552, "Crouch Back"),
    (COMMON, 555, "Crouch Left"),
    (COMMON, 556, "Crouch Right"),
    (COMMON, 562, "Jumping Up"),
    (COMMON, 557, "Falling Idle"),
    (COMMON, 558, "Falling To Landing"),
    (GAME, 93, "Slide Start"),
    (COMMON, 570, "Slide Idle"),
    (COMMON, 569, "Slide Getup"),
    (COMMON, 548, "Melee Attack"),
    (COMMON, 571, "Shuffling"),
]

CRAB_CLIPS = [
    (15, "CrabDeath"),
    (16, "CrabJump"),
    (17, "CrabJumpDouble"),
    (18, "CrabRain"),
    (19, "CrabSlam"),
    (20, "CrabSpawn"),
    (21, "CrabSpikes"),
    (22, "Dead"),
    (23, "Idle"),
    (24, "Rotate"),
]

# The motion of the item in the own hand during a swing. It moves one object.
SWING = (92, "Melee0")

# Things that fly, lie or grow in the world: file, object, and whether its size belongs to it.
# The rules of Crab Fight say how wide the marks and the shock waves are.
THINGS = {
    "snowball": (ITEMS, 284, True),
    "fire_ball": (CRAB_ASSETS, 45, True),
    "mark": (CRAB_ASSETS, 55, False),
    "ring": (CRAB_ASSETS, 50, False),
}

# Effects, by the names of `Fx` in `source/lobby/figures/models.rs`.
EFFECTS = {
    "snowball": (ITEMS, 284),
    "snowball_burst": (ITEMS, 234),
    "muzzle": (ITEMS, 259),
    "bullet": (ITEMS, 268),
    "paint_bullet": (ITEMS, 269),
    "player_hit": (ITEMS, 236),
    "melee_hit": (ITEMS, 260),
    "bullet_hit": (ITEMS, 261),
    "fuse": (ITEMS, 283),
    "tag": (COMMON, 686),
    "player_explosion": (GAME, 315),
    "glass_breaks": ("sharedassets5.assets", 12),
    "ice_breaks": ("sharedassets6.assets", 26),
    "rock_breaks": ("sharedassets15.assets", 6),
    "sand_platform_cracks": ("sharedassets10.assets", 6),
    "sand_platform_breaks": ("sharedassets10.assets", 7),
    "rock_platform_cracks": ("sharedassets27.assets", 7),
    "rock_platform_breaks": ("sharedassets27.assets", 6),
    "ice_platform_cracks": ("sharedassets52.assets", 4),
    "ice_platform_breaks": ("sharedassets52.assets", 2),
    "block_lands": ("sharedassets19.assets", 24),
    "slab_lands": ("level38", 656),
    "water_splash": ("sharedassets6.assets", 27),
    "lava_splash": ("sharedassets47.assets", 19),
    "king_zone": ("level50", 100),
    "crab_lands": (CRAB_ASSETS, 47),
    "spikes_start": (CRAB_ASSETS, 40),
    "spikes": (CRAB_ASSETS, 43),
    "fire_ball": (CRAB_ASSETS, 45),
    "ball_bursts": (CRAB_ASSETS, 37),
    "ring": (CRAB_ASSETS, 50),
    "snow": (WIN_SCREEN, 5),
    "money": (WIN_SCREEN, 44),
}

# Materials of the marks that weapons leave on walls.
DECALS = {"bullet": 21, "paint": 23, "cut": 24}

# The prefab "ExplodedPlayer", whose children are body parts.
EXPLODED_PLAYER = 345

# Shaders that light does not reach, how they cover what is behind them, and whether they know
# the colour of the material. A `veil` lets through what the square of its opacity leaves.
UNLIT = {
    "TextMeshPro/Sprite": ("blend", True),
    "Sprites/Default": ("blend", True),
    "Legacy Shaders/Particles/Alpha Blended Premultiply": ("veil", False),
    "Mobile/Particles/Additive": ("add", False),
}

# The clothes of the teams of a mode: a map of it, the script and the bytes before its lists.
CLOTHES = {
    "tile_drive": ("level8", "TileManager"),
    "dodgeball": ("level13", "DodgeballSpawnManager"),
}


class Store:
    """Everything that ends in the binary files, each part with its first place there."""

    def __init__(self, assets):
        self.assets = assets
        self.vertices = bytearray()
        self.skinned = bytearray()
        self.corners = bytearray()
        self.clips = bytearray()
        self.materials = []
        self.known = {}

    def material(self, scene, pointer):
        """The number of a material, and how often its texture repeats."""
        place = scene.key, pointer["m_FileID"], pointer["m_PathID"]
        material, scale = self.assets.material(*place)
        if unlit := UNLIT.get(self.shader(*place)):
            mode, has_color = unlit
            material = material | dict(unlit=True, alpha_mode=mode)
            if not has_color:
                material["color"] = [1.0] * 4
        if material not in self.materials:
            self.materials.append(material)
        return self.materials.index(material), scale

    @cache
    def shader(self, bank, file_id, path_id):
        """The name of the shader of a material."""
        bank, material = self.assets.loader.get_obj(bank, file_id, path_id)
        if material is None:
            return None
        shader = material.read_typetree()["m_Shader"]
        _, shader = self.assets.loader.get_obj(bank, shader["m_FileID"], shader["m_PathID"])
        return shader and shader.read_typetree()["m_ParsedForm"]["m_Name"]

    def parts(self, scene, renderer, geometry, matrix, binding=None):
        """One mesh for every material of a renderer."""
        pointers = renderer["m_Materials"] or [dict(m_FileID=0, m_PathID=0)]
        parts = [
            self.part(scene, pointers[min(number, len(pointers) - 1)], geometry, number, matrix, binding)
            for number in range(len(geometry[3]))
        ]
        return [part for part in parts if part]

    def part(self, scene, pointer, geometry, number, matrix, binding=None):
        """A part of a mesh with a material, or nothing if it is empty. The world is mirrored
        in z."""
        verts, norms, uvs, submeshes = geometry
        triangles = submeshes[number]
        if not len(triangles):
            return None
        material, scale = self.material(scene, pointer)
        # Several items share their shape. `geometry` belongs to `Assets`, which keeps it.
        key = id(geometry), number, matrix.tobytes(), tuple(scale), binding is not None
        if place := self.known.get(key):
            return place | dict(material=material)
        matrix = MIRROR @ matrix
        verts = verts @ matrix[:3, :3].T + matrix[:3, 3]
        norms = norms @ np.linalg.inv(matrix[:3, :3])
        norms /= np.maximum(np.linalg.norm(norms, axis=1, keepdims=True), 1e-9)
        if np.linalg.det(matrix[:3, :3]) < 0:
            triangles = triangles[:, ::-1]
        used, corners = np.unique(triangles, return_inverse=True)
        columns = [verts[used], norms[used], uvs[used] * scale]
        into, words = self.vertices, 8
        if binding is not None:
            weights, joints = binding
            bits = joints[used].astype("<u2").tobytes()
            columns += [np.frombuffer(bits, "<f4").reshape(-1, 2), weights[used]]
            into, words = self.skinned, 14
        table = np.concatenate(columns, axis=1).astype("<f4")
        place = dict(
            vertices=[len(into) // (4 * words), len(used)],
            corners=[len(self.corners) // 4, corners.size],
        )
        into += table.tobytes()
        self.corners += corners.astype("<u4").tobytes()
        self.known[key] = place
        return place | dict(material=material)

    @cache
    def scene(self, name):
        loader = self.assets.loader
        return Scene(loader, loader.load_file(loader.source / name))

    def values(self, table):
        """The first float of a table among the clips."""
        first = len(self.clips) // 4
        self.clips += np.asarray(table, dtype="<f4").tobytes()
        return first


def family_paths(scene, root):
    """Every object below `root` with its path, parents first."""
    paths = {root: ""}
    for gpid in scene.family(root):
        if gpid == root:
            continue
        above = paths[scene.parent(gpid)]
        name = scene.tree(gpid)["m_Name"]
        paths[gpid] = f"{above}/{name}" if above else name
    return paths


def read_nodes(scene, root, wanted):
    """The wanted objects and all above them, up to `root`, as they stand in the file."""
    paths = family_paths(scene, root)
    needed = {root}
    for gpid in wanted:
        while gpid not in needed:
            needed.add(gpid)
            gpid = scene.parent(gpid)
    order = [gpid for gpid in paths if gpid in needed]
    numbers = {gpid: number for number, gpid in enumerate(order)}
    nodes = []
    for gpid in order:
        place = scene.tree(scene.place_of(gpid))
        x, y, z = xyz(place["m_LocalPosition"])
        turn = place["m_LocalRotation"]
        nodes.append(
            dict(
                name=scene.tree(gpid)["m_Name"],
                parent=None if gpid == root else numbers[scene.parent(gpid)],
                position=[x, y, -z],
                rotation=[-turn["x"], -turn["y"], turn["z"], turn["w"]],
                scale=xyz(place["m_LocalScale"]).tolist(),
            )
        )
    return nodes, numbers, paths


def joints_of(scene, renderer, numbers):
    return [numbers[scene.owner(bone["m_PathID"])] for bone in renderer["m_Bones"]]


def read_binding(store, scene, mesh, bones):
    """Which bones move the corners of a mesh and how much, and the place of the mesh in the
    axes of each bone: column after column, as Bevy keeps them."""
    weights, joints, poses = store.assets._binding(scene.key, *mesh)
    padding = ((0, 0), (0, 4 - weights.shape[1]))
    weights, joints = np.pad(weights, padding), np.pad(joints, padding)
    weights = weights / np.maximum(weights.sum(axis=1, keepdims=True), 1e-9)
    poses = [(MIRROR @ pose @ MIRROR).T.ravel().tolist() for pose in poses[:bones]]
    return (weights, joints), poses


def read_skin(store, scene, path_id, name, numbers):
    renderer = scene.tree(path_id)
    mesh = renderer["m_Mesh"]["m_FileID"], renderer["m_Mesh"]["m_PathID"]
    geometry = store.assets.geometry(scene.key, *mesh)
    joints = joints_of(scene, renderer, numbers)
    binding, poses = read_binding(store, scene, mesh, len(joints))
    parts = store.parts(scene, renderer, geometry, np.eye(4), binding)
    return dict(name=name, joints=joints, poses=poses, parts=parts)


def bones_of(scene, skins):
    return [scene.owner(bone["m_PathID"]) for skin in skins for bone in scene.tree(skin)["m_Bones"]]


def shown_parts(store, scene, gpid, matrix):
    """The meshes of an object with a `MeshRenderer`, or none."""
    for kind, path_id in scene.parts_of(gpid):
        if kind == "MeshRenderer" and scene.tree(path_id)["m_Enabled"]:
            geometry = store.assets.shown_geometry(scene, gpid)
            if geometry is not None:
                return store.parts(scene, scene.tree(path_id), geometry, matrix)
    return []


def garment_parts(store, scene, materials, tinted, geometry, binding):
    """What is seen of an item. Unity draws the last part of a mesh again for every material that
    is left over, and a part without a material not at all. `tinted` is the number of the material
    that gets the colour of the item."""
    seen = {min(number, len(geometry[3]) - 1): number for number in range(len(materials))}
    parts = []
    for part, number in seen.items():
        file_id, path_id = materials[number]
        pointer = dict(m_FileID=file_id, m_PathID=path_id)
        if part := store.part(scene, pointer, geometry, part, np.eye(4), binding):
            parts.append(part | dict(is_tinted=number == tinted))
    return parts


def read_wardrobe(store, numbers):
    """Everything that players can wear, by the number that Steam gives each item."""
    game, common = store.scene(GAME), store.scene(COMMON)
    wardrobe = {}
    for _, _, fields in Scripts(common).of("CosmeticItem"):
        number = fields.int()
        fields.text(), fields.text()  # name and description
        kind = fields.int()
        if kind not in GARMENTS and kind != HAT_KIND:
            continue
        fields.int(), fields.pointer()  # rarity and icon
        mesh, materials, tinted = fields.pointer(), fields.pointers(), fields.int()
        fields.int()  # what it can be exchanged for
        above, below, stays = fields.vector(), fields.vector(), fields.bool()
        geometry = store.assets.geometry(common.key, *mesh)
        item, binding = {}, None
        if kind == HAT_KIND:
            verts = geometry[0]
            item = dict(
                kind="hat",
                sinks=float(below[1]),
                stays=stays,
                height=float(verts[:, 2].max() - verts[:, 2].min()),
            )
        else:
            name, path_id = GARMENTS[kind]
            joints = joints_of(game, game.tree(path_id), numbers)
            binding, poses = read_binding(store, common, mesh, len(joints))
            item = dict(kind=name, joints=joints, poses=poses)
            if name == "hair":
                item["hat_place"] = [float(above[0]), float(above[1]), -float(above[2])]
        for name, worn in (("parts", materials), ("branded", materials + BRAND)):
            item[name] = garment_parts(store, common, worn, tinted, geometry, binding)
        assert number not in wardrobe, number
        wardrobe[number] = item
    return wardrobe


def read_player(store):
    scene = store.scene(GAME)
    extra = [
        gpid for gpid in scene.family(PLAYER_MODEL) if scene.tree(gpid)["m_Name"] in PLAYER_NODES
    ]
    skins = [path_id for path_id, _ in PLAYER_SKINS]
    nodes, numbers, paths = read_nodes(scene, PLAYER_MODEL, bones_of(scene, skins) + extra)
    checksums = {path_number(paths[gpid]): number for gpid, number in numbers.items()}

    common = store.scene(COMMON)
    clips = []
    for bank, path_id, name in PLAYER_CLIPS:
        clip = Clip((common if bank == COMMON else scene).tree(path_id))
        assert clip.name == name, (clip.name, name)
        rows = human_clip(clip, nodes[0]["position"][1])
        assert rows.shape[1] == FRAME
        clips.append(
            dict(
                name=name,
                seconds=clip.seconds,
                loops=clip.loops,
                frames=len(rows),
                first=store.values(rows),
            )
        )
    player = dict(
        nodes=nodes,
        skins=[read_skin(store, scene, path_id, name, numbers) for path_id, name in PLAYER_SKINS],
        things=[dict(name="crown", node=numbers[CROWN], parts=shown_parts(store, scene, CROWN, np.eye(4)))],
        avatar=read_avatar(common.tree(AVATAR), checksums),
        human_clips=clips,
        node_clips=[],
    )
    return player, read_wardrobe(store, numbers)


def read_clothes(store, player):
    """Sweater and trousers of every team, as numbers of materials (`TileManager.TeamToClothes`,
    `DodgeballSpawnManager.TeamToClothes`). They only change the texture of the usual ones.
    Then the hair of whoever is dressed (`OnlinePlayerCosmetics.SetCosmetics`), and the shirt of
    a body that falls over, which gets the colour number 0 (`PlayerRagdoll.MakeRagdoll`)."""
    usual = {skin["name"]: skin["parts"][0]["material"] for skin in player["skins"]}
    loader, clothes = store.assets.loader, {}
    common = store.scene(COMMON)
    clothes["hair"], shirt = (
        store.material(common, dict(m_FileID=0, m_PathID=path_id))[0] for path_id in (HAIR, SHIRT)
    )
    store.materials.append(store.materials[shirt] | dict(color=[1.0, 0.0, 0.0, 1.0]))
    clothes["fallen_shirt"] = len(store.materials) - 1
    for mode, (level, script) in CLOTHES.items():
        scene = store.scene(level)
        [(_, _, fields)] = Scripts(scene).of(script)
        fields.pointers()  # tiles or spawn zones
        if script == "TileManager":
            fields.pointer(), fields.pointer()  # sounds
            for _ in range(4):
                fields.color()
        lists = []
        for name in ("sweater", "trousers"):
            lists.append([])
            for pointer in fields.pointers():
                bank, texture = loader.get_obj(scene.key, *pointer)
                material = dict(store.materials[usual[name]])
                material["texture"] = store.assets.texture(bank, texture.path_id)
                assert material["texture"], (mode, name)
                if material not in store.materials:
                    store.materials.append(material)
                lists[-1].append(store.materials.index(material))
        clothes[mode] = [list(team) for team in zip(*lists)]
    return clothes


def read_node_clip(store, scene, path_id, name, nodes):
    clip = Clip(scene.tree(path_id))
    assert clip.name == name, (clip.name, name)
    return dict(
        name=name,
        seconds=clip.seconds,
        loops=clip.loops,
        frames=len(clip.frames()),
        tracks=[
            dict(node=node, kind=kind, first=store.values(values))
            for node, kind, values in node_clip(clip, nodes)
        ],
    )


def read_crab(store):
    scene = store.scene(CRAB_LEVEL)
    named = lambda root, name: next(
        gpid for gpid in scene.family(root) if scene.tree(gpid)["m_Name"] == name
    )
    root = next(gpid for gpid in scene.all("GameObject") if scene.tree(gpid)["m_Name"] == "Crab")
    armature, hat = named(root, "Armature"), named(root, "SantaHat")
    skin = next(
        path_id for gpid in scene.family(root) for kind, path_id in scene.parts_of(gpid)
        if kind == "SkinnedMeshRenderer"
    )
    wanted = [*bones_of(scene, [skin]), hat, named(root, "SlamPos")]
    nodes, numbers, _ = read_nodes(scene, root, wanted)
    below = family_paths(scene, armature)
    checksums = {
        path_number(path): numbers[gpid] for gpid, path in below.items() if gpid in numbers
    }

    assets = store.scene(CRAB_ASSETS)
    return dict(
        nodes=nodes,
        skins=[read_skin(store, scene, skin, "crab", numbers)],
        things=[dict(name="hat", node=numbers[hat], parts=shown_parts(store, scene, hat, np.eye(4)))],
        avatar=None,
        human_clips=[],
        node_clips=[read_node_clip(store, assets, *clip, checksums) for clip in CRAB_CLIPS],
    )


def read_prefab(store, scene, root, has_size=True):
    """A thing of one or more meshes, in the axes of its root but with the root's size."""
    from_world = np.linalg.inv(scene.world(root)[0])
    if has_size:
        size = xyz(scene.tree(scene.place_of(root))["m_LocalScale"])
        from_world = np.diag([*size, 1.0]) @ from_world
    parts = []
    for gpid in scene.family(root):
        if scene.world(gpid)[1]:
            parts += shown_parts(store, scene, gpid, from_world @ scene.world(gpid)[0])
    return parts, from_world


def place_in(scene, from_world, transform):
    """Where a child of a prefab is, in Bevy's axes."""
    x, y, z = (from_world @ scene.world(scene.owner(transform))[0])[:3, 3]
    return [x, y, -z]


def read_items(store):
    """The prefabs of all items and how they lie in the hands (`ItemData`, `ItemPrefab`)."""
    scene = store.scene(ITEMS)
    items = []
    for path_id in ITEM_DATA:
        fields = Fields(scene.objs[path_id].get_raw_data())
        fields.pointer(), fields.bool(), fields.pointer(), fields.text()
        fields.skip(3)  # numbers and type
        _, prefab = fields.pointer()
        fields.pointer(), fields.pointer(), fields.text()  # icons and name
        fields.skip(4)  # ammunition
        offset, angles, others_offset = fields.vector(), fields.vector(), fields.vector()
        parts, from_world = read_prefab(store, scene, prefab)
        grips, tip = read_grips(scene, prefab, from_world)
        items.append(
            dict(
                parts=parts,
                offset=[*offset[:2], -offset[2]],
                others_offset=[*others_offset[:2], -others_offset[2]],
                angles=angles.tolist(),
                right_grip=grips[0],
                left_grip=grips[1],
                tip=tip,
            )
        )
    return items


def read_grips(scene, prefab, from_world):
    """Where the hands hold an item, and where the bullets leave it (`ItemPrefab`, `ItemGun`)."""
    for kind, path_id in scene.parts_of(prefab):
        if kind != "MonoBehaviour":
            continue
        fields = Fields(scene.objs[path_id].get_raw_data())
        fields.pointer(), fields.bool()
        _, script = fields.pointer()
        fields.text()
        if script not in (148, 884, 1038, 1207):  # `ItemGun`, `-Melee`, `-Throwable`, `-Other`
            continue
        fields.skip(2)
        fields.pointer(), fields.pointer()  # data and the effect of picking it up
        hands = [fields.pointer()[1], fields.pointer()[1]]
        places = [place_in(scene, from_world, hand) if hand else None for hand in hands]
        tip = None
        if script == 148:
            tip = place_in(scene, from_world, fields.pointer()[1])
        return places, tip
    return [None, None], None


def read_effects(store):
    effects = {}
    for name, (bank, root) in EFFECTS.items():
        scene = store.scene(bank)
        # The size of a shock wave grows.
        effect = read_effect(store, scene, root, has_size=name != "ring")
        assert effect["systems"] or effect["trails"], name
        effect["seconds"] = next(
            (fields.float() for _, owner, fields in Scripts(scene).of("DestroyObject") if owner == root),
            None,
        )
        effects[name] = effect
    return effects


def read_pieces(store):
    """The body parts of a player who explodes: where they are, and the boxes that collide."""
    scene = store.scene(GAME)
    whole = np.linalg.inv(scene.world(EXPLODED_PLAYER)[0])
    size = xyz(scene.tree(scene.place_of(EXPLODED_PLAYER))["m_LocalScale"])[0]
    pieces = []
    for gpid in scene.family(EXPLODED_PLAYER):
        boxes = [scene.tree(pid) for kind, pid in scene.parts_of(gpid) if kind == "BoxCollider"]
        if not boxes:
            continue
        # Arms and legs of one side are mirrored.
        stretch = xyz(scene.tree(scene.place_of(gpid))["m_LocalScale"]) * size
        x, y, z = (whole @ scene.world(gpid)[0])[:3, 3] * size
        middle = xyz(boxes[0]["m_Center"]) * stretch * [1, 1, -1]
        pieces.append(
            dict(
                parts=shown_parts(store, scene, gpid, np.diag([*stretch, 1.0])),
                place=[x, y, -z],
                turn=mirrored(scene.rotation(EXPLODED_PLAYER).T @ scene.rotation(gpid)),
                middle=middle.tolist(),
                size=np.abs(xyz(boxes[0]["m_Size"]) * stretch).tolist(),
            )
        )
    return pieces


def main(source: Path, dest: Path):
    textures = dest / "textures"
    textures.mkdir(exist_ok=True, parents=True)
    loader = BankLoader(source)
    store = Store(Assets(loader, textures))
    scene = dict(format=FORMAT)
    player, scene["wardrobe"] = read_player(store)
    scene["figures"] = dict(player=player, crab=read_crab(store))
    scene["clothes"] = read_clothes(store, player)
    scene["items"] = read_items(store)
    scene["things"] = {
        name: read_prefab(store, store.scene(bank), root, has_size)[0]
        for name, (bank, root, has_size) in THINGS.items()
    }
    scene["effects"] = read_effects(store)
    scene["pieces"] = read_pieces(store)
    items = store.scene(ITEMS)
    scene["decals"] = {
        name: store.material(items, dict(m_FileID=0, m_PathID=path_id))[0]
        for name, path_id in DECALS.items()
    }
    scene["swing"] = read_node_clip(store, store.scene(GAME), *SWING, {path_number(""): 0})
    scene["materials"] = store.materials
    for name in ("vertices", "skinned", "corners", "clips"):
        (dest / f"{name}.bin").write_bytes(getattr(store, name))
    tmp = dest / "scene.tmp"
    tmp.write_text(json.dumps(scene, allow_nan=False))
    tmp.replace(dest / "scene.json")
    print(
        "Model import OK:",
        len(scene["figures"]), "figures,",
        sum(len(f["human_clips"]) + len(f["node_clips"]) for f in scene["figures"].values()), "motions,",
        len(scene["wardrobe"]), "things to wear,",
        len(scene["items"]), "items,",
        len(scene["effects"]), "effects,",
        len(store.materials), "materials",
    )


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
