"""The damage that the specialised members of the Orca SR family learn to undo.

`anime`: line art and flat colours after strong compression: chroma that bled
and moved (4:2:0, old masters), banding, ringing along lines, and H.264, H.265,
VP9 or MPEG-2. `real`: footage: noise, grain and compression.

Apart from degrade.py so that the inputs of the general ("core") model stay as
they were.
"""

import math
from fractions import Fraction
from functools import lru_cache
import subprocess

import numpy as np
import torch
from torch.nn import functional as F

from degrade import FILTERS, HALF, TAPS, TO_YUV, blur_kernel, convolve, h264, jpeg

PROFILES = ("anime", "real")

# Encoder, decoder and the raw stream format of ffmpeg.
CODECS = {
    "h264": ("libx264", "h264", "h264"),
    "hevc": ("libx265", "hevc", "hevc"),
    "vp9": ("libvpx-vp9", "vp9", "ivf"),
    "mpeg2": ("mpeg2video", "mpeg2video", "mpeg2video"),
}

# Per profile: codec -> (share of the compressed samples, quality range). The
# number is crf, for mpeg2 the quantiser.
MIX = {
    "anime": {"h264": (0.4, (23, 41)), "hevc": (0.25, (25, 43)),
              "vp9": (0.2, (35, 59)), "mpeg2": (0.15, (4, 21))},
    "real": {"h264": (0.55, (18, 37)), "hevc": (0.2, (22, 39)),
             "vp9": (0.15, (30, 53)), "mpeg2": (0.1, (3, 13))},
}


@lru_cache(maxsize=None)
def usable(backend, codec):
    encoder = CODECS[codec][0]
    if backend == "pyav":
        import av

        try:
            av.CodecContext.create(encoder, "w")
            return True
        except Exception:  # built without it
            return False
    found = subprocess.run([backend, "-hide_banner", "-encoders"], capture_output=True)
    return encoder.encode() in found.stdout


def settings(codec, quality, preset):
    """Encoder options. One thread everywhere: the same input, the same bytes."""
    if codec == "h264":
        return {"crf": str(quality), "preset": preset, "threads": "1"}
    if codec == "hevc":
        return {"crf": str(quality), "preset": preset,
                "x265-params": "pools=none:frame-threads=1:log-level=none"}
    if codec == "vp9":
        return {"crf": str(quality), "b": "0", "deadline": "good", "cpu-used": "4",
                "row-mt": "0", "threads": "1"}
    return {"qmin": str(quality), "qmax": str(quality), "threads": "1"}


def code_pyav(codec, quality, preset, frames, width, height):
    import av

    name, decoder_name, _ = CODECS[codec]
    encoder = av.CodecContext.create(name, "w")
    encoder.width, encoder.height, encoder.pix_fmt = width, height, "yuv420p"
    encoder.time_base = Fraction(1, 25)
    encoder.framerate = Fraction(25, 1)
    encoder.thread_count = 1
    if codec == "vp9":
        encoder.bit_rate = 0  # constant quality
    encoder.options = settings(codec, quality, preset)
    packets = []
    for i, data in enumerate(frames):
        frame = av.VideoFrame.from_ndarray(data, format="yuv420p")
        frame.pts = i
        packets += encoder.encode(frame)
    packets += encoder.encode(None)
    decoder = av.CodecContext.create(decoder_name, "r")
    decoder.thread_count = 1
    decoded = []
    for packet in packets + [None]:
        decoded += decoder.decode(packet)
    return np.stack([frame.to_ndarray(format="yuv420p") for frame in decoded])


def code_process(ffmpeg, codec, quality, preset, frames, width, height):
    name, _, container = CODECS[codec]
    base = [ffmpeg, "-v", "error", "-nostdin"]
    raw = ["-f", "rawvideo", "-pix_fmt", "yuv420p"]
    encode = base + raw + ["-s", f"{width}x{height}", "-r", "25", "-i", "pipe:0", "-c:v", name]
    for key, value in settings(codec, quality, preset).items():
        encode += [f"-{key}:v" if key == "b" else f"-{key}", value]
    encode += ["-f", container, "pipe:1"]
    decode = base + ["-threads", "1", "-f", container, "-i", "pipe:0"] + raw + ["pipe:1"]
    quiet = {"capture_output": True, "check": True, "start_new_session": True}
    stream = subprocess.run(encode, input=frames.tobytes(), **quiet)
    out = subprocess.run(decode, input=stream.stdout, **quiet)
    return np.frombuffer(out.stdout, np.uint8).reshape(frames.shape)


