"""Reads the game's films: `VideoClip`s, which are H.264 in MP4 files inside the `.resource` files.

Windows decodes them with its own Media Foundation, as it does for the original. Where that is
missing, the program `ffmpeg` can do it. The colours follow Unity's shader "Hidden/VideoDecode"."""
import ctypes
import subprocess
import tempfile
import uuid
from concurrent.futures import ThreadPoolExecutor
from ctypes import POINTER, byref, c_int, c_int64, c_uint, c_void_p
from pathlib import Path

import numpy as np

# `mfapi.h` and `mfreadwrite.h`
MF_VERSION = 0x00020070
FIRST_VIDEO, ALL_STREAMS = 0xFFFFFFFC, 0xFFFFFFFE
END_OF_STREAM = 0x2
MAJOR_TYPE = "48eba18e-f8c9-4687-bf11-0a74c9f96a8f"
SUBTYPE = "f7e34c9a-42e8-4714-b74b-cb29d72c35e5"
VIDEO = "73646976-0000-0010-8000-00aa00389b71"
NV12 = "3231564e-0000-0010-8000-00aa00389b71"

# Places in the tables of functions of `IUnknown`, `IMFSourceReader`, `IMFAttributes`,
# `IMFSample` and `IMFMediaBuffer`.
RELEASE = 2
SELECT_STREAM, SET_TYPE, READ_SAMPLE = 4, 7, 9
SET_GUID = 24
TO_BUFFER = 41
LOCK, UNLOCK = 3, 4

# H.264 keeps pictures in blocks of so many pixels.
BLOCK = 16


class Guid(ctypes.Structure):
    _fields_ = [("bytes", ctypes.c_ubyte * 16)]

    def __init__(self, text):
        super().__init__((ctypes.c_ubyte * 16)(*uuid.UUID(text).bytes_le))


def check(result):
    if result < 0:
        raise OSError(f"Media Foundation says {result & 0xFFFFFFFF:08x}")


def function(thing, place, result, *types):
    """The function at this place in the table of a COM object."""
    table = ctypes.cast(thing, POINTER(POINTER(c_void_p))).contents
    kind = ctypes.WINFUNCTYPE(result, c_void_p, *types)
    return lambda *values: kind(table[place])(thing, *values)


def call(thing, place, types, *values):
    check(function(thing, place, c_int, *types)(*values))


def release(*things):
    for thing in things:
        if thing:
            function(thing, RELEASE, c_uint)()


