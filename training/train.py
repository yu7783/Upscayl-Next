"""Train the small x2 video model.

    python training/train.py --data DATA --out OUT --ch 40 --depth 8 --iters 200000

DATA/train/<source>/<clip or image id>/NNNN.png are high-resolution frames.
The same command continues where OUT/last.pt stopped. --benchmark 60 (no --out
needed) only measures the speed. Ctrl+C saves and stops; a second one quits at once.

A source gets a share of the samples proportional to the square root of its
number of clips and images, so that a big source does not crowd out the others.

Every random choice depends only on --seed and the step or sample number, not on
the number of workers, so a resumed run gets exactly the data an uninterrupted
run would have had.

--raw-cache FOLDER keeps every PNG decoded there, so that the workers read only
the pixels they cut out. It changes the speed, never the samples.
"""

import argparse
import copy
import json
import math
import multiprocessing
import os
import random
import shutil
import signal
import sys
import time
from collections import Counter
from contextlib import contextmanager, nullcontext
from datetime import datetime, timedelta
from functools import lru_cache
from pathlib import Path

import numpy as np
import torch
from PIL import Image
from torch.nn import functional as F
from torch.utils.data import DataLoader, Dataset

sys.path.append(str(Path(__file__).resolve().parent))
from degrade import degrade_clip, find_h264  # noqa: E402
from model import Compact, Teacher  # noqa: E402

# A run cannot be continued exactly if one of these changes.
FIXED = ("ch", "depth", "batch", "patch", "frames", "seed", "lr", "clean_share",
         "gradient_weight", "flicker_weight", "teacher_weight", "ema_decay", "warmup")

# Raised when degrade.py starts to make other inputs from the same seed.
DEGRADE_VERSION = 2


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


def source_of(paths, folder):
    """The first folder below `folder`."""
    return Path(paths[0]).relative_to(folder).parts[0]


def load_frame(path):
    with Image.open(path) as image:
        return np.array(image.convert("RGB"))


def raw_path(path, folder, cache):
    """Where the decoded pixels of `path`, a PNG below `folder`, are kept."""
    return os.path.join(cache, os.path.relpath(path, folder) + ".npy")


def load_raw(path):
    """A decoded frame that is read from disk only where it is used."""
    return np.asarray(np.load(path, mmap_mode="r"))


def decode_to(job):
    png, raw = job
    os.makedirs(os.path.dirname(raw), exist_ok=True)
    temporary = f"{raw}.{os.getpid()}.tmp"
    with open(temporary, "wb") as file:
        np.save(file, load_frame(png))
    os.replace(temporary, raw)  # never half a file under the final name


