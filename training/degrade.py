"""Make the low-resolution input from high-resolution clips.

Moderate on purpose: video is mostly only compressed and a bit soft. All settings
are the same for the frames of a clip, only the noise changes from frame to frame.

All of it runs on the CPU, one clip at a time, so DataLoader workers can do it
ahead of the training step.
"""

import io
import math
import shutil
import subprocess
from fractions import Fraction
from functools import lru_cache

import numpy as np
import torch
from PIL import Image
from torch.nn import functional as F

# Downscale filters to exactly half size: (function of the distance in output
# pixels, its radius).
TAPS = 12


def sinc(x):
    return np.sinc(x)


def cubic(d):
    d = np.abs(d)
    near = (1.5 * d - 2.5) * d * d + 1
    far = ((-0.5 * d + 2.5) * d - 4) * d + 2
    return np.where(d < 1, near, np.where(d < 2, far, 0))


FILTERS = {
    "area": lambda d: (np.abs(d) < 0.5).astype(float),
    "bilinear": lambda d: np.maximum(1 - np.abs(d), 0),
    "bicubic": cubic,
    "lanczos": lambda d: np.where(np.abs(d) < 3, sinc(d) * sinc(d / 3), 0),
}


def half_kernels():
    """One row of TAPS weights per filter."""
    # Distance of each input pixel from the centre of the output pixel.
    d = (np.arange(TAPS) - (TAPS - 1) / 2) / 2
    rows = np.stack([f(d) for f in FILTERS.values()])
    return torch.from_numpy(rows / rows.sum(1, keepdims=True)).float()


HALF = half_kernels()


def convolve(x, kernels, pad, stride):
    """Every plane of (T, C, H, W), with mirrored edges, through 2D kernels in turn."""
    t, c, h, w = x.shape
    # The planes as channels of one image, convolved depthwise: several times
    # faster on one thread than as a batch of one-channel images.
    planes = t * c
    out = F.pad(x.reshape(1, planes, h, w), (pad, pad, pad, pad), mode="reflect")
    for kernel, step in zip(kernels, stride):
        weight = kernel.expand(planes, 1, *kernel.shape)
        out = F.conv2d(out, weight, stride=step, groups=planes)
    return out.reshape(t, c, out.shape[-2], out.shape[-1])


def blur_kernel(sigma, angle):
    """A 5x5 Gaussian with two sigmas along turned axes."""
    r = torch.arange(-2.0, 3.0)
    y, x = torch.meshgrid(r, r, indexing="ij")
    cos, sin = math.cos(angle), math.sin(angle)
    u, v = cos * x + sin * y, cos * y - sin * x
    k = torch.exp(-0.5 * ((u / sigma[0]) ** 2 + (v / sigma[1]) ** 2))
    return k / k.sum()


@lru_cache(maxsize=None)
def find_h264():
    """"pyav" (in this process), else the ffmpeg program, else None."""
    try:
        import av

        av.CodecContext.create("libx264", "w")
        return "pyav"
    except Exception:  # not installed, or built without x264
        pass
    path = shutil.which("ffmpeg")
    if path is None:
        return None
    found = subprocess.run([path, "-hide_banner", "-encoders"], capture_output=True)
    return path if b"libx264" in found.stdout else None


def jpeg(frame, quality):
    """One (H, W, 3) uint8 frame through JPEG with 4:2:0 colour, like video."""
    buffer = io.BytesIO()
    Image.fromarray(frame).save(buffer, "JPEG", quality=quality, subsampling=2)
    return np.array(Image.open(buffer).convert("RGB"))


# Limited-range BT.709, as HD video uses. Done here, not by swscale, whose fast
# path darkens every channel by about 1/255, which the network would learn to undo.
KR, KB = 0.2126, 0.0722
TO_YUV = np.array(
    [
        [KR, 1 - KR - KB, KB],
        [-KR / (2 - 2 * KB), -(1 - KR - KB) / (2 - 2 * KB), 0.5],
        [0.5, -(1 - KR - KB) / (2 - 2 * KR), -KB / (2 - 2 * KR)],
    ],
    np.float32,
) * np.array([[219], [224], [224]], np.float32) / 255
TO_RGB = np.linalg.inv(TO_YUV).astype(np.float32)
OFFSET = np.array([16, 128, 128], np.float32)