def planes(picture, columns, rows):
    """The brightness of all pixels, and the two colours of all blocks of 2x2 pixels."""
    lines = np.frombuffer(picture, dtype=np.uint8).reshape(rows * 3 // 2, columns)
    return lines[:rows], lines[rows:].reshape(rows // 2, columns // 2, 2)


def read_with_windows(film: bytes, width, height):
    """The planes of every picture of a film."""
    columns, rows = (-(-size // BLOCK) * BLOCK for size in (width, height))
    platform, reading, shell = map(ctypes.WinDLL, ("mfplat", "mfreadwrite", "shlwapi"))
    ctypes.WinDLL("ole32").CoInitializeEx(None, 0)
    check(platform.MFStartup(MF_VERSION, 0))
    shell.SHCreateMemStream.restype = c_void_p
    memory = c_void_p(shell.SHCreateMemStream(film, len(film)))
    stream, reader, kind = c_void_p(), c_void_p(), c_void_p()
    try:
        check(platform.MFCreateMFByteStreamOnStream(memory, byref(stream)))
        check(reading.MFCreateSourceReaderFromByteStream(stream, None, byref(reader)))
        # The sound of a film has a clip of its own.
        call(reader, SELECT_STREAM, [c_uint, c_int], ALL_STREAMS, 0)
        call(reader, SELECT_STREAM, [c_uint, c_int], FIRST_VIDEO, 1)
        check(platform.MFCreateMediaType(byref(kind)))
        for key, value in [(MAJOR_TYPE, VIDEO), (SUBTYPE, NV12)]:
            call(kind, SET_GUID, [c_void_p, c_void_p], byref(Guid(key)), byref(Guid(value)))
        call(reader, SET_TYPE, [c_uint, c_void_p, c_void_p], FIRST_VIDEO, None, kind)
        flags, time = c_uint(), c_int64()
        while not flags.value & END_OF_STREAM:
            sample = c_void_p()
            types = [c_uint, c_uint, c_void_p, c_void_p, c_void_p, c_void_p]
            places = None, byref(flags), byref(time), byref(sample)
            call(reader, READ_SAMPLE, types, FIRST_VIDEO, 0, *places)
            if sample:
                yield planes(bytes_of(sample), columns, rows)
                release(sample)
    finally:
        release(kind, reader, stream, memory)
        platform.MFShutdown()


def bytes_of(sample):
    buffer, start, length = c_void_p(), c_void_p(), c_uint()
    call(sample, TO_BUFFER, [c_void_p], byref(buffer))
    call(buffer, LOCK, [c_void_p, c_void_p, c_void_p], byref(start), None, byref(length))
    picture = ctypes.string_at(start, length.value)
    call(buffer, UNLOCK, [])
    release(buffer)
    return picture


def read_with_ffmpeg(film: bytes, width, height):
    """The same with a program that has to be installed."""
    with tempfile.TemporaryDirectory() as folder:
        file = Path(folder) / "film.mp4"
        file.write_bytes(film)
        command = ["ffmpeg", "-v", "error", "-i", str(file), "-f", "rawvideo", "-pix_fmt", "nv12", "-"]
        reading = subprocess.run(command, stdout=subprocess.PIPE)
    if reading.returncode:
        raise OSError("ffmpeg cannot read the film")
    size = width * height * 3 // 2
    for start in range(0, len(reading.stdout), size):
        yield planes(reading.stdout[start : start + size], width, height)


def read_planes(film: bytes, width, height):
    try:
        ctypes.WinDLL("mfreadwrite")
    except (AttributeError, OSError):
        return read_with_ffmpeg(film, width, height)
    return read_with_windows(film, width, height)


def between_blocks(colors, axis):
    """One colour for every pixel along an axis, as a graphics card reads between the blocks."""
    count = colors.shape[axis]
    pixels = np.arange(2 * count)
    nearest = pixels // 2
    other = np.clip(nearest + np.where(pixels % 2, 1, -1), 0, count - 1)
    return 0.75 * colors.take(nearest, axis) + 0.25 * colors.take(other, axis)


def halved(light):
    """The mean of every four pixels: what a graphics card reads for a texture of half the size."""
    rows, columns = light.shape
    return light.reshape(rows // 2, 2, columns // 2, 2).mean((1, 3))


def mean_of_blocks(colors, axis):
    """What the two pixels of a block have on the average after `between_blocks`."""
    blocks = np.arange(colors.shape[axis])
    before, after = np.maximum(blocks - 1, 0), np.minimum(blocks + 1, blocks[-1])
    return 0.75 * colors + 0.125 * (colors.take(before, axis) + colors.take(after, axis))


def in_bytes(values):
    return np.clip(np.rint(values), 0, 255).astype(np.uint8)


def read_film(source: Path, clip: dict, is_half=False, finish=lambda picture: picture):
    """Every picture of a film as red, green, blue and opacity, with the first line on top, for a
    texture that is as large as the film or half as wide and high, or whatever `finish` makes out
    of it. Several threads do that at once. Raises an `OSError` if nothing on this computer can
    decode the film."""
    place = clip["m_ExternalResources"]
    with open(source / Path(place["m_Source"]).name, "rb") as file:
        file.seek(place["m_Offset"])
        film = file.read(place["m_Size"])
    width, height = clip["Width"], clip["Height"]
    has_opacity = clip["m_HasSplitAlpha"]

    def paint(planes):
        bright, colors = planes
        # The numbers are those of BT.601 in 64ths. Black is written as 16 and grey as 128.
        light = 74.0 * (bright[:height].astype(np.float32) - 16.0)
        colors = colors[: height // 2, : width // 2].astype(np.float32) - 128.0
        spread = mean_of_blocks if is_half else between_blocks
        blue, red = np.moveaxis(spread(spread(colors, 0), 1), 2, 0)
        # The opacity stands at the right side of the colours.
        light, opacity = light[:, :width], light[:, width : 2 * width]
        if not has_opacity:
            opacity = np.full_like(light, 64.0 * 255.0)
        if is_half:
            light, opacity = halved(light), halved(opacity)
        green = light - 25.0 * blue - 52.0 * red
        picture = [light + 102.0 * red, green, light + 127.0 * blue, opacity]
        return finish(in_bytes(np.stack(picture, axis=2) / 64.0))

    with ThreadPoolExecutor() as threads:
        yield from threads.map(paint, read_planes(film, (1 + has_opacity) * width, height))


def as_shown(picture):
    """What a `VideoPlayer` leaves in the texture that shows its film, if that is as large as the
    film: it clears the texture and lays the picture over it (shader "Hidden/VideoComposite",
    `VideoPlayer::Render` of Unity 2022), so the opacity counts for itself as well."""
    values = picture.astype(np.float32)
    return in_bytes(values * values[..., 3:] / 255.0)
