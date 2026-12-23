"""Make the low-resolution input from high-resolution clips.

Moderate on purpose: video is mostly only compressed and a bit soft. All settings
are the same for the frames of a clip, only the noise changes from frame to frame.
"""

import io
import math
import shutil
import subprocess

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


def per_sample_filter(x, kernels, pad, stride):
    """Convolve every channel of sample i with kernels[i]. x is (B, T, C, H, W)."""
    b, t, c, h, w = x.shape
    flat = x.reshape(b * t * c, 1, h, w)
    flat = F.pad(flat, (pad, pad, pad, pad), mode="reflect")
    flat = flat.reshape(1, b * t * c, h + 2 * pad, w + 2 * pad)
    weight = kernels.repeat_interleave(t * c, 0).unsqueeze(1)
    out = F.conv2d(flat, weight, stride=stride, groups=b * t * c)
    return out.reshape(b, t, c, out.shape[-2], out.shape[-1])


def blur_kernels(sigma, angle):
    """5x5 Gaussians, sigma (B, 2). Sigma near zero gives the identity."""
    r = torch.arange(-2.0, 3.0)
    y, x = torch.meshgrid(r, r, indexing="ij")
    cos, sin = angle.cos()[:, None, None], angle.sin()[:, None, None]
    u, v = cos * x + sin * y, cos * y - sin * x
    s = sigma.clamp_min(0.05)[:, :, None, None]
    k = torch.exp(-0.5 * ((u / s[:, 0]) ** 2 + (v / s[:, 1]) ** 2))
    return k / k.sum((1, 2), keepdim=True)


def find_ffmpeg():
    """The ffmpeg program if it can encode H.264 with x264, else None."""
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


def h264(ffmpeg, clips, crf, preset, shift):
    """(N, T, H, W, 3) uint8 clips through x264.

    Starting ffmpeg is slow, so the clips are tiled into one video. `shift` moves
    the macroblock grid, as a crop of a real video does.
    """
    n, t, h, w, _ = clips.shape
    columns = math.ceil(math.sqrt(n))
    rows = math.ceil(n / columns)
    sheet = np.zeros((t, rows * h, columns * w, 3), np.uint8)
    for i in range(n):
        y, x = divmod(i, columns)
        sheet[:, y * h : (y + 1) * h, x * w : (x + 1) * w] = clips[i]
    top, left = shift
    # yuv420p needs even sizes.
    bottom = 16 - top + rows * h % 2
    right = 16 - left + columns * w % 2
    sheet = np.pad(sheet, ((0, 0), (top, bottom), (left, right), (0, 0)), "reflect")
    height, width = sheet.shape[1:3]

    base = [ffmpeg, "-v", "error", "-nostdin"]
    encode = base + ["-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{width}x{height}"]
    encode += ["-r", "25", "-i", "pipe:0"]
    # swscale's fast default path darkens every channel by about 1/255, which the
    # network would learn to undo.
    exact = "scale=flags=accurate_rnd+full_chroma_int+bitexact,format="
    encode += ["-vf", exact + "yuv420p", "-c:v", "libx264", "-preset", preset]
    # One thread: the same input must always give the same bytes.
    encode += ["-crf", str(crf), "-threads", "1"]
    encode += ["-f", "h264", "pipe:1"]
    decode = base + ["-f", "h264", "-i", "pipe:0"]
    decode += ["-vf", exact + "rgb24", "-f", "rawvideo", "pipe:1"]
    stream = subprocess.run(encode, input=sheet.tobytes(), capture_output=True, check=True)
    raw = subprocess.run(decode, input=stream.stdout, capture_output=True, check=True)
    out = np.frombuffer(raw.stdout, np.uint8).reshape(t, height, width, 3)
    out = out[:, top : top + rows * h, left : left + columns * w]
    result = np.empty_like(clips)
    for i in range(n):
        y, x = divmod(i, columns)
        result[i] = out[:, y * h : (y + 1) * h, x * w : (x + 1) * w]
    return result


def degrade(hr, generator, clean_share=0.15, ffmpeg=None):
    """(B, T, 3, H, W) in 0..1 -> the same clips at half size.

    Every random choice comes from `generator` (on the CPU), so a run can be
    repeated. Without `ffmpeg` JPEG takes the place of H.264.
    """
    b, t = hr.shape[:2]
    device = hr.device

    def rand(*shape):
        return torch.rand(*shape, generator=generator)

    def pick(low, high):
        return int(torch.randint(low, high + 1, (1,), generator=generator))

    # Clean samples are only downscaled, so that good sources are not smoothed.
    clean = rand(b) < clean_share

    sigma = 0.2 + rand(b, 2) * 1.0
    sigma[rand(b) < 0.6, 1] = -1  # mostly round blur
    sigma[:, 1] = torch.where(sigma[:, 1] < 0, sigma[:, 0], sigma[:, 1])
    sharp = clean | (rand(b) < 0.5)
    sigma[sharp] = 0
    kernels = blur_kernels(sigma, rand(b) * math.pi).to(device)
    lr = per_sample_filter(hr, kernels, 2, 1)

    choice = torch.randint(0, len(FILTERS), (b,), generator=generator)
    row = half_kernels()[choice]
    kernels = (row[:, :, None] * row[:, None, :]).to(device)
    lr = per_sample_filter(lr, kernels, TAPS // 2 - 1, 2).clamp(0, 1)

    amount = rand(b) * (5 / 255)
    amount[clean | (rand(b) < 0.6)] = 0
    grey = rand(b) < 0.5
    noise = torch.randn(lr.shape, generator=generator)
    noise = torch.where(grey[:, None, None, None, None], noise[:, :, :1], noise)
    lr = lr + noise.to(device) * amount.to(device)[:, None, None, None, None]
    lr = (lr.clamp(0, 1) * 255).round()

    codec = rand(b)
    quality = torch.randint(40, 96, (b,), generator=generator)
    crf, preset = pick(18, 34), ("veryfast", "medium")[pick(0, 1)]
    shift = (pick(0, 15), pick(0, 15))
    use_h264 = ~clean & (codec < 0.55)
    use_jpeg = ~clean & (codec >= 0.55) & (codec < 0.75)
    if ffmpeg is None:
        use_jpeg, use_h264 = use_jpeg | use_h264, torch.zeros(b, dtype=torch.bool)

    chosen = (use_h264 | use_jpeg).nonzero().flatten().tolist()
    if chosen:
        frames = lr[chosen].permute(0, 1, 3, 4, 2).byte().cpu().numpy().copy()
        video = []
        for place, i in enumerate(chosen):
            if use_h264[i]:
                video.append(place)
            else:
                for f in range(t):
                    frames[place, f] = jpeg(frames[place, f], int(quality[i]))
        if video:
            frames[video] = h264(ffmpeg, frames[video], crf, preset, shift)
        back = torch.from_numpy(frames).permute(0, 1, 4, 2, 3)
        lr[chosen] = back.to(device).float()
    return lr / 255