def fill_raw_cache(items, folder, cache):
    """Decodes what is not in `cache` yet. False if the disk cannot take it."""
    started = time.perf_counter()
    total, needed, jobs = 0, 0, []
    try:
        for png in (path for paths in items for path in paths):
            raw = raw_path(png, folder, cache)
            if os.path.exists(raw) and os.path.getmtime(raw) >= os.path.getmtime(png):
                total += os.path.getsize(raw)
                continue
            with Image.open(png) as image:  # reads only the header
                needed += image.width * image.height * 3 + 128
            jobs.append((png, raw))
        os.makedirs(cache, exist_ok=True)
        free = shutil.disk_usage(cache).free
        if needed + 10**9 > free:  # some room stays for everything else
            print(f"note: no raw cache, it needs {needed / 1e9:.1f} GB more and "
                  f"{free / 1e9:.1f} GB are free", flush=True)
            return False
        if jobs:
            # spawn: a fork is not safe once CUDA is in use.
            context = multiprocessing.get_context("spawn")
            processes = min(os.cpu_count() or 1, len(jobs))
            with context.Pool(processes, initializer=worker_signals, initargs=(0,)) as pool:
                for _ in pool.imap_unordered(decode_to, jobs, chunksize=4):
                    pass
    except OSError as error:
        print(f"note: no raw cache: {error}", flush=True)
        return False
    count = sum(len(paths) for paths in items)
    print(f"raw cache: {count} frames, {(total + needed) / 1e9:.1f} GB, "
          f"{len(jobs)} decoded in {time.perf_counter() - started:.0f} s", flush=True)
    return True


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
    """Sample number n of the whole run, cut and degraded, so that the workers do
    all CPU work ahead of the step. One decoded item gives `crops` clips, because
    decoding costs far more than cropping on a weak CPU. `folder` is the one the
    items were found in; its subfolders are the sources. `cache` is a filled raw
    cache, or None."""

    def __init__(self, items, folder, frames, patch, crops, seed, clean_share, backend,
                 cache=None):
        self.folder, self.cache = folder, cache
        self.items, self.frames, self.patch = items, frames, patch
        names = [source_of(paths, folder) for paths in items]
        count = Counter(names)
        # A source weighs sqrt(its items), split equally between them.
        cumulative = np.cumsum([1 / math.sqrt(count[name]) for name in names])
        self.cumulative = cumulative / cumulative[-1]  # ends at exactly 1
        total = sum(math.sqrt(number) for number in count.values())
        self.shares = {name: math.sqrt(number) / total for name, number in count.items()}
        self.crops, self.seed = crops, seed
        self.clean_share, self.backend = clean_share, backend

    def __getitem__(self, n):
        """(crops, T, 3, H, W) twice, uint8: high and low resolution."""
        rng = np.random.default_rng((self.seed, n))
        # random() is below 1, so the index is always inside.
        paths = self.items[int(np.searchsorted(self.cumulative, rng.random(), "right"))]
        read = load_frame
        if self.cache is not None:
            def read(path):
                return load_raw(raw_path(path, self.folder, self.cache))
        load = lru_cache(maxsize=None)(read)  # the crops share frames
        high, low = [], []
        for _ in range(self.crops):
            clip = cut_clip(rng, paths, self.frames, self.patch, load)
            clip = torch.from_numpy(np.ascontiguousarray(clip)).permute(0, 3, 1, 2)
            lr = degrade_clip(rng, clip.float() / 255, self.clean_share, self.backend)
            high.append(clip)
            low.append(torch.from_numpy(lr).permute(0, 3, 1, 2))
        return torch.stack(high), torch.stack(low)


def default_workers():
    """One vCPU stays for the main process. More than 12 only costs memory."""
    return min(max((os.cpu_count() or 2) - 1, 2), 12)


def worker_signals(_):
    """Ctrl+C reaches the workers too, but they must live until the save."""
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    signal.signal(signal.SIGTERM, signal.SIG_DFL)


@contextmanager
def stop_requests():
    """Ctrl+C or SIGTERM is only noted, so that the step in hand is finished and
    saved. A second Ctrl+C quits at once."""
    asked = []

    def note(number, _):
        asked.append(number)
        signal.signal(signal.SIGINT, before[signal.SIGINT])
        print("stopping after this step", flush=True)

    before = {s: signal.signal(s, note) for s in (signal.SIGINT, signal.SIGTERM)}
    try:
        yield asked
    finally:
        for number, handler in before.items():
            signal.signal(number, handler)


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
    add("--out", type=Path, help="for last.pt and log.jsonl")
    add("--raw-cache", type=Path, metavar="FOLDER",
        help="keep the frames decoded there; faster, needs much disk room")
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
    add("--workers", type=int, default=default_workers(), help="data processes")
    add("--compile", action="store_true", help="torch.compile the model (CUDA)")
    add("--benchmark", type=float, metavar="SECONDS",
        help="only measure the speed; writes nothing")
    add("--seed", type=int, default=0)
    args = parser.parse_args(argv)
    if args.patch % 4:
        parser.error("--patch must be a multiple of 4")
    if args.out is None and args.benchmark is None:
        parser.error("--out is required")
    return args


