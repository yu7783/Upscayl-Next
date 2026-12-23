"""Train the small x2 video model.

    python training/train.py --data DATA --out OUT --ch 40 --depth 8 --iters 200000

DATA/train/<source>/<clip or image id>/NNNN.png are high-resolution frames.
The same command continues where OUT/last.pt stopped.

Every random choice depends only on --seed and the step number, so a resumed run
does exactly what an uninterrupted run would have done.
"""

import argparse
import copy
import json
import math
import os
import random
import sys
import time
from datetime import datetime, timedelta
from functools import lru_cache
from pathlib import Path

import numpy as np
import torch
from PIL import Image
from torch.nn import functional as F
from torch.utils.data import DataLoader, Dataset

sys.path.append(str(Path(__file__).resolve().parent))
from degrade import degrade, find_ffmpeg  # noqa: E402
from model import Compact, Teacher  # noqa: E402

# A run cannot be continued exactly if one of these changes.
FIXED = ("ch", "depth", "batch", "patch", "frames", "seed", "lr", "clean_share",
         "gradient_weight", "flicker_weight", "teacher_weight", "ema_decay", "warmup")


def find_items(folder):
    """Every clip or image: a folder with PNG frames. Sorted, so that a seed
    means the same on every machine."""
    items = []
    for root, _, files in os.walk(folder):
        frames = sorted(name for name in files if name.lower().endswith(".png"))
        if frames:
            items.append([os.path.join(root, name) for name in frames])
    if not items:
        raise SystemExit(f"no PNG frames under {folder}")
    return sorted(items)


def load_frame(path):
    with Image.open(path) as image:
        return np.array(image.convert("RGB"))


def cut_clip(rng, paths, frames, patch, load):
    """`frames` consecutive crops of one item, (T, H, W, 3)."""
    real = len(paths) >= frames
    first = int(rng.integers(len(paths) - frames + 1)) if real else 0
    if real:
        images = [load(path) for path in paths[first : first + frames]]
    else:
        # A still (or too short a clip): a slow pan over it stands in for motion.
        images = [load(paths[int(rng.integers(len(paths)))])] * frames
    height, width = images[0].shape[:2]
    step = np.zeros(2, int) if real else rng.integers(-4, 5, 2)
    reach = np.abs(step) * (frames - 1)
    short = np.maximum(patch + reach - (height, width), 0)
    if short.any():
        pad = ((0, short[0]), (0, short[1]), (0, 0))
        images = [np.pad(image, pad, "symmetric") for image in images]
        height, width = images[0].shape[:2]
    y = int(rng.integers(height - patch - reach[0] + 1)) + (reach[0] if step[0] < 0 else 0)
    x = int(rng.integers(width - patch - reach[1] + 1)) + (reach[1] if step[1] < 0 else 0)
    crops = []
    for i, image in enumerate(images):
        top, left = y + i * step[0], x + i * step[1]
        crops.append(image[top : top + patch, left : left + patch])
    clip = np.stack(crops)
    # Flips and quarter turns, the same for all frames.
    if rng.integers(2):
        clip = clip[:, :, ::-1]
    if rng.integers(2):
        clip = clip[:, ::-1]
    if rng.integers(2):
        clip = clip.transpose(0, 2, 1, 3)
    return clip


class Clips(Dataset):
    """Sample number n of the whole run. One decoded item gives `crops` of them,
    because decoding costs far more than cropping on a weak CPU."""

    def __init__(self, items, frames, patch, crops, seed):
        self.items, self.frames, self.patch = items, frames, patch
        self.crops, self.seed = crops, seed

    def __getitem__(self, n):
        rng = np.random.default_rng((self.seed, n))
        paths = self.items[int(rng.integers(len(self.items)))]
        load = lru_cache(maxsize=None)(load_frame)  # the crops share frames
        clips = [
            cut_clip(rng, paths, self.frames, self.patch, load)
            for _ in range(self.crops)
        ]
        return torch.from_numpy(np.stack(clips).copy())


def charbonnier(a, b):
    return torch.sqrt((a - b) ** 2 + 1e-6).mean()


def losses(out, target, hr):
    """out, target and hr are (B, T, 3, H, W)."""
    parts = {"pixel": charbonnier(out, target)}
    # Differences of neighbours: keeps edges from getting soft.
    parts["gradient"] = charbonnier(out.diff(dim=-1), target.diff(dim=-1)) + charbonnier(
        out.diff(dim=-2), target.diff(dim=-2)
    )
    # The output should change between frames as much as the real video does.
    if out.shape[1] > 1:
        parts["flicker"] = charbonnier(out.diff(dim=1), hr.diff(dim=1))
    return parts


