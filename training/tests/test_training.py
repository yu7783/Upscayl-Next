"""Run with: python -m unittest discover -s training/tests

The test that compares with upn-engine needs cargo and a Vulkan GPU, so it only
runs when UPN_TEST_ENGINE=1.
"""

import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path
from unittest import mock

import numpy as np
import torch
from PIL import Image, ImageDraw
from torch.nn import functional as F

TRAINING = Path(__file__).resolve().parents[1]
ROOT = TRAINING.parent
sys.path.append(str(TRAINING))

import evaluate  # noqa: E402
import train  # noqa: E402
from degrade import HALF, convolve, degrade, find_h264, h264, rgb_to_yuv420  # noqa: E402
from model import Compact  # noqa: E402
from ncnn_export import write_model  # noqa: E402


def drawing(seed, size=96):
    """Hard edges and lines, where a network can clearly beat bicubic."""
    rng = np.random.default_rng(seed)
    image = Image.new("RGB", (size, size), tuple(int(v) for v in rng.integers(0, 256, 3)))
    draw = ImageDraw.Draw(image)
    for _ in range(25):
        points = [int(v) for v in rng.integers(0, size, 4)]
        colour = tuple(int(v) for v in rng.integers(0, 256, 3))
        if rng.integers(2):
            draw.line(points, fill=colour, width=int(rng.integers(1, 5)))
        else:
            x0, x1 = sorted(points[0::2])
            y0, y1 = sorted(points[1::2])
            draw.rectangle([x0, y0, x1, y1], fill=colour)
    return image


def dataset(folder):
    """Two stills and one clip for train, one clip for val."""
    for i in range(2):
        path = folder / "train" / "drawings" / str(i)
        path.mkdir(parents=True)
        drawing(i).save(path / "0000.png")
    for split, seed in (("train", 2), ("val", 3)):
        path = folder / split / "film" / "clip"
        path.mkdir(parents=True)
        big = np.array(drawing(seed, 112))
        for f in range(4):
            Image.fromarray(big[f : f + 96, 2 * f : 2 * f + 96]).save(path / f"{f:04}.png")


