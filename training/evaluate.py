"""Compare models with bicubic on the validation clips.

    python training/evaluate.py --data DATA --out OUT/eval OUT/last.pt [more.pt]

PSNR and SSIM (higher is better) and flicker: how far the change between two
frames is from the change in the original, in steps of 0..255 (lower is better).
sharp is the edge strength (mean absolute Laplacian of the luma) divided by the
original's: 1.0 is as sharp as the original, below is softer, above is
over-sharpened or noisy.

The inputs are always the bicubic half size, the same for every model: `clean`
as it is, `typical` also H.264 at crf 23 (medium), `bad` at crf 32 (veryfast).
Without H.264, JPEG takes its place.

The source is the folder below DATA/val. --limit takes equally many clips from
every source (a small source leaves its rest to the others), spread over its
sorted list, and the example pictures take turns between the sources. The tables
have a row per source; `all` is the plain mean of those rows, so that a source
with many clips counts no more than another. Flicker leaves out stills. The pictures show the part with the most edges,
enlarged twice.
"""

import argparse
import json
import math
import sys
from pathlib import Path

import numpy as np
import torch
from PIL import Image, ImageDraw
from torch.nn import functional as F

sys.path.append(str(Path(__file__).resolve().parent))
from degrade import FILTERS, HALF, TAPS, convolve, find_h264, h264, jpeg  # noqa: E402
from model import Compact  # noqa: E402
from train import find_items, load_frame, source_of  # noqa: E402

PADDING = 10  # mirrored input pixels around the image, as in the engine

# H.264 crf and preset, and the JPEG quality used instead without H.264.
GRADES = {"clean": None, "typical": (23, "medium", 75), "bad": (32, "veryfast", 50)}
BICUBIC = HALF[list(FILTERS).index("bicubic")]
LUMA = torch.tensor([0.2126, 0.7152, 0.0722]).view(1, 3, 1, 1)
LAPLACIAN = torch.tensor([[0.0, 1, 0], [1, -4, 1], [0, 1, 0]]).view(1, 1, 3, 3)


def eight_bit(x):
    return (x.clamp(0, 1) * 255).round() / 255