def to_byte(x):
    return np.clip(x + 0.5, 0, 255).astype(np.uint8)


def rgb_to_yuv420(clip):
    """(T, H, W, 3) with even sides -> planes Y (T, H, W) and UV (T, 2, H/2, W/2)."""
    t, h, w, _ = clip.shape
    # As one long list of pixels, the product is much faster.
    yuv = (clip.reshape(-1, 3).astype(np.float32) @ TO_YUV.T).reshape(clip.shape)
    yuv += OFFSET
    c = yuv[..., 1:]
    # The 2x2 average: adding four slices is far faster than a mean over two axes.
    uv = c[:, ::2, ::2] + c[:, ::2, 1::2]
    uv += c[:, 1::2, ::2]
    uv += c[:, 1::2, 1::2]
    uv *= 0.25
    return to_byte(yuv[..., 0]), to_byte(uv.transpose(0, 3, 1, 2))


def yuv420_to_rgb(y, uv):
    # Bilinear around the same centres as the 2x2 average, so colour does not move.
    full = F.interpolate(torch.from_numpy(uv.astype(np.float32)), scale_factor=2,
                         mode="bilinear", align_corners=False).numpy()
    yuv = np.stack([y.astype(np.float32), full[:, 0], full[:, 1]], -1)
    yuv -= OFFSET
    return to_byte((yuv.reshape(-1, 3) @ TO_RGB.T).reshape(yuv.shape))


def x264_pyav(frames, width, height, crf, preset):
    """I420 frames, each (height * 3 / 2, width), encoded and decoded in process."""
    import av

    encoder = av.CodecContext.create("libx264", "w")
    encoder.width, encoder.height, encoder.pix_fmt = width, height, "yuv420p"
    encoder.time_base = Fraction(1, 25)
    # One thread: the same input must always give the same bytes.
    encoder.thread_count = 1
    encoder.options = {"crf": str(crf), "preset": preset, "threads": "1"}
    packets = []
    for i, data in enumerate(frames):
        frame = av.VideoFrame.from_ndarray(data, format="yuv420p")
        frame.pts = i
        packets += encoder.encode(frame)
    packets += encoder.encode(None)
    decoder = av.CodecContext.create("h264", "r")
    decoder.thread_count = 1
    decoded = []
    for packet in packets + [None]:
        decoded += decoder.decode(packet)
    return np.stack([frame.to_ndarray() for frame in decoded])


def x264_process(ffmpeg, frames, width, height, crf, preset):
    """The same through two ffmpeg processes: much slower, for without PyAV."""
    base = [ffmpeg, "-v", "error", "-nostdin"]
    raw = ["-f", "rawvideo", "-pix_fmt", "yuv420p"]
    encode = base + raw + ["-s", f"{width}x{height}", "-r", "25", "-i", "pipe:0"]
    encode += ["-c:v", "libx264", "-preset", preset, "-crf", str(crf)]
    encode += ["-threads", "1", "-f", "h264", "pipe:1"]
    decode = base + ["-threads", "1", "-f", "h264", "-i", "pipe:0"] + raw + ["pipe:1"]
    # A session of their own: Ctrl+C must not break a clip before the save.
    quiet = {"capture_output": True, "check": True, "start_new_session": True}
    stream = subprocess.run(encode, input=frames.tobytes(), **quiet)
    out = subprocess.run(decode, input=stream.stdout, **quiet)
    return np.frombuffer(out.stdout, np.uint8).reshape(frames.shape)


