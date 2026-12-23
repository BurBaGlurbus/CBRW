"""What Unity's physics moves in a map. Nothing sends where these bodies are, so every computer
moves its own copy: the doors of the two saloons (`source/online/doors.rs`)."""
import numpy as np

from unity_assets import xyz

# Layers whose bodies fall through the ground (6), from the collision matrix in
# `globalgamemanagers`: 0 Default only meets itself, and 6 Ground does not.
NOT_HELD = (0, 6)


def _body_of(scene, gpid):
    return next((scene.tree(pid) for kind, pid in scene.parts_of(gpid) if kind == "Rigidbody"), None)


def doors(scene):
    """Every object that hangs on a hinge: its number, the place of the hinge seen from it in
    Unity's axes, and how the hinge pulls it back."""
    for pid in scene.all("HingeJoint"):
        joint = scene.tree(pid)
        gpid = joint["m_GameObject"]["m_PathID"]
        body, spring, limits = _body_of(scene, gpid), joint["m_Spring"], joint["m_Limits"]
        axes = scene.rotation(gpid)
        assert np.allclose(axes @ xyz(joint["m_Axis"]), [0.0, 1.0, 0.0], atol=1e-4), "it stands upright"
        assert joint["m_UseSpring"] and joint["m_UseLimits"] and not joint["m_UseMotor"]
        assert spring["targetPosition"] == 0.0 and limits["min"] == -limits["max"]
        assert not body["m_IsKinematic"] and not body["m_UseGravity"] and body["m_Drag"] == 0.0
        scale = np.linalg.norm(scene.world(gpid)[0][:3, :3], axis=0)
        yield gpid, xyz(joint["m_Anchor"]) * scale, {
            "mass": body["m_Mass"],
            "drag": body["m_AngularDrag"],
            "spring": spring["spring"],
            "damper": spring["damper"],
            "limit": limits["max"],
            "bounce": limits["bounciness"],
            "slowest_bounce": limits["bounceMinVelocity"],
        }


def lost(scene):
    """Bodies that the ground does not hold: the two balls of Sussy Sandcastle fall through it
    in the first seconds of the scene, before the round begins."""
    for pid in scene.all("Rigidbody"):
        body = scene.tree(pid)
        gpid = body["m_GameObject"]["m_PathID"]
        falls = body["m_UseGravity"] and not body["m_IsKinematic"]
        if falls and scene.tree(gpid)["m_Layer"] in NOT_HELD:
            yield gpid