class Training(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        torch.manual_seed(0)

    def test_degrade(self):
        clips = torch.rand(8, 3, 3, 32, 48)
        for backend in {None, find_h264(), shutil.which("ffmpeg")}:
            one = degrade(clips, torch.Generator().manual_seed(1), 0.15, backend)
            two = degrade(clips, torch.Generator().manual_seed(1), 0.15, backend)
            self.assertEqual(tuple(one.shape), (8, 3, 3, 16, 24))
            # x264 on Linux very rarely gives a slightly different result for the
            # same input, so with it only about the same is asked for.
            limit = 0 if backend is None else 2 / 255
            self.assertLessEqual(float((one - two).abs().mean()), limit)
            self.assertTrue(0 <= one.min() and one.max() <= 1)
        # A clean flat colour stays that colour.
        flat = torch.full((2, 2, 3, 32, 32), 128 / 255)
        out = degrade(flat, torch.Generator().manual_seed(2), clean_share=1.0)
        self.assertLess(float((out - 128 / 255).abs().max()), 1 / 255)

    def test_colours_are_limited_bt709(self):
        colours = np.array([[255, 255, 255], [0, 0, 0], [255, 0, 0]], np.uint8)
        clip = np.empty((3, 2, 2, 3), np.uint8)
        clip[:] = colours[:, None, None]
        y, uv = rgb_to_yuv420(clip)
        self.assertEqual(y[:, 0, 0].tolist(), [235, 16, 63])
        self.assertEqual(uv[:, :, 0, 0].tolist(), [[128, 128], [128, 128], [102, 240]])

    @unittest.skipUnless(find_h264(), "needs PyAV or ffmpeg with libx264")
    def test_h264_keeps_colours(self):
        colours = np.random.default_rng(0).integers(16, 240, (200, 3))
        out = np.empty((200, 2, 64, 64, 3))
        for i, colour in enumerate(colours):
            clip = np.empty((2, 64, 64, 3), np.uint8)
            clip[:] = colour
            out[i] = h264(find_h264(), clip, 1, "medium", (i % 16, 15 - i % 16))
        # Away from the edges, and no brighter or darker on average.
        error = out[:, :, 8:-8, 8:-8] - colours[:, None, None, None]
        self.assertLess(float(np.abs(error.mean((0, 1, 2, 3))).max()), 0.1)

    def test_low_resolution_pixels_are_centred(self):
        """Pixel i of every downscale filter looks at input coordinate 2i + 0.5."""
        ramp = torch.arange(64.0) * 3 / 255
        hr = ramp.expand(16, 1, 3, 64, 64)
        out = degrade(hr, torch.Generator().manual_seed(3), clean_share=1.0) * 255
        expected = (torch.arange(32.0) * 2 + 0.5) * 3
        self.assertLessEqual(float((out - expected)[..., 4:-4].abs().max()), 0.5)

    def test_resume_is_exact(self):
        dataset(self.folder)

        def run(out, *extra):
            args = ["--data", str(self.folder), "--out", str(self.folder / out)]
            args += "--ch 8 --depth 2 --iters 6 --batch 4 --patch 48 --warmup 2".split()
            args += "--workers 0 --log-every 2".split()
            with mock.patch.object(train, "find_h264", lambda: None):  # x264 may vary
                train.main(args + list(extra))
            return torch.load(self.folder / out / "last.pt", weights_only=True)

        whole = run("whole")
        self.assertEqual(run("parts", "--stop-at", "3", "--workers", "2")["step"], 3)
        parts = run("parts", "--workers", "3")
        self.assertEqual((whole["step"], parts["step"]), (6, 6))
        for name in ("model", "ema"):
            for key, value in whole[name].items():
                self.assertTrue(torch.equal(value, parts[name][key]), f"{name} {key}")
        log = (self.folder / "parts" / "log.jsonl").read_text().splitlines()
        last = json.loads(log[-1])
        self.assertEqual(last["step"], 6)
        for key in ("data_wait_ms", "gpu_ms", "wait_share"):
            self.assertIn(key, last)

    def test_interrupt_saves(self):
        dataset(self.folder)
        args = ["--data", str(self.folder), "--out", str(self.folder / "out")]
        args += "--ch 8 --depth 2 --iters 50 --batch 4 --patch 48 --workers 0".split()
        cut, handler = train.cut_clip, signal.getsignal(signal.SIGINT)

        def press_ctrl_c(*values):
            train.cut_clip = cut  # only once
            signal.raise_signal(signal.SIGINT)
            return cut(*values)

        with mock.patch.object(train, "cut_clip", press_ctrl_c):
            train.main(args)
        saved = torch.load(self.folder / "out" / "last.pt", weights_only=True)
        self.assertEqual(saved["step"], 1)
        self.assertIs(signal.getsignal(signal.SIGINT), handler)

    def test_benchmark_writes_nothing(self):
        dataset(self.folder)
        args = ["--data", str(self.folder), "--out", str(self.folder / "bench")]
        args += "--ch 8 --depth 2 --batch 4 --patch 48 --workers 0".split()
        train.main(args + ["--benchmark", "0.5"])
        self.assertFalse((self.folder / "bench").exists())

    def test_raw_cache_gives_the_same_samples(self):
        dataset(self.folder)
        folder, cache = self.folder / "train", self.folder / "raw"
        items = train.find_items(folder)
        with mock.patch("builtins.print"):
            self.assertTrue(train.fill_raw_cache(items, folder, cache))
        files = sorted(cache.rglob("*.npy"))
        self.assertEqual(len(files), 6)
        self.assertEqual(list(cache.rglob("*.tmp")), [])
        made = [path.stat().st_mtime_ns for path in files]
        with mock.patch("builtins.print") as printed:  # the second run only reads
            self.assertTrue(train.fill_raw_cache(items, folder, cache))
        self.assertIn(" 0 decoded", printed.call_args.args[0])
        self.assertEqual([path.stat().st_mtime_ns for path in files], made)
        values = (items, folder, 3, 48, 2, 7, 0.15, None)  # x264 may vary
        plain, cached = train.Clips(*values), train.Clips(*values, cache)
        with mock.patch.object(train, "load_frame", side_effect=AssertionError):
            fast = [cached[n] for n in range(12)]
        for n, sample in enumerate(fast):
            for a, b in zip(plain[n], sample):
                self.assertTrue(torch.equal(a, b), n)

    def test_raw_cache_needs_room(self):
        dataset(self.folder)
        folder, cache = self.folder / "train", self.folder / "raw"
        full = mock.Mock(free=0)
        with mock.patch.object(train.shutil, "disk_usage", return_value=full):
            with mock.patch("builtins.print"):
                self.assertFalse(train.fill_raw_cache(train.find_items(folder), folder, cache))
        self.assertEqual(list(cache.rglob("*.npy")), [])

    def test_downscale_matches_plain_convolution(self):
        for size in (192, 40):
            x = torch.rand(2, 3, size, size, generator=torch.Generator().manual_seed(size))
            for row in HALF:
                # Mirrored edges and a 12x12 kernel, one plane at a time.
                padded = F.pad(x.reshape(6, 1, size, size), (5, 5, 5, 5), mode="reflect")
                expected = F.conv2d(padded, torch.outer(row, row)[None, None], stride=2)
                out = convolve(x, [row[None, :], row[:, None]], 5, [(1, 2), (2, 1)])
                expected = expected.reshape(2, 3, size // 2, size // 2)
                self.assertLessEqual(float((out - expected).abs().max()), 1e-5)

    def test_sources_share_by_square_root(self):
        counts = {"pd12m_train": 2003, "reds_train": 201, "sol_levante": 101, "sintel": 80,
                  "tears_of_steel": 80, "seder_masochism": 80, "big_buck_bunny": 50,
                  "netflix_meridian": 36, "elephants_dream": 30, "netflix_nocturne": 25,
                  "netflix_sparks": 24}
        items = sorted([str(self.folder / name / str(i) / "0000.png")]
                       for name, count in counts.items() for i in range(count))
        data = train.Clips(items, self.folder, 3, 48, 1, 0, 0.15, None)
        chances = np.diff(data.cumulative, prepend=0)
        total = sum(count**0.5 for count in counts.values())
        for name, count in counts.items():
            of_source = chances[[Path(p[0]).parts[-3] == name for p in items]]
            self.assertAlmostEqual(of_source.sum(), count**0.5 / total)
            self.assertAlmostEqual(data.shares[name], count**0.5 / total)
            np.testing.assert_allclose(of_source, of_source[0])
        self.assertAlmostEqual(data.shares["pd12m_train"], 0.36, places=2)
        # The largest number random() can give still has an item.
        self.assertEqual(data.cumulative[-1], 1)
        last = np.searchsorted(data.cumulative, np.nextafter(1.0, 0), "right")
        self.assertLess(int(last), len(items))

    def test_sample_does_not_depend_on_order(self):
        dataset(self.folder)
        folder = self.folder / "train"
        items = train.find_items(folder)
        one, two = (train.Clips(items, folder, 3, 48, 2, 7, 0.15, None) for _ in range(2))
        forwards = {n: one[n] for n in range(4)}
        for n in reversed(range(4)):
            for a, b in zip(forwards[n], two[n]):
                self.assertTrue(torch.equal(a, b))

    def test_evaluation_takes_every_source(self):
        sizes = {"photos": 100, "reds": 30, "sita": 20}
        items = [[str(self.folder / name / f"{i:03}" / "0000.png")]
                 for name, size in sizes.items() for i in range(size)]

        def chosen(limit, pictures=6):
            picked, shown = evaluate.choose(items, self.folder, limit, pictures)
            count = Counter(train.source_of(p, self.folder) for p in picked)
            return picked, count, Counter(train.source_of(picked[i], self.folder) for i in shown)

        picked, count, shown = chosen(60)
        self.assertEqual(count, {"photos": 20, "reds": 20, "sita": 20})
        self.assertEqual(shown, {"photos": 2, "reds": 2, "sita": 2})
        # Spread over the list, not its start.
        self.assertGreater(picked[19][0], str(self.folder / "photos" / "090"))
        self.assertEqual(chosen(100)[1], {"photos": 50, "reds": 30, "sita": 20})
        self.assertEqual(chosen(150)[0], items)
        self.assertEqual(sum(chosen(2)[1].values()), 2)
        self.assertEqual(sum(chosen(2)[2].values()), 2)

    def test_evaluation_measures_flicker(self):
        dataset(self.folder)
        for i in range(5):
            path = self.folder / "val" / "photos" / str(i)
            path.mkdir(parents=True)
            drawing(i).save(path / "0000.png")
        args = ["--data", str(self.folder), "--out", str(self.folder / "eval")]
        report = evaluate.main(args + ["--limit", "4"])
        for kind in ("clean", "typical", "bad"):
            table = report[kind]["bicubic"]
            self.assertEqual(set(table), {"film", "photos", "all"})
            self.assertIsNone(table["photos"]["flicker"])
            self.assertGreater(table["film"]["flicker"], 0)
            self.assertEqual(table["all"]["flicker"], table["film"]["flicker"])
            for key in ("psnr", "ssim"):
                plain = (table["film"][key] + table["photos"][key]) / 2
                self.assertAlmostEqual(table["all"][key], plain)

    def test_overfit_beats_bicubic(self):
        images = [np.array(drawing(i)) for i in range(3)]
        hr = torch.from_numpy(np.stack(images)).permute(0, 3, 1, 2).float() / 255
        generator = torch.Generator().manual_seed(0)
        lr = degrade(hr[None], generator, clean_share=1.0)[0]
        model = Compact(16, 3)
        optimizer = torch.optim.Adam(model.parameters(), lr=3e-3)
        for _ in range(800):
            loss = train.charbonnier(model(lr), hr)
            optimizer.zero_grad()
            loss.backward()
            optimizer.step()
        with torch.no_grad():
            ours = evaluate.psnr(evaluate.eight_bit(evaluate.upscale(model, lr)), hr)
        theirs = evaluate.psnr(evaluate.eight_bit(evaluate.bicubic(lr)), hr)
        print(f"\noverfit: {ours:.2f} dB, bicubic {theirs:.2f} dB")
        self.assertGreater(ours, theirs + 1.5)

    def test_export_refuses_bad_values(self):
        for value in (float("nan"), 70000.0):
            for key in ("body.0.weight", "body.0.bias", "body.1.weight"):
                state = Compact(4, 1).state_dict()
                state[key].flatten()[0] = value
                with self.assertRaises(ValueError):
                    write_model(state, self.folder / "bad", 4, 1)
        with self.assertRaises(ValueError):
            write_model(Compact(4, 2).state_dict(), self.folder / "bad", 4, 1)

    @unittest.skipUnless(os.environ.get("UPN_TEST_ENGINE"), "set UPN_TEST_ENGINE=1")
    def test_engine_matches_pytorch(self):
        model = Compact(40, 8).eval()
        # Stronger than the start values, so every layer matters in the result.
        with torch.no_grad():
            model.body[-1].weight *= 5
        write_model(model.state_dict(), self.folder / "tiny", 40, 8)
        image = drawing(5).crop((0, 0, 75, 53))
        image.save(self.folder / "in.png")
        command = "cargo run --release --example upscale -p upn-engine --".split()
        command += [str(self.folder), "tiny"]
        command += [str(self.folder / "in.png"), str(self.folder / "out.png")]
        subprocess.run(command, cwd=ROOT, check=True, env={**os.environ, "UPN_FP32": "1"})
        engine = np.array(Image.open(self.folder / "out.png").convert("RGB"), float)
        x = torch.from_numpy(np.array(image)).permute(2, 0, 1)[None].float() / 255
        with torch.no_grad():
            expected = evaluate.upscale(model, x)[0].clamp(0, 1) * 255
        difference = np.abs(engine - expected.permute(1, 2, 0).numpy()).max()
        print(f"\nengine against PyTorch: at most {difference:.2f}/255")
        self.assertLessEqual(difference, 1.0)


if __name__ == "__main__":
    unittest.main()
