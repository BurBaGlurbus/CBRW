"""Reading Unity's animation clips and the avatar that says how a person's bones can move.

Unity stores the motions of people as muscles: numbers between -1 and 1 that every human
skeleton can follow. The game turns them into bones itself (`source/lobby/figures/human.rs`);
here they are only read. Everything stays in Unity's axes except the tracks of `node_clip`."""
import math
import struct
import zlib

import numpy as np

# Where the parts of a frame of `human_clip` are.
MUSCLES = 55
FRAME = MUSCLES + 3 + 4 + 2

TRANSFORM, ANIMATOR = 4, 95
# Attributes of a Transform and the number of their curves.
PLACE, TURN, STRETCH, ANGLES = 1, 2, 3, 4
WIDTHS = {PLACE: 3, TURN: 4, STRETCH: 3, ANGLES: 3}
# Attributes of an Animator.
BODY_PLACE, BODY_TURN, FIRST_MUSCLE = 7, 10, 42

# For every human bone the muscles that turn it about its x, y and z axis.
BONE_MUSCLES = {
    0: (-1, -1, -1),  # hips
    7: (2, 1, 0), 8: (5, 4, 3), 9: (8, 7, 6),  # spine, chest, upper chest
    10: (11, 10, 9), 11: (14, 13, 12),  # neck, head
    1: (23, 22, 21), 3: (25, -1, 24), 5: (-1, 27, 26),  # left leg
    2: (31, 30, 29), 4: (33, -1, 32), 6: (-1, 35, 34),  # right leg
    12: (-1, 38, 37), 14: (41, 40, 39), 16: (43, -1, 42), 18: (-1, 45, 44),  # left arm
    13: (-1, 47, 46), 15: (50, 49, 48), 17: (52, -1, 51), 19: (-1, 54, 53),  # right arm
}


def data(value):
    """Unity hides some structures behind a pointer with the only field `data`."""
    return value["data"] if isinstance(value, dict) and list(value) == ["data"] else value


def path_number(path):
    return zlib.crc32(path.encode("utf-8"))


class Clip:
    """The curves of an `AnimationClip`: first those with keys, then those with one value for
    each frame, then those that never change."""

    def __init__(self, tree):
        self.name = tree["m_Name"]
        muscles = tree["m_MuscleClip"]
        self.start = muscles["m_StartTime"]
        self.seconds = muscles["m_StopTime"] - self.start
        self.loops = bool(muscles["m_LoopTime"])
        self.keeps_place = bool(muscles["m_KeepOriginalPositionXZ"])
        self.rate = float(tree["m_SampleRate"])
        self.bindings = tree["m_ClipBindingConstant"]["genericBindings"]
        curves = data(muscles["m_Clip"])
        self.keys = self._read_keys(curves["m_StreamedClip"])
        self.keyed = curves["m_StreamedClip"]["curveCount"]
        self.dense = curves["m_DenseClip"]
        self.constant = np.array(curves["m_ConstantClip"]["data"], dtype=np.float64)

    @staticmethod
    def _read_keys(streamed):
        """Per curve: when each piece begins, and its four factors."""
        raw = np.array(streamed["data"], dtype=np.uint32).tobytes()
        keys = {}
        at = 0
        while at < len(raw):
            time, count = struct.unpack_from("<fi", raw, at)
            at += 8
            for _ in range(count):
                curve, *factors = struct.unpack_from("<i4f", raw, at)
                at += 20
                keys.setdefault(curve, []).append((time, factors))
        return {
            curve: (np.array([time for time, _ in pieces]), np.array([factors for _, factors in pieces]))
            for curve, pieces in keys.items()
        }

    def frames(self):
        count = max(int(round(self.seconds * self.rate)), 1) + 1
        return self.start + np.linspace(0.0, self.seconds, count)

    def _curve(self, curve, times):
        if curve < self.keyed:
            starts, factors = self.keys[curve]
            piece = np.maximum(np.searchsorted(starts, times, side="right") - 1, 0)
            since = np.where(np.isfinite(starts[piece]), times - starts[piece], 0.0)
            a, b, c, d = factors[piece].T
            return ((a * since + b) * since + c) * since + d
        curve -= self.keyed
        count = self.dense["m_CurveCount"]
        if curve < count:
            table = np.array(self.dense["m_SampleArray"], dtype=np.float64).reshape(-1, count)
            frames = (times - self.dense["m_BeginTime"]) * self.dense["m_SampleRate"]
            return np.interp(frames, np.arange(len(table)), table[:, curve])
        return np.full(len(times), self.constant[curve - count])

    def tracks(self):
        """Every animated property: kind of object, its path, attribute and values by frame."""
        times = self.frames()
        curve = 0
        for binding in self.bindings:
            attribute = binding["attribute"]
            width = WIDTHS[attribute] if binding["typeID"] == TRANSFORM else 1
            values = np.stack([self._curve(curve + part, times) for part in range(width)], axis=1)
            curve += width
            yield binding["typeID"], binding["path"], attribute, values
        assert curve == self.keyed + self.dense["m_CurveCount"] + len(self.constant), self.name