def main(argv=None):
    args = parse(argv)
    started = time.perf_counter()
    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    cuda = device.type == "cuda"
    backend = find_h264()
    print(f"device: {device}, H.264: {backend or 'no, JPEG instead'}, "
          f"data workers: {args.workers}", flush=True)
    # bf16 needs Ampere or newer; older cards only emulate it.
    precision = torch.float16
    if cuda:
        if torch.cuda.get_device_capability()[0] >= 8:
            precision = torch.bfloat16
        # These pick the fastest kernels, so GPU sums are not bit-exact between runs.
        torch.backends.cudnn.benchmark = True
        torch.backends.cudnn.allow_tf32 = True
        torch.backends.cuda.matmul.allow_tf32 = True
    memory_format = torch.channels_last if cuda else torch.contiguous_format

    config = {k: v for k, v in vars(args).items() if isinstance(v, (int, float))}
    # Without a teacher its weight means nothing.
    if args.teacher is None:
        config["teacher_weight"] = 0.0
    config["degrade"] = DEGRADE_VERSION

    torch.manual_seed(args.seed)
    random.seed(args.seed)
    np.random.seed(args.seed)
    model = Compact(args.ch, args.depth).to(device, memory_format=memory_format)
    ema = copy.deepcopy(model).requires_grad_(False)
    # Without weight decay AdamW is Adam; the fused form is fastest on a GPU.
    optimizer = torch.optim.AdamW(model.parameters(), lr=args.lr, betas=(0.9, 0.99),
                                  weight_decay=0, fused=cuda)

    def schedule(step):
        """Share of --lr: linear warm-up, then a cosine down to 1 %."""
        cosine = 0.5 + 0.5 * math.cos(math.pi * min(step / args.iters, 1))
        return min(1, (step + 1) / (args.warmup + 1)) * (0.01 + 0.99 * cosine)

    scheduler = torch.optim.lr_scheduler.LambdaLR(optimizer, schedule)
    scaler = torch.amp.GradScaler("cuda", enabled=cuda and precision == torch.float16)
    teacher = load_teacher(args.teacher, device) if args.teacher else None
    # A second handle on the same weights, so checkpoint keys stay as they are.
    forward = model
    if args.compile and cuda:
        try:
            forward = torch.compile(model)
        except Exception as error:
            print(f"note: torch.compile failed, going on without: {error}")

    benchmark = args.benchmark is not None
    if not benchmark:
        args.out.mkdir(parents=True, exist_ok=True)
        last = args.out / "last.pt"
    step = 0
    previous = None  # number of clips and images when the checkpoint was made
    if not benchmark and last.exists():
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
        if saved["scaler"] and scaler.is_enabled():  # not after bf16 or a CPU
            scaler.load_state_dict(saved["scaler"])
        set_rng_state(saved["rng"])
        step = saved["step"]
        previous = saved["config"].get("items")
        if saved["config"].get("degrade") != DEGRADE_VERSION:
            print(f"note: {last} was made with another degradation, so the run goes "
                  "on with somewhat different inputs")
        print(f"continuing at step {step}")

    end = args.iters if args.stop_at is None else min(args.iters, args.stop_at)
    if benchmark:
        end = 10**12  # ends by time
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
    cache = args.raw_cache
    if cache is not None and not fill_raw_cache(items, args.data / "train", cache):
        cache = None
    data = Clips(items, args.data / "train", args.frames, args.patch, crops, args.seed,
                 args.clean_share, backend, cache)
    shares = ", ".join(f"{name} {share:.0%}" for name, share in data.shares.items())
    print(f"share of the samples: {shares}", flush=True)
    loader = DataLoader(
        data,
        batch_size=per_step,
        sampler=range(step * per_step, end * per_step),
        num_workers=args.workers,
        pin_memory=cuda,
        worker_init_fn=worker_signals,
    )
    # Steps left out of a benchmark: starting the workers, and the batches that
    # were made ahead meanwhile.
    skipped = max(2 * args.workers, 3)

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

    log = None if benchmark else open(args.out / "log.jsonl", "a", encoding="utf-8")
    saved_at = logged_at = time.perf_counter()
    logged_step = step
    totals = {}
    waited = busy = 0.0  # seconds since the last report
    marks = []  # GPU events around each step
    with nullcontext([]) if benchmark else stop_requests() as asked_to_stop:
        batches = iter(loader)
        done_steps, measured_from = 0, None
        while True:
            asked = time.perf_counter()
            try:
                batch = next(batches, None)
            except InterruptedError:  # Windows: Ctrl+C breaks the wait for a batch
                if not asked_to_stop:
                    raise
                batch = next(batches, None)
            if batch is None:
                break
            received = time.perf_counter()
            if done_steps == 0:  # starting the workers is not the usual wait
                logged_at = received
            else:
                waited += received - asked
            if cuda:
                marks.append((torch.cuda.Event(enable_timing=True),
                              torch.cuda.Event(enable_timing=True)))
                marks[-1][0].record()
            hr, lr = (x.to(device, non_blocking=True).flatten(0, 1).float() / 255
                      for x in batch)  # (B, T, 3, H, W)
            flat = lr.flatten(0, 1).contiguous(memory_format=memory_format)

            with torch.autocast(device.type, precision, enabled=cuda):
                try:
                    out = forward(flat)
                except Exception as error:  # compiling happens at the first call
                    if forward is model:
                        raise
                    print(f"note: torch.compile failed, going on without: {error}")
                    forward = model
                    out = forward(flat)
                out = out.unflatten(0, lr.shape[:2])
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
            if not cuda and not torch.isfinite(loss):
                raise SystemExit(f"step {step}: the loss is not finite")

            rate = optimizer.param_groups[0]["lr"]
            optimizer.zero_grad(set_to_none=True)
            scaler.scale(loss).backward()
            scaler.step(optimizer)
            scaler.update()
            scheduler.step()
            step += 1
            done_steps += 1
            # A short memory at first, or the random start stays in the average.
            decay = min(args.ema_decay, step / (step + 10))
            with torch.no_grad():
                for average, value in zip(ema.parameters(), model.parameters()):
                    average.lerp_(value, 1 - decay)
            for name, value in parts.items():
                totals[name] = totals.get(name, 0) + value.detach()
            if cuda:
                marks[-1][1].record()
            else:
                busy += time.perf_counter() - received
            now = time.perf_counter()

            if benchmark:
                if done_steps == skipped:
                    if cuda:
                        torch.cuda.synchronize()
                    measured_from, measured_step = time.perf_counter(), step
                    waited, busy, marks = 0.0, 0.0, []
                elif measured_from is not None and now - measured_from >= args.benchmark:
                    if cuda:
                        torch.cuda.synchronize()
                        busy = sum(a.elapsed_time(b) for a, b in marks) / 1000
                    elapsed, count = time.perf_counter() - measured_from, step - measured_step
                    speed = count / elapsed
                    print(
                        f"benchmark: {count} steps in {elapsed:.1f} s, {speed:.2f} steps/s, "
                        f"waiting for data {waited / elapsed:.0%}, "
                        f"GPU {busy / count * 1000:.0f} ms per step\n"
                        f"projected: {args.iters / speed / 3600:.1f} h for "
                        f"{args.iters} steps",
                        flush=True,
                    )
                    return
                continue

            stop = step >= end or bool(asked_to_stop) or (
                args.max_minutes is not None and now - started >= args.max_minutes * 60
            )
            # Also after a minute, so that a slow data supply shows early.
            if step % args.log_every == 0 or now - logged_at >= 60 or stop:
                done = step - logged_step
                if cuda:
                    marks[-1][1].synchronize()
                    busy = sum(a.elapsed_time(b) for a, b in marks) / 1000
                    now = time.perf_counter()
                elapsed = max(now - logged_at, 1e-9)
                speed = done / elapsed
                share = min(waited / elapsed, 1)
                left = (args.iters - step) / speed
                finish = datetime.now() + timedelta(seconds=left)
                entry = {name: float(value) / done for name, value in totals.items()}
                images = speed * args.batch * args.frames
                entry = {"step": step, **entry, "lr": rate, "images_per_second": images,
                         "data_wait_ms": waited / done * 1000,
                         "gpu_ms": busy / done * 1000,  # compute time without a GPU
                         "wait_share": share,
                         "finish": finish.isoformat(timespec="minutes")}
                log.write(json.dumps(entry) + "\n")
                log.flush()
                print(
                    f"step {step}/{args.iters}  pixel {entry['pixel']:.4f}  "
                    f"{images:.1f} images/s  waiting for data {share:.0%}  "
                    f"{left / 3600:.1f} h left, done about {finish:%m-%d %H:%M}",
                    flush=True,
                )
                logged_at, logged_step, totals = now, step, {}
                waited, busy, marks = 0.0, 0.0, []
            if stop or now - saved_at >= args.save_every * 60:
                checkpoint()
                saved_at = now
            if stop:
                break
    log.close()
    print(f"saved {last} at step {step}")


if __name__ == "__main__":
    main()