def load_teacher(path, device):
    from convert_x2plus import load_state

    teacher = Teacher()
    teacher.load_state_dict(load_state(path))
    return teacher.eval().requires_grad_(False).to(device)


def rng_state():
    name, keys, position, has_gauss, gauss = np.random.get_state()
    return {
        "torch": torch.get_rng_state(),
        "cuda": torch.cuda.get_rng_state_all() if torch.cuda.is_available() else [],
        "python": random.getstate(),
        "numpy": (name, keys.tolist(), position, has_gauss, gauss),
    }


def set_rng_state(state):
    torch.set_rng_state(state["torch"])
    if state["cuda"] and torch.cuda.is_available():
        torch.cuda.set_rng_state_all(state["cuda"][: torch.cuda.device_count()])
    random.setstate(state["python"])
    name, keys, position, has_gauss, gauss = state["numpy"]
    np.random.set_state((name, np.array(keys, np.uint32), position, has_gauss, gauss))


def save_atomically(data, path):
    """A disconnect while writing must not destroy the last checkpoint."""
    temporary = path.with_name(path.name + ".tmp")
    torch.save(data, temporary)
    os.replace(temporary, path)


def parse(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    add = parser.add_argument
    add("--data", type=Path, required=True, help="folder with train/")
    add("--out", type=Path, required=True, help="for last.pt and log.jsonl")
    add("--ch", type=int, default=40)
    add("--depth", type=int, default=8)
    add("--iters", type=int, default=200_000, help="steps of the whole run")
    add("--batch", type=int, default=16, help="clips per step")
    add("--patch", type=int, default=192, help="crop size in high-resolution pixels")
    add("--frames", type=int, default=3, help="frames per clip")
    add("--lr", type=float, default=5e-4)
    add("--warmup", type=int, default=500)
    add("--ema-decay", type=float, default=0.999)
    add("--clean-share", type=float, default=0.15, help="samples without damage")
    add("--gradient-weight", type=float, default=0.5)
    add("--flicker-weight", type=float, default=0.5)
    add("--teacher", type=Path, help="RealESRGAN_x2plus.pth (off by default)")
    add("--teacher-weight", type=float, default=0.3, help="its share of the target")
    add("--resume", choices=("auto", "never"), default="auto")
    add("--max-minutes", type=float, help="save and stop after this long")
    add("--stop-at", type=int, help="save and stop at this step")
    add("--save-every", type=float, default=10, help="minutes between checkpoints")
    add("--log-every", type=int, default=100, help="steps between log lines")
    add("--workers", type=int, default=2)
    add("--seed", type=int, default=0)
    args = parser.parse_args(argv)
    if args.patch % 4:
        parser.error("--patch must be a multiple of 4")
    return args


def main(argv=None):
    args = parse(argv)
    started = time.monotonic()
    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    ffmpeg = find_ffmpeg()
    print(f"device: {device}, H.264: {'yes' if ffmpeg else 'no, JPEG instead'}", flush=True)

    config = {k: v for k, v in vars(args).items() if isinstance(v, (int, float))}
    # Without a teacher its weight means nothing.
    if args.teacher is None:
        config["teacher_weight"] = 0.0

    torch.manual_seed(args.seed)
    random.seed(args.seed)
    np.random.seed(args.seed)
    model = Compact(args.ch, args.depth).to(device)
    ema = copy.deepcopy(model).requires_grad_(False)
    optimizer = torch.optim.Adam(model.parameters(), lr=args.lr, betas=(0.9, 0.99))

    def schedule(step):
        """Share of --lr: linear warm-up, then a cosine down to 1 %."""
        cosine = 0.5 + 0.5 * math.cos(math.pi * min(step / args.iters, 1))
        return min(1, (step + 1) / (args.warmup + 1)) * (0.01 + 0.99 * cosine)

    scheduler = torch.optim.lr_scheduler.LambdaLR(optimizer, schedule)
    scaler = torch.amp.GradScaler("cuda", enabled=device.type == "cuda")
    teacher = load_teacher(args.teacher, device) if args.teacher else None

    args.out.mkdir(parents=True, exist_ok=True)
    last = args.out / "last.pt"
    step = 0
    previous = None  # number of clips and images when the checkpoint was made
    if last.exists():
        if args.resume == "never":
            raise SystemExit(f"{last} exists; choose another --out")
        saved = torch.load(last, map_location="cpu", weights_only=True)
        changed = [k for k in FIXED if saved["config"].get(k) != config.get(k)]
        if changed:
            old = {k: saved["config"].get(k) for k in changed}
            raise SystemExit(f"{last} was trained with other settings: {old}")
        if saved["config"]["iters"] != args.iters:
            print("note: --iters changed, so the learning rate schedule changes")
        model.load_state_dict(saved["model"])
        ema.load_state_dict(saved["ema"])
        optimizer.load_state_dict(saved["optimizer"])
        scheduler.load_state_dict(saved["scheduler"])
        if saved["scaler"]:  # empty if the checkpoint was made on a CPU
            scaler.load_state_dict(saved["scaler"])
        set_rng_state(saved["rng"])
        step = saved["step"]
        previous = saved["config"].get("items")
        print(f"continuing at step {step}")

    end = args.iters if args.stop_at is None else min(args.iters, args.stop_at)
    if step >= end:
        print("nothing left to do")
        return

    # Several crops per decoded item.
    crops = next(n for n in (4, 2, 1) if args.batch % n == 0)
    per_step = args.batch // crops
    items = find_items(args.data / "train")
    # Colab downloads the data again after a disconnect, and some of it may fail.
    config["items"] = len(items)
    if previous not in (None, len(items)):
        print(f"note: {len(items)} clips and images now, {previous} before: "
              "the run goes on, but not exactly as without the interruption")
    data = Clips(items, args.frames, args.patch, crops, args.seed)
    loader = DataLoader(
        data,
        batch_size=per_step,
        sampler=range(step * per_step, end * per_step),
        num_workers=args.workers,
        pin_memory=device.type == "cuda",
    )

    def checkpoint():
        save_atomically(
            {
                "model": model.state_dict(),
                "ema": ema.state_dict(),
                "optimizer": optimizer.state_dict(),
                "scheduler": scheduler.state_dict(),
                "scaler": scaler.state_dict(),
                "step": step,
                "rng": rng_state(),
                "config": config,
            },
            last,
        )

    log = open(args.out / "log.jsonl", "a", encoding="utf-8")
    saved_at = logged_at = time.monotonic()
    logged_step = step
    totals = {}
    for batch in loader:
        hr = batch.to(device, non_blocking=True).flatten(0, 1)  # (B, T, H, W, 3)
        hr = hr.permute(0, 1, 4, 2, 3).float() / 255
        generator = torch.Generator().manual_seed(args.seed * 1_000_003 + step)
        lr = degrade(hr, generator, args.clean_share, ffmpeg)
        flat = lr.flatten(0, 1)

        with torch.autocast(device.type, torch.float16, enabled=device.type == "cuda"):
            out = model(flat).unflatten(0, lr.shape[:2])
            target = hr
            if teacher is not None:
                with torch.no_grad():
                    # In pieces: the teacher needs far more memory than the model.
                    answer = torch.cat([teacher(part) for part in flat.split(8)])
                answer = answer.clamp(0, 1).unflatten(0, lr.shape[:2])
                target = hr + args.teacher_weight * (answer - hr)
        parts = losses(out.float(), target.float(), hr)
        loss = (
            parts["pixel"]
            + args.gradient_weight * parts["gradient"]
            + args.flicker_weight * parts.get("flicker", 0)
        )
        if device.type != "cuda" and not torch.isfinite(loss):
            raise SystemExit(f"step {step}: the loss is not finite")

        rate = optimizer.param_groups[0]["lr"]
        optimizer.zero_grad(set_to_none=True)
        scaler.scale(loss).backward()
        scaler.step(optimizer)
        scaler.update()
        scheduler.step()
        step += 1
        # A short memory at first, or the random start stays in the average.
        decay = min(args.ema_decay, step / (step + 10))
        with torch.no_grad():
            for average, value in zip(ema.parameters(), model.parameters()):
                average.lerp_(value, 1 - decay)

        for name, value in parts.items():
            totals[name] = totals.get(name, 0) + value.detach()
        now = time.monotonic()
        stop = step >= end or (
            args.max_minutes is not None and now - started >= args.max_minutes * 60
        )
        if step % args.log_every == 0 or stop:
            done = step - logged_step
            speed = done / max(now - logged_at, 1e-9)
            left = (args.iters - step) / speed
            finish = datetime.now() + timedelta(seconds=left)
            entry = {name: float(value) / done for name, value in totals.items()}
            images = speed * args.batch * args.frames
            entry = {"step": step, **entry, "lr": rate, "images_per_second": images,
                     "finish": finish.isoformat(timespec="minutes")}
            log.write(json.dumps(entry) + "\n")
            log.flush()
            print(
                f"step {step}/{args.iters}  pixel {entry['pixel']:.4f}  "
                f"{images:.1f} images/s  {left / 3600:.1f} h left, "
                f"done about {finish:%m-%d %H:%M}",
                flush=True,
            )
            logged_at, logged_step, totals = now, step, {}
        if stop or now - saved_at >= args.save_every * 60:
            checkpoint()
            saved_at = now
        if stop:
            break
    log.close()
    print(f"saved {last} at step {step}")


if __name__ == "__main__":
    main()