def human_clip(clip, rest_height):
    """One row for each frame: the muscles, the place and the turn of the body, and the yaw in
    degrees and the height of the object that holds the skeleton.

    The game does not move players by their clips. Unity then takes the way of the body and its
    yaw out of the pose, and of its height everything but the beginning."""
    rows = np.zeros((len(clip.frames()), FRAME))
    place = np.zeros((len(rows), 3))
    turn = np.zeros((len(rows), 4))
    turn[:, 3] = 1.0
    rows[:, -1] = rest_height
    for kind, path, attribute, values in clip.tracks():
        if kind == ANIMATOR and FIRST_MUSCLE <= attribute < FIRST_MUSCLE + MUSCLES:
            rows[:, attribute - FIRST_MUSCLE] = values[:, 0]
        elif kind == ANIMATOR and BODY_PLACE <= attribute < BODY_PLACE + 3:
            place[:, attribute - BODY_PLACE] = values[:, 0]
        elif kind == ANIMATOR and BODY_TURN <= attribute < BODY_TURN + 4:
            turn[:, attribute - BODY_TURN] = values[:, 0]
        elif kind == TRANSFORM and path == 0 and attribute == ANGLES:
            rows[:, -2] = values[:, 1]
        elif kind == TRANSFORM and path == 0 and attribute == PLACE:
            rows[:, -1] = values[:, 1]
    # A turn about the upright axis only, and its inverse in front of the turn.
    length = np.maximum(np.hypot(turn[:, 1], turn[:, 3]), 1e-9)
    y, w = -turn[:, 1] / length, turn[:, 3] / length
    qx, qy, qz, qw = turn.T
    level = np.stack([w * qx + y * qz, w * qy + y * qw, w * qz - y * qx, w * qw - y * qy], axis=1)
    rows[:, MUSCLES + 1] = place[0, 1]
    if clip.keeps_place:
        yaw = 2.0 * math.atan2(y[0], w[0])
        sin, cos = math.sin(yaw), math.cos(yaw)
        rows[:, MUSCLES] = cos * place[0, 0] + sin * place[0, 2]
        rows[:, MUSCLES + 2] = cos * place[0, 2] - sin * place[0, 0]
    rows[:, MUSCLES + 3 : MUSCLES + 7] = level
    return rows


def node_clip(clip, nodes):
    """What a clip does with the nodes of a skeleton, in Bevy's axes. `nodes` gives the number
    of a node by the checksum of its path."""
    tracks = []
    for kind, path, attribute, values in clip.tracks():
        if kind != TRANSFORM or path not in nodes:
            continue
        if attribute == PLACE:
            tracks.append((nodes[path], "move", values * [1.0, 1.0, -1.0]))
        elif attribute == STRETCH:
            tracks.append((nodes[path], "stretch", values))
        else:
            turns = values if attribute == TURN else quaternions(values)
            tracks.append((nodes[path], "turn", turns * [-1.0, -1.0, 1.0, 1.0]))
    return tracks


def quaternions(angles):
    """Unity turns about z first, then about x, then about y."""
    half = np.radians(angles) / 2.0
    (sx, sy, sz), (cx, cy, cz) = np.sin(half).T, np.cos(half).T
    return np.stack(
        [
            cy * sx * cz + sy * cx * sz,
            sy * cx * cz - cy * sx * sz,
            cy * cx * sz - sy * sx * cz,
            cy * cx * cz + sy * sx * sz,
        ],
        axis=1,
    )


def read_avatar(tree, nodes):
    """The human bones of an avatar. `nodes` gives the number of a node by the checksum of its
    path."""
    human = data(tree["m_Avatar"]["m_Human"])
    skeleton = data(human["m_Skeleton"])
    pose = data(human["m_SkeletonPose"])["m_X"]
    joints = skeleton["m_Node"]
    numbers = {joint: bone for bone, joint in enumerate(human["m_HumanBoneIndex"]) if joint >= 0}
    vector = lambda value: [value[key] for key in "xyz"]
    quaternion = lambda value: [value[key] for key in "xyzw"]

    def human_parent(joint):
        joint = joints[joint]["m_ParentId"]
        while joint >= 0 and joint not in numbers:
            joint = joints[joint]["m_ParentId"]
        return numbers.get(joint)

    bones = []
    for bone, muscles in sorted(BONE_MUSCLES.items()):
        joint = human["m_HumanBoneIndex"][bone]
        axes = skeleton["m_AxesArray"][joints[joint]["m_AxesId"]]
        bones.append(
            dict(
                bone=bone,
                node=nodes[skeleton["m_ID"][joint]],
                parent=human_parent(joint),
                position=vector(pose[joint]["t"]),
                rotation=quaternion(pose[joint]["q"]),
                muscles=list(muscles),
                least=vector(axes["m_Limit"]["m_Min"]),
                most=vector(axes["m_Limit"]["m_Max"]),
                sign=vector(axes["m_Sgn"]),
                before=quaternion(axes["m_PreQ"]),
                after=quaternion(axes["m_PostQ"]),
                mass=human["m_HumanBoneMass"][bone],
            )
        )
    return dict(
        scale=human["m_Scale"],
        body_place=vector(human["m_RootX"]["t"]),
        body_turn=quaternion(human["m_RootX"]["q"]),
        twist=[human[key] for key in ("m_ArmTwist", "m_ForeArmTwist", "m_UpperLegTwist", "m_LegTwist")],
        bones=bones,
    )
