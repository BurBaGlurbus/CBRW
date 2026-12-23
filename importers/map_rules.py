"""What online games need to know about a map: where players appear, which places count, what
moves with the clock of the round and what can break. `import_map.py` writes it into
`scene.json`; `source/online/map.rs` and `source/online/level.rs` read it."""
from functools import cache

import numpy as np

from map_loose import doors, lost
from map_signs import signs_of
from unity_assets import MIRROR, Scene, Scripts, mat_quat, quat_mat, turn_of, xyz

# `GameModeData.type` of King of the Hill, the only mode with objects of its own in the maps
# (`OnlyShowForGamemode.Awake` `0x13A7A20`). It is not the number that packets use.
KING_TYPE = 9
# Numbers of the modes in the packets.
WAITING = 0
KING_OF_THE_HILL = 2
LIGHTS_OUT = 7
HAT_KING = 10

# Number of a tile that `TileManager` does not list.
UNLISTED = -1

SLAB_CELL = 8.0

ITEMS = ("ItemOther", "ItemGun", "ItemMelee", "ItemThrowable", "ItemAmmo", "Money")


def place(vector):
    """A point or direction of Unity in Bevy's axes."""
    return [float(vector[0]), float(vector[1]), -float(vector[2])]


def turning(vector):
    """An axis of rotation or angles around the axes: mirroring z turns around x and y."""
    return [-float(vector[0]), -float(vector[1]), float(vector[2])]


def cube(size):
    """Texture places follow the coordinates (`DeathFromAboveVoxelRenderer` `0x1516000`)."""
    corners = 0.5 * size * np.array([[-1.0, -1.0], [-1.0, 1.0], [1.0, 1.0], [1.0, -1.0]])
    verts, norms, uvs, triangles = [], [], [], []
    for axis in range(3):
        a, b = [(2, 1), (0, 2), (0, 1)][axis]
        for side in (-1.0, 1.0):
            first = len(verts)
            for corner in corners:
                point, normal = np.zeros(3), np.zeros(3)
                point[a], point[b], point[axis] = corner[0], corner[1], side * 0.5 * size
                normal[axis] = side
                verts.append(point), norms.append(normal), uvs.append(corner)
            face = np.array([[0, 1, 2], [0, 2, 3]]) + first
            turned = np.cross(verts[first + 1] - verts[first], verts[first + 2] - verts[first])
            triangles.append(face if turned[axis] * side > 0.0 else face[:, ::-1])
    return np.array(verts), np.array(norms), np.array(uvs), [np.vstack(triangles).astype(np.int32)]


class Template:
    """A prefab that appears later, for example a platform."""

    def __init__(self, scene, root, part):
        self.scene = scene
        self.root = root
        self.part = part


