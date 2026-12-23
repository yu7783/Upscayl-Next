"""Run with: python -m unittest discover -s training/tests

The test that compares with upn-engine needs cargo and a Vulkan GPU, so it only
runs when UPN_TEST_ENGINE=1.
"""

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import numpy as np
import torch
from PIL import Image, ImageDraw
from torch.nn import functional as F

TRAINING = Path(__file__).resolve().parents[1]
ROOT = TRAINING.parent
sys.path.append(str(TRAINING))

import evaluate  # noqa: E402
import train  # noqa: E402
from degrade import degrade, find_ffmpeg, h264  # noqa: E402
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
        for ffmpeg in {None, find_ffmpeg()}:
            one = degrade(clips, torch.Generator().manual_seed(1), 0.15, ffmpeg)
            two = degrade(clips, torch.Generator().manual_seed(1), 0.15, ffmpeg)
            self.assertEqual(tuple(one.shape), (8, 3, 3, 16, 24))
            self.assertTrue(torch.equal(one, two))
            self.assertTrue(0 <= one.min() and one.max() <= 1)
        # A clean flat colour stays that colour.
        flat = torch.full((2, 2, 3, 32, 32), 128 / 255)
        out = degrade(flat, torch.Generator().manual_seed(2), clean_share=1.0)
        self.assertLess(float((out - 128 / 255).abs().max()), 1 / 255)

    @unittest.skipUnless(find_ffmpeg(), "needs ffmpeg with libx264")
    def test_h264_keeps_colours(self):
        colours = np.random.default_rng(0).integers(16, 240, (16, 3))
        clips = np.empty((16, 2, 64, 64, 3), np.uint8)
        clips[:] = colours[:, None, None, None]
        out = h264(find_ffmpeg(), clips, 1, "medium", (0, 0))
        # Away from the tile edges, and no brighter or darker on average.
        error = out[:, :, 8:-8, 8:-8].astype(float) - clips[:, :, 8:-8, 8:-8]
        self.assertLess(float(np.abs(error.mean((0, 1, 2, 3))).max()), 0.3)

    def test_resume_is_exact(self):
        dataset(self.folder)

        def run(out, *extra):
            args = ["--data", str(self.folder), "--out", str(self.folder / out)]
            args += "--ch 8 --depth 2 --iters 6 --batch 4 --patch 48 --warmup 2".split()
            args += "--workers 0 --log-every 2".split()
            train.main(args + list(extra))
            return torch.load(self.folder / out / "last.pt", weights_only=True)

        whole = run("whole")
        self.assertEqual(run("parts", "--stop-at", "3")["step"], 3)
        parts = run("parts")
        self.assertEqual((whole["step"], parts["step"]), (6, 6))
        for name in ("model", "ema"):
            for key, value in whole[name].items():
                self.assertTrue(torch.equal(value, parts[name][key]), f"{name} {key}")
        log = (self.folder / "parts" / "log.jsonl").read_text().splitlines()
        self.assertEqual(json.loads(log[-1])["step"], 6)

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