def compress(backend, clip, codec, quality, preset="veryfast", shift=(0, 0)):
    """(T, H, W, 3) uint8 through a codec in 4:2:0. H.264 stands in for a codec
    that is missing here, JPEG if there is no H.264 either."""
    if backend is None:
        return np.stack([jpeg(frame, 60) for frame in clip])
    if not usable(backend, codec):
        codec, quality = "h264", 30
    run = code_pyav if backend == "pyav" else code_process
    # x265 needs at least one whole 64 pixel block and may crash on less.
    h, w = clip.shape[1:3]
    low, right = max(48 - h, 0), max(48 - w, 0)
    if low or right:
        clip = np.pad(clip, ((0, 0), (0, low), (0, right), (0, 0)), "symmetric")

    def code(frames, width, height):
        args = (frames, width, height)
        if backend == "pyav":
            return run(codec, quality, preset, *args)
        return run(backend, codec, quality, preset, *args)

    return h264(backend, clip, 0, preset, shift, code)[:, :h, :w]


def sinc_kernel(cutoff):
    """A windowed low-pass whose negative lobes leave ringing beside edges."""
    n = np.arange(-4, 5)
    row = cutoff * np.sinc(cutoff * n) * np.hamming(len(n))
    return torch.from_numpy(row / row.sum()).float()


def bleed(lr, spread, move):
    """(T, H, W, 3) uint8 with coarser and shifted colour, the luma untouched."""
    to_yuv = torch.from_numpy(TO_YUV.copy())
    x = torch.from_numpy(lr).float()
    yuv = x @ to_yuv.T
    luma, colour = yuv[..., :1], yuv[..., 1:].permute(0, 3, 1, 2)
    size = colour.shape[-2:]
    small = F.avg_pool2d(colour, (1, spread), ceil_mode=True)
    colour = F.interpolate(small, size=size, mode="bilinear", align_corners=False)
    whole = math.floor(move)
    part = move - whole
    colour = (1 - part) * torch.roll(colour, whole, -1) + part * torch.roll(colour, whole + 1, -1)
    yuv = torch.cat([luma, colour.permute(0, 2, 3, 1)], -1)
    out = yuv @ torch.linalg.inv(to_yuv).T
    return (out + 0.5).clamp(0, 255).byte().numpy()


def pick_codec(rng, profile):
    names = list(MIX[profile])
    shares = np.array([MIX[profile][n][0] for n in names])
    name = names[int(rng.choice(len(names), p=shares / shares.sum()))]
    return name, int(rng.integers(*MIX[profile][name][1]))


def degrade_member(rng, hr, profile, clean_share=0.1, backend=None):
    """As degrade.degrade_clip, for one of PROFILES."""
    anime = profile == "anime"
    clean = rng.random() < clean_share
    row = HALF[int(rng.integers(len(FILTERS)))]
    lr = hr
    if not clean and rng.random() < 0.5:
        sigma = 0.2 + rng.random(2) * (0.8 if anime else 1.0)
        lr = convolve(lr, [blur_kernel(sigma, rng.random() * math.pi)], 2, [1])
    lr = convolve(lr, [row[None, :], row[:, None]], TAPS // 2 - 1, [(1, 2), (2, 1)])
    if not clean and anime and rng.random() < 0.35:
        k = sinc_kernel(0.5 + 0.4 * rng.random())
        lr = convolve(lr, [k[None, :], k[:, None]], 4, [1, 1])
    lr = lr.clamp(0, 1)
    if not (clean or anime):
        t, _, h, w = lr.shape
        if rng.random() < 0.5:  # sensor noise, stronger where it is bright
            noise = torch.from_numpy(rng.standard_normal((t, 3, h, w), np.float32))
            if rng.random() < 0.6:
                noise = noise[:, :1]
            if rng.random() < 0.4:
                noise = noise * (lr.mean(1, keepdim=True).sqrt() * 1.4)
            lr = lr + noise * (rng.random() * 8 / 255)
        if rng.random() < 0.2:  # film grain: coarser than a pixel
            grain = torch.from_numpy(rng.standard_normal((t, 1, h // 2, w // 2), np.float32))
            grain = F.interpolate(grain, size=(h, w), mode="bilinear", align_corners=False)
            lr = lr + grain * (rng.random() * 12 / 255)
        lr = lr.clamp(0, 1)
    lr = (lr * 255).round().byte().permute(0, 2, 3, 1).contiguous().numpy()
    if clean:
        return lr
    if anime:
        if rng.random() < 0.25:  # banding
            step = int(rng.integers(3, 8))
            lr = np.minimum((lr.astype(np.int16) + step // 2) // step * step, 255).astype(np.uint8)
        if rng.random() < 0.6:
            lr = bleed(lr, int(rng.integers(1, 4)), float(rng.uniform(-1, 1)))
    preset = ("ultrafast", "veryfast")[int(rng.integers(2))]
    shift = (int(rng.integers(16)), int(rng.integers(16)))
    if anime and rng.random() < 0.2:  # an old MPEG-2 master, compressed again
        lr = compress(backend, lr, "mpeg2", int(rng.integers(3, 10)), preset, shift)
    codec, quality = pick_codec(rng, profile)
    return compress(backend, lr, codec, quality, preset, shift)
