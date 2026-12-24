"""Tests of evaluate.py, colab_job.py and the sharpening notebook."""

import json
import os
import signal
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

import numpy as np
import pytest
import torch
from PIL import Image
from torch.nn import functional as F

TRAINING = Path(__file__).resolve().parents[1]
sys.path.append(str(TRAINING))

import colab_job  # noqa: E402
import evaluate  # noqa: E402
from degrade import find_h264  # noqa: E402
from model import Compact  # noqa: E402


def noise(seed, frames=3, size=64):
    generator = torch.Generator().manual_seed(seed)
    return torch.rand(frames, 3, size, size, generator=generator)


def test_sharpness_compares_with_the_original():
    hr = noise(0)
    soft = F.avg_pool2d(hr, 3, 1, 1)
    assert evaluate.sharpness(hr, hr) == pytest.approx(1)
    assert evaluate.sharpness(soft, hr) < 1
    assert evaluate.sharpness(hr, soft) > 1
    assert evaluate.sharpness(hr, torch.zeros_like(hr)) is None


@pytest.mark.parametrize("backend", sorted({None, find_h264()}, key=str))
def test_grades_are_fixed_and_get_worse(backend):
    y, x = torch.meshgrid(torch.arange(96.0), torch.arange(96.0), indexing="ij")
    hr = (0.5 + 0.4 * torch.sin(x / 3) * torch.cos(y / 5)).expand(2, 3, 96, 96)
    hr = (hr + 0.1 * noise(1, 2, 96)).clamp(0, 1)
    inputs = {g: evaluate.make_input(hr, g, backend) for g in evaluate.GRADES}
    assert list(inputs) == ["clean", "typical", "bad"]
    for grade, lr in inputs.items():
        assert tuple(lr.shape) == (2, 3, 48, 48)
        assert torch.equal(lr, evaluate.make_input(hr, grade, backend))
    errors = [float(((inputs[g] - inputs["clean"]) ** 2).mean()) for g in inputs]
    assert errors[0] == 0 < errors[1] < errors[2]


def test_crop_has_the_most_edges():
    image = torch.zeros(3, 200, 300)
    image[:, 120:184, 208:272] = noise(2, 1)[0]
    top, left = evaluate.busiest(image, 64)
    assert abs(top - 120) <= 8 and abs(left - 208) <= 8


def checkpoint(path, seed):
    torch.manual_seed(seed)
    path.parent.mkdir(parents=True)
    state = Compact(8, 2).state_dict()
    torch.save({"config": {"ch": 8, "depth": 2}, "ema": state}, path)
    return path


def test_report_and_pictures(tmp_path):
    folder = tmp_path / "val" / "film" / "clip"
    folder.mkdir(parents=True)
    frames = (noise(3, 3, 200) * 255).byte().permute(0, 2, 3, 1).numpy()
    for i, frame in enumerate(frames):
        Image.fromarray(frame).save(folder / f"{i:04}.png")
    models = [checkpoint(tmp_path / name / "last.pt", i) for i, name in enumerate(("a", "b"))]
    out = tmp_path / "eval"
    report = evaluate.main(["--data", str(tmp_path), "--out", str(out), *map(str, models)])
    assert json.loads((out / "metrics.json").read_text()) == report
    assert list(report) == ["clean", "typical", "bad"]
    for kind, methods in report.items():
        assert list(methods) == ["bicubic", "a/last", "b/last"]
        for table in methods.values():
            assert set(table["all"]) == {"psnr", "ssim", "flicker", "sharp"}
            assert table["all"]["sharp"] > 0
        # input, three methods and the original, each crop enlarged twice
        with Image.open(out / f"compare-{kind}.png") as image:
            assert image.size == (256 * 5, 16 + 256)


# colab_job with stand-ins for train.py and the other scripts.

FAKE = '''
import pathlib, signal, sys, time
name = pathlib.Path(__file__).stem
args = sys.argv[1:]
here = pathlib.Path(__file__).parent
with open(here / "calls.txt", "a") as file:
    file.write(name + " " + " ".join(args) + "\\n")

def value(option):
    return pathlib.Path(args[args.index(option) + 1])

if name == "train":
    last = value("--out") / "last.pt"
    mode = (here / "mode.txt").read_text()
    if mode == "crash" or mode == "crash once" and not (here / "crashed").exists():
        (here / "crashed").write_text("")
        last.write_text("half")
        sys.exit(1)
    if mode == "wait":
        asked = []
        signal.signal(signal.SIGTERM, lambda *_: asked.append(1))
        (here / "ready").write_text("")
        while not asked:
            time.sleep(0.05)
    last.write_text("saved")
elif name == "blend":
    value("--out").write_text("blend")
'''


class Runtime(BaseHTTPRequestHandler):
    posts = []

    def do_POST(self):
        self.posts.append(self.path)
        self.send_response(200)
        self.end_headers()

    def log_message(self, *_):
        pass