def h264(backend, clip, crf, preset, shift, code=None):
    """One (T, H, W, 3) uint8 clip through x264, alone, so that no other clip's
    colour can bleed into it. `shift` moves the macroblock grid, as a crop of a
    real video does. `code` takes the place of x264 (frames, width, height), for
    other codecs."""
    t, h, w, _ = clip.shape
    top, left = shift
    # yuv420p needs even sizes.
    pad = ((0, 0), (top, 16 - top + h % 2), (left, 16 - left + w % 2), (0, 0))
    padded = np.pad(clip, pad, "reflect")
    height, width = padded.shape[1:3]
    y, uv = rgb_to_yuv420(padded)
    frames = np.concatenate([y.reshape(t, -1), uv.reshape(t, -1)], 1)
    frames = frames.reshape(t, height * 3 // 2, width)
    if code is not None:
        out = code(frames, width, height)
    elif backend == "pyav":
        out = x264_pyav(frames, width, height, crf, preset)
    else:
        out = x264_process(backend, frames, width, height, crf, preset)
    out = out.reshape(t, -1)
    y = out[:, : height * width].reshape(t, height, width)
    uv = out[:, height * width :].reshape(t, 2, height // 2, width // 2)
    return yuv420_to_rgb(y, uv)[:, top : top + h, left : left + w]


# Of the damaged samples: the share through H.264, then up to which share the
# rest goes through JPEG, and the range of crf.
DAMAGE = {"normal": (0.55, 0.75, (18, 35)), "strong": (0.75, 0.95, (20, 37))}


def degrade_clip(rng, hr, clean_share=0.15, backend=None, damage="normal"):
    """(T, 3, H, W) in 0..1 -> (T, H/2, W/2, 3) uint8.

    Every random choice comes from `rng` (a numpy Generator), so a sample can be
    made again. Without an H.264 `backend` JPEG takes its place.
    """
    # Draw everything first: what follows must not change what is drawn.
    # Clean samples are only downscaled, so that good sources are not smoothed.
    clean = rng.random() < clean_share
    sigma = 0.2 + rng.random(2)
    if rng.random() < 0.6:  # mostly round blur
        sigma[1] = sigma[0]
    sharp = rng.random() < 0.5
    angle = rng.random() * math.pi
    row = HALF[int(rng.integers(len(FILTERS)))]
    amount = rng.random() * (5 / 255)
    if rng.random() < 0.6 or clean:
        amount = 0
    grey = rng.random() < 0.5
    codec = rng.random()
    quality = int(rng.integers(40, 96))
    h264_below, jpeg_below, crfs = DAMAGE[damage]
    crf = int(rng.integers(*crfs))
    preset = ("veryfast", "medium")[int(rng.integers(2))]
    shift = (int(rng.integers(16)), int(rng.integers(16)))

    lr = hr
    if not (clean or sharp):
        lr = convolve(lr, [blur_kernel(sigma, angle)], 2, [1])
    # Low-resolution pixel i sits at input coordinate 2i + 0.5.
    # Along the rows, then the columns: several times faster than a square kernel.
    lr = convolve(lr, [row[None, :], row[:, None]], TAPS // 2 - 1, [(1, 2), (2, 1)]).clamp(0, 1)
    if amount:
        shape = (lr.shape[0], 1 if grey else 3, *lr.shape[2:])
        noise = torch.from_numpy(rng.standard_normal(shape, np.float32))
        lr = lr + noise * amount
    lr = (lr.clamp(0, 1) * 255).round().byte().permute(0, 2, 3, 1).contiguous().numpy()

    if clean or codec >= jpeg_below:
        return lr
    if codec < h264_below and backend is not None:
        return h264(backend, lr, crf, preset, shift)
    return np.stack([jpeg(frame, quality) for frame in lr])


def degrade(hr, generator, clean_share=0.15, backend=None):
    """(B, T, 3, H, W) in 0..1 -> the same clips at half size, for evaluation."""
    seeds = torch.randint(2**62, (len(hr),), generator=generator).tolist()
    lr = [
        degrade_clip(np.random.default_rng(seed), clip, clean_share, backend)
        for seed, clip in zip(seeds, hr.cpu())
    ]
    lr = torch.from_numpy(np.stack(lr)).permute(0, 1, 4, 2, 3)
    return lr.to(hr.device).float() / 255