def upscale(model, x):
    """(N, 3, H, W) through the model, with the edges the engine would use."""
    pad = max(PADDING, len(model.body) // 2 + 1)
    y = F.pad(x, (pad, pad, pad, pad), mode="reflect")
    y = model(y)
    edge = pad * model.scale
    return y[..., edge:-edge, edge:-edge]


def half_size(hr):
    """(T, 3, H, W) in 0..1 -> bicubic half size, (T, H/2, W/2, 3) uint8."""
    x = hr.cpu()
    kernels = [BICUBIC[None, :], BICUBIC[:, None]]
    x = convolve(x, kernels, TAPS // 2 - 1, [(1, 2), (2, 1)]).clamp(0, 1)
    return (x * 255).round().byte().permute(0, 2, 3, 1).contiguous().numpy()


def make_input(hr, grade, backend):
    """The low-resolution clip of one grade, (T, 3, H/2, W/2) in 0..1."""
    lr = half_size(hr)
    if GRADES[grade] is not None:
        crf, preset, quality = GRADES[grade]
        if backend is None:
            lr = np.stack([jpeg(frame, quality) for frame in lr])
        else:
            lr = h264(backend, lr, crf, preset, (0, 0))
    return torch.from_numpy(lr).permute(0, 3, 1, 2).to(hr.device).float() / 255


def bicubic(x):
    return F.interpolate(x, scale_factor=2, mode="bicubic", align_corners=False)


def psnr(a, b):
    return -10 * math.log10(max(float(((a - b) ** 2).mean()), 1e-10))


def ssim(a, b):
    """The usual 11x11 Gaussian window, mean over the colour channels."""
    r = torch.arange(11.0, device=a.device) - 5
    g = torch.exp(-(r**2) / (2 * 1.5**2))
    g /= g.sum()
    window = torch.outer(g, g).expand(3, 1, 11, 11)

    def mean(x):
        return F.conv2d(x, window, groups=3)

    ma, mb = mean(a), mean(b)
    va, vb = mean(a * a) - ma**2, mean(b * b) - mb**2
    cov = mean(a * b) - ma * mb
    c1, c2 = 0.01**2, 0.03**2
    value = (2 * ma * mb + c1) * (2 * cov + c2)
    return float((value / ((ma**2 + mb**2 + c1) * (va + vb + c2))).mean())


def flicker(out, hr):
    if len(out) < 2:
        return None
    return float((out.diff(dim=0) - hr.diff(dim=0)).abs().mean()) * 255


def edges(x):
    """Absolute Laplacian of the luma of (N, 3, H, W), without the border."""
    luma = (x * LUMA.to(x.device)).sum(1, keepdim=True)
    return F.conv2d(luma, LAPLACIAN.to(x.device)).abs()


def sharpness(out, hr):
    """Edge strength of `out` compared with `hr`; None for a flat original."""
    original = float(edges(hr).mean())
    if original < 1e-3:
        return None
    return float(edges(out).mean()) / original


def load_model(path, device):
    checkpoint = torch.load(path, map_location="cpu", weights_only=True)
    config = checkpoint["config"]
    model = Compact(config["ch"], config["depth"])
    model.load_state_dict(checkpoint["ema"])
    return model.eval().to(device)


def load_clip(paths, frames, size, device):
    """The middle of the first frames, (T, 3, H, W), sides multiples of 4."""
    images = [load_frame(path) for path in paths[:frames]]
    height, width = images[0].shape[:2]
    h, w = min(size, height) // 4 * 4, min(size, width) // 4 * 4
    top, left = (height - h) // 2, (width - w) // 2
    clip = np.stack([image[top : top + h, left : left + w] for image in images])
    return torch.from_numpy(clip).to(device).permute(0, 3, 1, 2).float() / 255


def busiest(image, size):
    """Top and left of the `size` square of (3, H, W) with the most edges."""
    height, width = image.shape[-2:]
    h, w = min(size, height), min(size, width)
    strength = F.pad(edges(image[None]), (1, 1, 1, 1))
    step = 8
    sums = F.avg_pool2d(strength, (h, w), stride=step)[0, 0]
    row, column = divmod(int(sums.argmax()), sums.shape[1])
    return row * step, column * step


def picture(rows, names, path, size=128, zoom=2):
    """One row per example: the same part from every method, enlarged. The part
    is where the last image of the row, the original, has the most edges."""
    size = min(size, max((max(row[-1].shape[-2:]) for row in rows), default=size))
    cell = size * zoom
    sheet = Image.new("RGB", (cell * len(names), 16 + cell * len(rows)), "white")
    draw = ImageDraw.Draw(sheet)
    for column, name in enumerate(names):
        draw.text((column * cell + 4, 2), name, fill="black")
    for row, images in enumerate(rows):
        top, left = busiest(images[-1], size)
        for column, image in enumerate(images):
            part = image[:, top : top + size, left : left + size]
            array = (part * 255).round().byte().permute(1, 2, 0).cpu().numpy()
            crop = Image.fromarray(array)
            crop = crop.resize((crop.width * zoom, crop.height * zoom), Image.NEAREST)
            sheet.paste(crop, (column * cell, 16 + row * cell))
    sheet.save(path, optimize=True)


def mean(values):
    values = [v for v in values if v is not None]
    return sum(values) / len(values) if values else None


def quotas(sizes, limit):
    """Up to `limit` in all, one for each source in turn until it has no more."""
    taken = [0] * len(sizes)
    left = min(limit, sum(sizes))
    while left > 0:
        for i, size in enumerate(sizes):
            if left > 0 and taken[i] < size:
                taken[i] += 1
                left -= 1
    return taken


def spread(values, count):
    """`count` of the values, evenly over the list."""
    return [values[(2 * i + 1) * len(values) // (2 * count)] for i in range(count)]


def choose(items, folder, limit, pictures):
    """The items to score, source by source, and the numbers of those to show."""
    groups = {}
    for paths in items:
        groups.setdefault(source_of(paths, folder), []).append(paths)
    counts = quotas([len(group) for group in groups.values()], limit)
    groups = [spread(group, count) for group, count in zip(groups.values(), counts)]
    shown, start = set(), 0
    for group, count in zip(groups, quotas(counts, pictures)):
        shown.update(spread(range(start, start + len(group)), count))
        start += len(group)
    return [paths for group in groups for paths in group], shown


@torch.no_grad()
def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("models", nargs="*", type=Path, help="last.pt files")
    parser.add_argument("--data", type=Path, required=True, help="folder with val/")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--frames", type=int, default=5)
    parser.add_argument("--size", type=int, default=512, help="largest side used")
    parser.add_argument("--limit", type=int, default=150, help="clips at most")
    parser.add_argument("--pictures", type=int, default=6)
    args = parser.parse_args(argv)

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    backend = find_h264()
    methods = {"bicubic": bicubic}
    for path in args.models:
        name = f"{path.parent.name}/{path.stem}"
        model = load_model(path, device)
        methods[name] = lambda x, model=model: upscale(model, x)

    folder = args.data / "val"
    items, shown = choose(find_items(folder), folder, args.limit, args.pictures)

    args.out.mkdir(parents=True, exist_ok=True)
    report = {}
    if backend is None:
        print("note: no H.264 here, JPEG stands in for it in typical and bad")
    for kind in GRADES:
        scores = {name: [] for name in methods}
        rows = []
        for number, paths in enumerate(items):
            hr = load_clip(paths, args.frames, args.size, device)
            lr = make_input(hr, kind, backend)
            row = [F.interpolate(lr[:1], scale_factor=2, mode="nearest")[0]]
            source = source_of(paths, folder)
            for name, method in methods.items():
                out = eight_bit(torch.cat([method(frame[None]) for frame in lr]))
                scores[name].append(
                    {
                        "source": source,
                        "psnr": mean([psnr(a, b) for a, b in zip(out, hr)]),
                        "ssim": mean([ssim(a[None], b[None]) for a, b in zip(out, hr)]),
                        "flicker": flicker(out, hr),
                        "sharp": sharpness(out, hr),
                    }
                )
                row.append(out[0])
            if number in shown:
                rows.append(row + [hr[0]])
        picture(rows, ["input", *methods, "original"], args.out / f"compare-{kind}.png")

        print(f"\n{kind} input, {len(items)} clips")
        print(f"{'':28}{'source':20}{'PSNR':>8}{'SSIM':>8}{'flicker':>9}{'sharp':>7}")
        report[kind] = {}
        for name, results in scores.items():
            groups = {}
            for result in results:
                groups.setdefault(result["source"], []).append(result)
            keys = ("psnr", "ssim", "flicker", "sharp")
            table = {
                group: {k: mean([r[k] for r in part]) for k in keys}
                for group, part in groups.items()
            }
            table["all"] = {k: mean([row[k] for row in table.values()]) for k in keys}
            report[kind][name] = table
            for group, row in table.items():
                moving = "-" if row["flicker"] is None else f"{row['flicker']:.3f}"
                sharp = "-" if row["sharp"] is None else f"{row['sharp']:.3f}"
                print(f"{name:28}{group:20}{row['psnr']:8.2f}{row['ssim']:8.4f}"
                      f"{moving:>9}{sharp:>7}")

    (args.out / "metrics.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"\npictures and metrics.json are in {args.out}")
    return report


if __name__ == "__main__":
    main()