@pytest.fixture
def job(tmp_path):
    code = tmp_path / "code"
    code.mkdir()
    for name in ("train", "blend", "evaluate", "ncnn_export"):
        (code / f"{name}.py").write_text(FAKE)
    Runtime.posts = []
    server = HTTPServer(("127.0.0.1", 0), Runtime)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    flushed = tmp_path / "flushed"
    (tmp_path / "base").mkdir()

    class Fake:
        out = tmp_path / "out"
        log = tmp_path / "job.log"

        def arguments(self, mode, flush=None, extra=()):
            (code / "mode.txt").write_text(mode)
            flush = flush or f"open({str(flushed)!r}, 'a').write('x')"
            url = f"http://127.0.0.1:{server.server_port}/unassign"
            options = ["--data", tmp_path / "data", "--out", self.out,
                       "--base", tmp_path / "base" / "last.pt", "--log", self.log,
                       "--code", code, "--flush", flush, "--unassign-url", url,
                       "--retry-seconds", 0, *extra, "--", "--iters", 5]
            return [str(o) for o in options]

        def calls(self):
            lines = (code / "calls.txt").read_text().splitlines()
            return [line.split()[0] for line in lines], lines

    fake = Fake()
    fake.code, fake.flushed, fake.posts = code, flushed, Runtime.posts
    yield fake
    server.shutdown()


AFTER = ["blend"] * 3 + ["evaluate"] + ["ncnn_export"] * 5


def test_job_success(job):
    assert colab_job.main(job.arguments("ok")) == 0
    names, lines = job.calls()
    assert names == ["train", *AFTER]
    assert "--iters 5" in lines[0] and "--resume auto" in lines[0] and "--init" in lines[0]
    assert [line.split("--share ")[1].split()[0] for line in lines[1:4]] == ["0.3", "0.5", "0.7"]
    assert lines[4].count(".pt") == 5  # base, three blends, sharp
    assert job.flushed.read_text() == "x"
    assert job.posts == ["/unassign"]
    assert "finished" in (job.out / "job.log").read_text()


def test_job_resumes_after_a_crash(job):
    assert colab_job.main(job.arguments("crash once")) == 0
    assert job.calls()[0] == ["train", "train", *AFTER]
    assert job.posts == ["/unassign"]


def test_job_gives_up_after_three_crashes(job):
    assert colab_job.main(job.arguments("crash")) == 1
    assert job.calls()[0] == ["train"] * 3 + AFTER  # what was saved is still used


def test_job_keeps_the_runtime_if_the_flush_fails(job):
    flush = f"open({str(job.flushed)!r}, 'a').write('x'); raise SystemExit(1)"
    assert colab_job.main(job.arguments("ok", flush)) == 1
    assert job.flushed.read_text() == "xx"  # two tries
    assert job.posts == []
    assert "runtime stays on" in (job.out / "job.log").read_text()


def test_job_keeps_the_runtime_without_drive(job, tmp_path):
    assert colab_job.main(job.arguments("ok", extra=("--drive", tmp_path))) == 1
    assert not job.flushed.exists()
    assert job.posts == []


def test_job_keeps_the_runtime_on_request(job):
    assert colab_job.main(job.arguments("ok", extra=("--keep-runtime",))) == 0
    assert not job.flushed.exists()
    assert job.posts == []


@pytest.mark.skipif(os.name == "nt", reason="no SIGTERM between processes on Windows")
def test_sigterm_saves_and_stops(job):
    command = [sys.executable, str(TRAINING / "colab_job.py"), *job.arguments("wait")]
    process = subprocess.Popen(command)
    end = time.monotonic() + 60
    while not (job.code / "ready").exists() and time.monotonic() < end:
        time.sleep(0.05)
    assert colab_job.main(job.arguments("wait")) == 2  # the first one holds the lock
    process.send_signal(signal.SIGTERM)
    assert process.wait(timeout=60) == 143
    assert (job.out / "last.pt").read_text() == "saved"
    assert job.calls()[0] == ["train"]
    assert job.posts == [] and not job.flushed.exists()


def test_sigterm_handler_stops_before_the_next_step(job):
    """The same path without a real signal, so that Windows covers it too."""
    args = colab_job.parse(job.arguments("ok"))
    running = colab_job.Job(args)
    running.on_sigterm()
    with pytest.raises(colab_job.Stopped):
        running.work()
    running.log.close()
    assert not (job.code / "calls.txt").exists() and job.posts == []


def test_notebook_compiles():
    path = TRAINING / "sharpen_video_x2.ipynb"
    notebook = json.loads(path.read_text(encoding="utf-8"))
    assert notebook["nbformat"] == 4
    assert "accelerator" not in notebook["metadata"]
    for cell in notebook["cells"]:
        if cell["cell_type"] == "code":
            compile("".join(cell["source"]), str(path), "exec")
