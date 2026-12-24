"""The fine-tuning for crisper lines: the new options of train.py and blend.py."""

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import numpy as np
import torch
from test_training import dataset, drawing

TRAINING = Path(__file__).resolve().parents[1]
sys.path.append(str(TRAINING))

import blend  # noqa: E402
import evaluate  # noqa: E402
import train  # noqa: E402
from degrade import degrade_clip, find_h264  # noqa: E402
from model import Compact  # noqa: E402
from ncnn_export import write_model  # noqa: E402

SHARPENED = ("--target-sharpen 0.5 --gan-weight 0.05 --feature-weight 1 "
             "--damage strong").split()


class Sharpen(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        dataset(self.folder)
        torch.manual_seed(0)

    def run_train(self, out, *extra):
        args = ["--data", str(self.folder), "--out", str(self.folder / out)]
        args += "--ch 8 --depth 2 --iters 6 --batch 4 --patch 48 --warmup 2".split()
        args += "--workers 0 --log-every 2".split()
        with (mock.patch("builtins.print"),
              mock.patch.object(train, "find_h264", lambda: None)):  # x264 may vary
            train.main(args + list(extra))
        return self.load(out)

    def load(self, out):
        return torch.load(self.folder / out / "last.pt", weights_only=True)

    def assert_same(self, one, two, path="checkpoint"):
        if isinstance(one, dict):
            self.assertEqual(one.keys(), two.keys(), path)
            for key in one:
                self.assert_same(one[key], two[key], f"{path} {key}")
        elif isinstance(one, torch.Tensor):
            self.assertTrue(torch.equal(one, two), path)
        else:
            self.assertEqual(one, two, path)

    def test_defaults_are_as_before(self):
        plain = self.run_train("plain")
        spelled = self.run_train("spelled", *"--target-sharpen 0 --gan-weight 0 "
                                 "--feature-weight 0 --damage normal --clean-share 0.15".split())
        for name in ("model", "ema", "optimizer"):
            self.assert_same(plain[name], spelled[name], name)
        self.assertNotIn("discriminator", plain)
        # A checkpoint from before the new settings goes on as it would have.
        self.run_train("old", "--stop-at", "3")
        saved = self.load("old")
        for key in train.DEFAULTS:
            del saved["config"][key]
        torch.save(saved, self.folder / "old" / "last.pt")
        with self.assertRaises(SystemExit):
            self.run_train("old", "--damage", "strong", "--clean-share", "0.15")
        resumed = self.run_train("old")
        for name in ("model", "ema"):
            self.assert_same(plain[name], resumed[name], name)

    def test_init_starts_from_the_average(self):
        base = self.run_train("base")
        init = ["--init", str(self.folder / "base" / "last.pt")]
        # No step is taken with a rate of zero, so the start weights are kept.
        started = self.run_train("started", *init, "--lr", "0", "--stop-at", "1")
        self.assertEqual(started["step"], 1)
        for name in ("model", "ema"):
            for key, value in base["ema"].items():
                np.testing.assert_allclose(started[name][key], value, rtol=1e-6, atol=1e-7)
        self.assertEqual(float(started["optimizer"]["state"][0]["step"]), 1)
        # An existing last.pt wins, and the file is not even read.
        again = self.run_train("started", "--init", str(self.folder / "gone.pt"), "--lr", "0")
        self.assertEqual(again["step"], 6)
        with self.assertRaisesRegex(SystemExit, "--ch 8 --depth 2"):
            self.run_train("other", *init, "--ch", "4")
        with self.assertRaisesRegex(SystemExit, "no file"):
            self.run_train("other", "--init", str(self.folder / "gone.pt"))
        self.assertFalse((self.folder / "other" / "last.pt").exists())

    def test_gan_resume_is_exact(self):
        # The stop falls after the steps of the discriminator alone.
        with mock.patch.object(train, "GAN_DELAY", 2):
            whole = self.run_train("whole", *SHARPENED)
            self.run_train("parts", *SHARPENED, "--stop-at", "3", "--workers", "2")
            parts = self.run_train("parts", *SHARPENED, "--workers", "2")
        self.assertEqual(parts["step"], 6)
        for name in ("model", "ema", "optimizer", "discriminator", "discriminator_optimizer"):
            self.assert_same(whole[name], parts[name], name)
        log = (self.folder / "parts" / "log.jsonl").read_text().splitlines()
        for key in ("d_loss", "g_gan", "feature"):
            self.assertIn(key, json.loads(log[-1]))
        self.assertNotIn("g_gan", json.loads(log[0]))
        with self.assertRaises(SystemExit):
            self.run_train("parts", "--iters", "8")

    def test_only_the_discriminator_learns_at_first(self):
        plain = self.run_train("plain")
        delayed = self.run_train("delayed", "--gan-weight", "1", "--feature-weight", "1")
        self.assert_same(plain["model"], delayed["model"], "model")
        with mock.patch.object(train, "GAN_DELAY", 0):
            guided = self.run_train("guided", "--gan-weight", "1", "--feature-weight", "1")
        key = "body.0.weight"
        self.assertFalse(torch.equal(plain["model"][key], guided["model"][key]))

    def test_benchmark_with_gan(self):
        args = ["--data", str(self.folder), *SHARPENED]
        args += "--ch 8 --depth 2 --batch 4 --patch 48 --workers 0 --benchmark 0.5".split()
        with mock.patch("builtins.print") as printed:
            train.main(args)
        self.assertIn("benchmark:", printed.call_args.args[0])

    def test_sharpen(self):
        image = torch.from_numpy(np.array(drawing(0))).permute(2, 0, 1).float() / 255
        x = torch.full((2, 3, 3, 96, 192), 0.5)
        x[..., :96] = image
        out = train.sharpen(x, 0.5)
        self.assertEqual(out.shape, x.shape)
        self.assertTrue(0 <= out.min() and out.max() <= 1)

        def contrast(y):
            return float(y[..., :96].diff(dim=-1).abs().mean())

        self.assertGreater(contrast(out), 1.1 * contrast(x))
        # Farther from every edge than the two blurs reach.
        flat = 96 + 2 * train.BLUR_RADIUS
        self.assertTrue(torch.equal(out[..., flat:], x[..., flat:]))
        self.assertTrue(torch.equal(train.sharpen(x, 0), x))
        # Smaller than the blur.
        small = torch.rand(1, 3, 16, 16)
        self.assertEqual(train.sharpen(small, 0.5).shape, small.shape)

    def test_damage(self):
        hr = torch.rand(2, 3, 32, 32)

        def samples(backend, **options):
            return [degrade_clip(np.random.default_rng(n), hr, 0.05, backend, **options)
                    for n in range(20)]

        for a, b in zip(samples(None), samples(None, damage="normal")):  # x264 may vary
            np.testing.assert_array_equal(a, b)
        pairs = zip(samples(find_h264()), samples(find_h264(), damage="strong"))
        differ = sum(not np.array_equal(a, b) for a, b in pairs)
        self.assertGreater(differ, 3)
        args = ["--data", "d", "--out", "o", "--damage", "strong"]
        self.assertEqual(train.parse(args).clean_share, 0.05)
        self.assertEqual(train.parse(args + ["--clean-share", "0.3"]).clean_share, 0.3)
        self.assertEqual(train.parse(args[:4]).clean_share, 0.15)

    def test_option_checks(self):
        for extra in ("--feature-weight 1", "--gan-weight -1", "--target-sharpen -1",
                      "--gan-weight 1 --patch 100", "--damage heavy"):
            with mock.patch("sys.stderr"), self.assertRaises(SystemExit):
                train.parse(["--data", "d", "--out", "o", *extra.split()])

    def test_broken_runs_keep_the_last_checkpoint(self):
        self.run_train("out", "--stop-at", "2", *SHARPENED)
        saved = (self.folder / "out" / "last.pt").read_bytes()

        def nan_loss(a, b):
            return (a - b).mean() * float("nan")

        def nan_gradient(a, b):  # the loss itself looks fine
            return torch.sqrt((a - b).mean() * 0)

        for broken, message in ((nan_loss, "loss is not finite"),
                                (nan_gradient, "weights are not finite")):
            with mock.patch.object(train, "charbonnier", broken):
                with self.assertRaisesRegex(SystemExit, message):
                    self.run_train("out", "--stop-at", "3", *SHARPENED)
            self.assertEqual((self.folder / "out" / "last.pt").read_bytes(), saved)

    def test_blend(self):
        paths = []
        for name, seed in (("base", 1), ("sharp", 2)):
            torch.manual_seed(seed)
            state = Compact(4, 1).state_dict()
            paths.append(self.folder / f"{name}.pt")
            torch.save({"ema": state, "config": {"ch": 4, "depth": 1}}, paths[-1])
        base, sharp = (torch.load(p, weights_only=True)["ema"] for p in paths)

        def mixed(share):
            out = self.folder / "mixed" / f"{share}.pt"
            with mock.patch("builtins.print"):
                blend.main([*map(str, paths), "--share", str(share), "--out", str(out)])
            return out

        for share, expected in ((0, base), (1, sharp)):
            self.assert_same(torch.load(mixed(share), weights_only=True)["ema"], expected)
        half = torch.load(mixed(0.5), weights_only=True)["ema"]
        for key in half:
            np.testing.assert_allclose(half[key], (base[key] + sharp[key]) / 2, rtol=1e-6)
        model = evaluate.load_model(mixed(0.5), torch.device("cpu"))
        self.assert_same(model.state_dict(), half)
        for path in write_model(half, self.folder / "net", 4, 1):
            self.assertGreater(path.stat().st_size, 0)
        torch.save({"ema": Compact(8, 1).state_dict(), "config": {"ch": 8, "depth": 1}},
                   paths[1])
        with self.assertRaisesRegex(SystemExit, "not the same model"):
            mixed(0.5)
        with mock.patch("sys.stderr"), self.assertRaises(SystemExit):
            mixed(1.5)


if __name__ == "__main__":
    unittest.main()