class MapRules:
    def __init__(self, scene: Scene, assets):
        self.scene = scene
        self.assets = assets
        self.scripts = Scripts(scene)
        # Movable or breakable groups of objects. Their triangles and colliders are written
        # relative to `position` and `rotation`, with the scale already applied.
        self.parts = []
        self.templates = []
        self.zones = []
        self._to_part = []
        self._roots = {}
        self._switched = set()
        self._left_out = set()
        self._traits = {}
        self._scrolls = {}
        self._pane_surfaces = {}
        self._paints = {}
        self._usable = set()
        self._collect_winner()
        self._collect_loose()
        self._collect_moving()
        self._collect_panes()
        self._collect_tiles()
        self._collect_stage()
        self._collect_pieces()
        self._collect_boulder()
        self._collect_usable()
        self._collect_modes()
        self._collect_statue()
        self._collect_crab()
        self._collect_ground()
        self._collect_zones_of_movement()
        self._collect_touch(self.scene, self.scripts, self.scene.all("GameObject"))

    # ---- parts -----------------------------------------------------------

    def _add_part(self, kind, gpid, scene=None, **data):
        scene = scene or self.scene
        bevy = self._pose(scene, gpid)
        number = len(self.parts)
        self._to_part.append(np.linalg.inv(bevy))
        self.parts.append(
            {
                "kind": kind,
                "position": bevy[:3, 3].tolist(),
                "rotation": mat_quat(bevy[:3, :3]),
                **data,
            }
        )
        if scene is self.scene:
            self._roots[gpid] = number
        return number

    @staticmethod
    def _pose(scene, gpid):
        """Place and rotation of an object in Bevy's axes, without its scale."""
        pose = np.eye(4)
        pose[:3, :3] = scene.rotation(gpid)
        pose[:3, 3] = scene.world(gpid)[0][:3, 3]
        return MIRROR @ pose @ MIRROR

    def _add_template(self, kind, pointer, **data):
        """A prefab as a part that is not in the map yet."""
        bank, obj = self.scene.loader.get_obj(self.scene.key, *pointer)
        if obj is None:
            return None
        scene = Scene(self.scene.loader, bank)
        number = self._add_part(kind, obj.path_id, scene, **data)
        self.templates.append(Template(scene, obj.path_id, number))
        family = [g for g in scene.family(obj.path_id) if self._active_in(scene, g, obj.path_id)]
        self._collect_touch(scene, Scripts(scene), family, number)
        return number

    @staticmethod
    def _active_in(scene, gpid, root):
        while gpid is not None:
            if gpid != root and not scene.tree(gpid)["m_IsActive"]:
                return False
            if gpid == root:
                return True
            gpid = scene.parent(gpid)
        return False

    @cache
    def part_of(self, gpid):
        """Number of the part to which an object of the level belongs."""
        while gpid is not None:
            if gpid in self._roots:
                return self._roots[gpid]
            gpid = self.scene.parent(gpid)
        return None

    @cache
    def is_shown(self, gpid):
        """Whether an object is there at the start, or appears together with its part."""
        while gpid is not None:
            if gpid in self._left_out:
                return False
            if not self.scene.tree(gpid)["m_IsActive"] and gpid not in self._switched:
                return False
            gpid = self.scene.parent(gpid)
        return True

    def to_part(self, part):
        """From Bevy's world to the part's own axes."""
        return np.eye(4) if part is None else self._to_part[part]

    def components(self, kind):
        """All components of a kind that somebody may see or touch: scene, component, its
        number, owner, part and the matrix from the object to the world or to the part."""
        for pid in self.scene.all(kind):
            component = self.scene.tree(pid)
            gpid = component["m_GameObject"]["m_PathID"]
            if component["m_Enabled"] and self.is_shown(gpid):
                part = self.part_of(gpid)
                yield self.scene, component, pid, gpid, part, self._matrix(self.scene, gpid, part)
        for template in self.templates:
            scene, part = template.scene, template.part
            for gpid in scene.family(template.root):
                if not self._active_in(scene, gpid, template.root):
                    continue
                for found, pid in scene.parts_of(gpid):
                    if found == kind and scene.tree(pid)["m_Enabled"]:
                        yield scene, scene.tree(pid), pid, gpid, part, self._matrix(scene, gpid, part)

    def _matrix(self, scene, gpid, part):
        return self.to_part(part) @ MIRROR @ scene.world(gpid)[0]

    # ---- what the scripts do ---------------------------------------------

    def _shown_scripts(self, name):
        for pid, gpid, fields in self.scripts.of(name):
            if self.is_shown(gpid):
                yield pid, gpid, fields

    def owners_of(self, name):
        """The objects that are there at the start and have a script with this name."""
        return [gpid for _, gpid, _ in self._shown_scripts(name)]

    def _collect_winner(self):
        """The figure of the win screen dances and wears the clothes of the winner, so the game
        draws it with the figures of all players. `WinManager` lists four texts before it."""
        for _, _, f in self.scripts.of("WinManager"):
            f.skip(4 * 3)
            self._left_out.add(self.scripts.owner(f.pointer()[1]))

    def _collect_loose(self):
        """What physics moves: doors swing, and what the ground does not hold is never seen."""
        self._left_out.update(lost(self.scene))
        for gpid, hinge, door in doors(self.scene):
            if self.is_shown(gpid):
                self._add_part("door", gpid, hinge=place(hinge), **door)

    def _collect_moving(self):
        """`MovingObject`, `RotationObject`, `RisingLava` and `MoveLava` follow the clock."""
        for _, gpid, f in self._shown_scripts("MovingObject"):
            offset, speed, phase = f.vector(), f.float(), f.float()
            self._add_part("slide", gpid, offset=place(offset), speed=speed, phase=phase)
        for _, gpid, f in self._shown_scripts("RotationObject"):
            axis, speed, phase = f.vector(), f.float(), f.float()
            self._add_part("turn", gpid, axis=axis.tolist(), speed=speed, phase=phase)
        for _, gpid, f in self._shown_scripts("RisingLava"):
            f.vector()
            top, seconds = f.vector(), f.float()
            height = float(top[1] - self.scene.world(gpid)[0][1, 3])
            self._add_part("rising_lava", gpid, height=height, seconds=seconds)
        for _, gpid, f in self._shown_scripts("MoveLava"):
            height, low, high, move = f.float(), f.float(), f.float(), f.float()
            self._add_part("pulsing_lava", gpid, height=height, low=low, high=high, move=move)

    def _collect_panes(self):
        """`GlassManager` lists the panes in the order of the packets."""
        order = []
        for _, _, f in self._shown_scripts("GlassManager"):
            order += [pid for _, pid in f.pointers()]
        for pid, gpid, f in self._shown_scripts("GlassBreak"):
            number, skipped, solid = f.int(), f.bool(), f.pointer()
            index = order.index(pid) if pid in order else None
            part = self._add_part("pane", gpid, id=None if skipped else number, index=index)
            self._pane_surfaces[part] = self.scene.loader.get_obj(self.scene.key, *solid)
            self._add_zones(self.scene, gpid, part, {"kind": "pane", "part": part})

    def _collect_tiles(self):
        """`TileManager` lists the tiles and the colours of the four teams. Splat has one tile
        more, which takes colours as well but has no number of its own."""
        for _, _, f in self._shown_scripts("TileManager"):
            tiles = [pid for _, pid in f.pointers()]
            f.pointer()
            f.pointer()
            self.team_colors = [f.color()[:3] for _ in range(4)]
            others = [pid for pid, _, _ in self._shown_scripts("Tile") if pid not in tiles]
            numbered = [*enumerate(tiles), *((UNLISTED, pid) for pid in others)]
            for index, pid in numbered:
                gpid = self.scripts.owner(pid)
                fields = self.scripts.fields(pid)
                fields.pointer()
                moving = self.scene.owner(fields.pointer()[1])
                up = self.scene.world(gpid)[0][:3, 1]
                self._add_part("tile", moving, index=index, inward=place(-up / np.linalg.norm(up)))
                self._add_zones(self.scene, gpid, None, {"kind": "tile", "index": index})

    def _collect_stage(self):
        """`StageController`: five buttons, two force fields and the body that keeps others out."""
        for _, _, f in self._shown_scripts("StageController"):
            buttons = [pid for _, pid in f.pointers()]
            is_open = self.assets.material(self.scene.key, *f.pointer())[0]
            f.pointer()  # the closed look is the one in the scene
            visuals = [pid for _, pid in f.pointers()]
            body = f.pointer()[1]
            for index, pid in enumerate(buttons):
                button = self.scripts.owner(pid)
                self._add_part("stage_button", self.scene.parent(button), index=index)
                self._usable.update(self.scene.family(button))
                part = self.part_of(button)
                self._add_zones(self.scene, button, part, {"kind": "stage_button", "index": index})
            for gpid in visuals:
                self._add_part("force_field", gpid, open=is_open)
            part = self._add_part("stage", body)
            for _, gpid, push in self._shown_scripts("StageForceField"):
                zone = {"kind": "stage", "push": place(push.vector()), "part": part}
                self._add_zones(self.scene, gpid, part, zone)

    def _collect_pieces(self):
        """Platforms of The Floor Is Lava (`PiecesManager`) and the blocks of Block Drop."""
        for _, _, f in self._shown_scripts("PiecesManager"):
            distance, piece = f.float(), f.pointer()
            f.pointers()
            for _ in range(f.int()):
                f.int()
            start = f.pointer()[1]
            if start:
                self._add_part("start_platform", start)
                self._add_template("platform", piece, distance=distance)
        for _, _, f in self._shown_scripts("BlockDropBlockManager"):
            f.skip(5)
            prefab, _, paint = f.pointer(), f.pointer(), f.pointer()
            part = self._add_template("falling_block", prefab)
            self._paints[part] = (self.scene.key, *paint)
        for _, _, f in self._shown_scripts("DeathFromAboveBlockManager"):
            f.skip(5)
            for _ in range(4):
                f.pointer()
            f.float(), f.pointer()
            self._add_part("slab", self.scripts.owner(f.pointer()[1]))
            f.pointer()
            self.slab_sun = f.pointer()[1]

    def _collect_boulder(self):
        """`BoulderController`: where boulders of the Race start."""
        self.boulders = []
        for _, _, f in self._shown_scripts("BoulderController"):
            for _, transform in f.pointers():
                matrix, _ = self.scene.world(self.scene.owner(transform))
                self.boulders.append(place(matrix[:3, 3]))
            self._add_template("boulder", f.pointer())

    def _collect_usable(self):
        """Buttons and snow piles are parts, because what a player can use gets an outline."""
        for script in ("LobbyReadyInteract", "SnowballPile"):
            for _, gpid, f in self._shown_scripts(script):
                number, skipped = f.int(), f.bool()
                if not skipped:
                    self._add_part("object", gpid, id=number)
                    self._usable.update(self.scene.family(gpid))

    def _collect_modes(self):
        """What only one mode shows or hides: `OnlyShowForGamemode`, the `Dorm` and score boards.
        Objects that the first two name are there in every mode if they are active in the file."""
        for _, _, f in self._shown_scripts("OnlyShowForGamemode"):
            mode = f.int()
            if mode == KING_TYPE:
                self._add_mode_parts(KING_OF_THE_HILL, f.pointers())
            else:
                print(f"warning: objects for the unknown mode {mode}")
        for _, _, f in self._shown_scripts("Dorm"):
            self._add_mode_parts(WAITING, f.pointers())
            self._add_mode_parts(LIGHTS_OUT, f.pointers())
            self._add_part("not_in", f.pointer()[1], mode=LIGHTS_OUT)
        # Boards take themselves away in all other modes. A board of the hats has a second script
        # that does it (`StandoffScoreboard.Start` `0x12521D0`, `KingScoreboard.Start` `0x1400010`).
        for script, mode in (("HatScoreboard", HAT_KING), ("KingScoreboard", KING_OF_THE_HILL)):
            for gpid in self.owners_of(script):
                if self.part_of(gpid) is None:
                    self._add_part("only_in", gpid, mode=mode)
        self.is_shown.cache_clear()
        self.part_of.cache_clear()

    def _add_mode_parts(self, mode, pointers):
        for _, gpid in pointers:
            if gpid in self.scene.objs and not self.scene.tree(gpid)["m_IsActive"]:
                self._switched.add(gpid)
                self._add_part("only_in", gpid, mode=mode)

    def _collect_statue(self):
        """`RedLightStatue` turns as a whole; it sees from its head."""
        self.statue = None
        for _, gpid, f in self._shown_scripts("RedLightStatue"):
            head = self.scene.owner(f.pointer()[1])
            self._add_part("statue", gpid)
            self.statue = place(self.scene.world(head)[0][:3, 3])

    def _collect_crab(self):
        """`CrabFightCrabManager`: the boss of Crab Fight. It appears during the round, so its
        body is neither drawn nor solid here. Everything is relative to its own place."""
        self.crab = None
        animators = [f for _, _, f in self.scripts.of("CrabFightCrabAnimator")]
        for (_, _, f), animator in zip(self._shown_scripts("CrabFightCrabManager"), animators):
            f.pointer()
            crab = f.pointer()[1]
            pose = self._pose(self.scene, crab)
            # Five prefabs and the place where it lands come first.
            animator.skip(5 * 3 + 3)
            self.crab = {
                "position": pose[:3, 3].tolist(),
                "rotation": mat_quat(pose[:3, :3]),
                "ring": self._transform_place(animator.pointer()[1]),
                "bones": list(self._crab_bones(crab, np.linalg.inv(pose))),
            }

    def _crab_bones(self, crab, to_crab):
        """The boxes that move with the bones of the crab."""
        bounces = {gpid: f for _, gpid, f in self.scripts.of("BouncePlayer")}
        for gpid in self.scene.family(crab):
            for kind, pid in self.scene.parts_of(gpid):
                if kind != "BoxCollider":
                    continue
                box = self.scene.tree(pid)
                scale = np.linalg.norm(self.scene.world(gpid)[0][:3, :3], axis=0)
                pose = to_crab @ self._pose(self.scene, gpid)
                bounce = bounces.get(gpid)
                yield {
                    "name": self.scene.tree(gpid)["m_Name"],
                    "position": pose[:3, 3].tolist(),
                    "rotation": mat_quat(pose[:3, :3]),
                    "middle": place(xyz(box["m_Center"]) * scale),
                    "size": np.abs(xyz(box["m_Size"]) * scale).tolist(),
                    "bounce": bounce and self._bounce(bounce, [0.0, 0.0, 0.0]),
                }

    def _collect_ground(self):
        """`ScrollingGroundController`: ground and rails rush past the train, which shakes."""
        self.shakes = False
        for _, _, f in self._shown_scripts("ScrollingGroundController"):
            self.shakes = True
            speed, ground, tracks = f.float(), f.pointer()[1], f.pointer()[1]
            # (renderer, number of the material): texture repeats per second.
            self._scrolls[(ground, 0)] = [speed, 0.0]
            self._scrolls[(tracks, 1)] = [0.0, speed * 4.0]

    def _collect_zones_of_movement(self):
        """Water to swim in and ladders. Below most maps, water and lava only splash."""
        self._movement = {}
        for script, kind in (("DetectUnderWater", "water"), ("Ladder", "ladder")):
            for _, gpid, _ in self._shown_scripts(script):
                self._movement[gpid] = kind

    def movement_of(self, scene, gpid):
        """How players move inside of the triggers of an object, if not as always."""
        return self._movement.get(gpid) if scene is self.scene else None

    def _collect_touch(self, scene, scripts, objects, part=None):
        """Things that push or kill whoever touches them, and the places that count."""
        wanted = set(objects)

        def found(name):
            for _, gpid, fields in scripts.of(name):
                shown = gpid in wanted and (scene is not self.scene or self.is_shown(gpid))
                if shown:
                    yield gpid, fields, part if scene is not self.scene else self.part_of(gpid)

        for gpid, f, owner in found("BouncePlayer"):
            middle = self.to_part(owner) @ MIRROR @ scene.world(gpid)[0][:, 3]
            bounce = self._bounce(f, middle[:3].tolist())
            if bounce is not None:
                self._traits[(id(scene), gpid)] = {"bounce": bounce}
                self._add_zones(scene, gpid, owner, {"kind": "bounce", **bounce})
        for gpid, f, owner in found("JumpPad"):
            self._add_zones(scene, gpid, owner, {"kind": "jump_pad", "push": f.float()})
        for gpid, _, _ in found("ScrollingGroundCollider"):
            self._traits[(id(scene), gpid)] = {"deadly": True}
        for gpid, _, owner in found("RedLightSafeZone"):
            self._add_zones(scene, gpid, owner, {"kind": "safe"})
        for gpid, f, owner in found("WaterSplash"):
            _, splash = scene.loader.get_obj(scene.key, *f.pointer())
            zone = {"kind": "splash", "is_lava": splash.peek_name() == "LavaSplash"}
            self._add_zones(scene, gpid, owner, zone)

    @staticmethod
    def _bounce(f, middle):
        """What a `BouncePlayer` does to a player; `middle` is its own place."""
        rest, force, factor, lift, damage = f.float(), f.float(), f.float(), f.float(), f.int()
        direction = f.vector()
        from_middle, stops_fall, disabled = f.bool(), f.bool(), f.bool()
        if disabled:
            return None
        return {
            "rest": rest,
            "push": force * factor,
            "lift": lift,
            "damage": damage,
            "direction": place(direction),
            "middle": middle if from_middle else None,
            "stops_fall": stops_fall,
        }

    def traits_of(self, scene, gpid):
        """What a solid collider does to a player who touches it."""
        return self._traits.get((id(scene), gpid), {})

    def is_usable(self, scene, gpid):
        """Whether an object gets an outline when a player can use it."""
        return scene is self.scene and gpid in self._usable

    def scroll_of(self, renderer_pid, material):
        return self._scrolls.get((renderer_pid, material))

    def paint_of(self, part):
        """The material that a script gives a part: scene file and pointer."""
        return self._paints.get(part)

    def solid_pane(self, part):
        """The prefab that replaces a pane which does not break: scene file and object."""
        return self._pane_surfaces.get(part)

    def made_geometry(self, part):
        """Shapes that scripts build: one cell of the slab of Death From Above."""
        if part is not None and self.parts[part]["kind"] == "slab":
            return cube(SLAB_CELL)
        return None

    # ---- zones -----------------------------------------------------------

    def _add_zones(self, scene, gpid, part, effect):
        """The triggers of an object as exact shapes, relative to its part."""
        matrix = self.to_part(part) @ MIRROR @ scene.world(gpid)[0]
        for kind, pid in scene.parts_of(gpid):
            if not kind.endswith("Collider"):
                continue
            collider = scene.tree(pid)
            if not collider["m_Enabled"] or not collider["m_IsTrigger"]:
                continue
            shape = self._shape(scene, kind, collider, matrix)
            if shape is not None:
                self.zones.append({**effect, "part": part, "shape": shape})

    def _shape(self, scene, kind, collider, matrix):
        scale = np.linalg.norm(matrix[:3, :3], axis=0)
        if kind == "BoxCollider":
            center = matrix[:3, :3] @ xyz(collider["m_Center"]) + matrix[:3, 3]
            size = np.abs(xyz(collider["m_Size"]) * scale)
            rotation = mat_quat(turn_of(matrix))
            return {"form": "box", "center": center.tolist(), "rotation": rotation, "size": size.tolist()}
        if kind == "SphereCollider":
            center = matrix[:3, :3] @ xyz(collider["m_Center"]) + matrix[:3, 3]
            radius = float(collider["m_Radius"]) * float(np.max(scale))
            return {"form": "ball", "center": center.tolist(), "radius": radius}
        if kind == "MeshCollider":
            mesh = collider["m_Mesh"]
            geometry = self.assets.geometry(scene.key, mesh["m_FileID"], mesh["m_PathID"])
            if geometry is None:
                return None
            points = np.unique(np.round(geometry[0], 5), axis=0)
            points = points @ matrix[:3, :3].T + matrix[:3, 3]
            return {"form": "hull", "points": np.round(points, 5).tolist()}
        return None

    # ---- facts -----------------------------------------------------------

    def facts(self):
        """The section `network`."""
        kill_heights = [f.float() for _, _, f in self._shown_scripts("KillPlayerOutOfBounds")]
        return {
            "spawn_zones": self._spawn_zones(),
            "sides": self._sides(),
            "kill_height": max(kill_heights) if kill_heights else None,
            "objects": self._objects(),
            "zones": self.zones,
            "team_colors": getattr(self, "team_colors", []),
            "boulders": self.boulders,
            "statue": self.statue,
            "crab": self.crab,
            "shakes": self.shakes,
            "score_sparks": self._score_sparks(),
            "overview": self._overview(),
            "signs": signs_of(self.scene, self.scripts, self.is_shown, self.part_of),
        }

    def _rectangle(self, gpid, fields):
        size = fields.vector()
        center = self.scene.world(gpid)[0][:3, 3]
        return {"center": place(center), "size": [float(size[0]), float(size[2])]}

    def _spawn_zones(self):
        sides = {pid for zones in self._side_lists() for pid in zones}
        return [
            self._rectangle(gpid, fields)
            for pid, gpid, fields in self._shown_scripts("SpawnZone")
            if pid not in sides
        ]

    def _side_lists(self):
        for _, _, f in self._shown_scripts("DodgeballSpawnManager"):
            yield [pid for _, pid in f.pointers()]

    def _sides(self):
        """Where the teams of Dodgeball appear, in the order of the teams."""
        return [
            self._rectangle(self.scripts.owner(pid), self.scripts.fields(pid))
            for zones in self._side_lists()
            for pid in zones
        ]

    def _objects(self):
        """Everything with a number that all computers know (`SharedObject.Start` `0x11DD020`)."""
        kinds = [
            ("LobbyReadyInteract", "ready_button"),
            ("SnowballPile", "snow_pile"),
            ("GlassBreak", "stone"),
            ("SharedObject", "other"),
            *((item, "other") for item in ITEMS),
        ]
        found = []
        for script, kind in kinds:
            for _, gpid, f in self._shown_scripts(script):
                number, skipped = f.int(), f.bool()
                if not skipped:
                    position = self.scene.world(gpid)[0][:3, 3]
                    found.append({"id": number, "kind": kind, "position": place(position)})
        return found

    def _score_sparks(self):
        """Particles rise here while this player holds the hill (`ScoreVisuals`)."""
        for _, gpid, _ in self._shown_scripts("ScoreVisuals"):
            return place(self.scene.world(gpid)[0][:3, 3])
        return None

    def _overview(self):
        """The camera that shows the map before a round (`MapCamera`)."""
        for _, gpid, _ in self.scripts.of("MapCamera"):
            matrix, _ = self.scene.world(gpid)
            camera = next(
                (self.scene.tree(pid) for kind, pid in self.scene.parts_of(gpid) if kind == "Camera"),
                {},
            )
            view = {
                "position": place(matrix[:3, 3]),
                "rotation": mat_quat((MIRROR @ matrix @ MIRROR)[:3, :3]),
                "field_of_view": float(camera.get("field of view", 60.0)),
            }
            for _, owner, f in self.scripts.of("RotateAround"):
                if owner == gpid:
                    center, speed = f.pointer()[1], f.float()
                    view["orbit"] = {"center": self._transform_place(center), "speed": -speed}
            for _, owner, f in self.scripts.of("CameraMove"):
                if owner == gpid:
                    target, _, speed, look = f.pointer()[1], f.bool(), f.float(), f.bool()
                    view["approach"] = {
                        "target": self._transform_place(target),
                        "speed": speed,
                        "look": look,
                    }
            return view
        return None

    def _transform_place(self, transform):
        return place(self.scene.world(self.scene.owner(transform))[0][:3, 3])
