"""The Orca SR members: their damage, their data mix, training and the verdict."""

import json
import os
from collections import Counter

import numpy as np
import pytest
import torch
from test_training import dataset, drawing

import degrade_members
import evaluate_family
import family
import ncnn_model
import train
from degrade import find_h264
from model import Compact
from ncnn_export import write_model


def picture_clip(frames=3, size=96):
    image = np.array(drawing(0, size))
    return torch.from_numpy(np.stack([image] * frames)).permute(0, 3, 1, 2).float() / 255


@pytest.mark.parametrize("profile", degrade_members.PROFILES)
def test_member_damage_can_be_made_again(profile):
    hr = picture_clip()
    for seed in range(6):
        one, two = (degrade_members.degrade_member(
            np.random.default_rng(seed), hr, profile, 0.0, find_h264()) for _ in range(2))
        assert one.shape == (3, 48, 48, 3) and one.dtype == np.uint8
        assert np.array_equal(one, two), seed


@pytest.mark.skipif(find_h264() is None, reason="needs x264")
@pytest.mark.parametrize("codec", degrade_members.CODECS)
def test_codecs_damage_without_moving_the_picture(codec):
    backend = find_h264()
    if not degrade_members.usable(backend, codec):
        pytest.skip(f"no {codec} encoder")
    clip = (picture_clip() * 255).byte().permute(0, 2, 3, 1).numpy()
    out = degrade_members.compress(backend, clip, codec, 20 if codec != "mpeg2" else 4,
                                   "veryfast", (3, 5))
    assert out.shape == clip.shape
    error = np.abs(out.astype(int) - clip).mean()
    shifted = np.abs(out[:, 2:].astype(int) - clip[:, :-2]).mean()
    assert 0 < error < shifted


def test_bleed_changes_colour_and_keeps_luma():
    clip = (picture_clip() * 255).byte().permute(0, 2, 3, 1).numpy()
    out = degrade_members.bleed(clip, 3, 0.7)
    weights = np.array([0.2126, 0.7152, 0.0722])
    assert np.abs(out.astype(int) - clip).mean() > 1
    # Only where a colour leaves the RGB range may the luma change.
    assert np.median(np.abs(out @ weights - clip @ weights)) < 1


def test_sources_and_general_share():
    items = [[f"d/{name}/{i}/0.png"] for name, n in (("a", 4), ("b", 4), ("c", 8))
             for i in range(n)]
    data = train.Clips(items, "d", 1, 8, 1, 0, 0, None, sources={"a": 3, "b": 1},
                       general_share=0.2)
    general = 8**0.5 / (2 + 2 + 8**0.5)
    assert data.shares["c"] == pytest.approx(0.2 * general)
    assert sum(data.shares.values()) == pytest.approx(1)
    member = Counter(train.source_of(items[int(np.searchsorted(data.member, x, "right"))], "d")
                     for x in np.linspace(0, 0.999, 400))
    assert member == {"a": 300, "b": 100}
    with pytest.raises(SystemExit, match="no source z"):
        train.Clips(items, "d", 1, 8, 1, 0, 0, None, sources={"z": 1})
    kept, held = train.held_out(items, "d", ["c"])
    assert len(held) == 1 and len(kept) == 15
    with pytest.raises(SystemExit, match="x=y"):
        train.parse_sources("x=y")


def test_shipped_model_is_read_back(tmp_path):
    torch.manual_seed(0)
    model = Compact(8, 2)
    write_model(model.state_dict(), tmp_path / "m", 8, 2)
    checkpoint = ncnn_model.checkpoint(tmp_path / "m")
    assert checkpoint["config"] == {"ch": 8, "depth": 2}
    x = torch.rand(1, 3, 16, 16)
    other = Compact(8, 2)
    other.load_state_dict(checkpoint["ema"])
    with torch.no_grad():
        torch.testing.assert_close(other(x), model(x), atol=1e-2, rtol=1e-2)
        torch.testing.assert_close(ncnn_model.Ncnn(tmp_path / "m")(x), other(x))


def test_member_trains_resumes_and_is_judged(tmp_path, monkeypatch):
    torch.manual_seed(0)
    data = tmp_path / "data"
    dataset(data)
    monkeypatch.setattr(family, "CH", 8)
    monkeypatch.setattr(family, "DEPTH", 2)
    monkeypatch.setitem(family.MEMBERS, "anime",
                        {"damage": "anime", "chroma-weight": 0.5, "sources": "drawings=1"})
    monkeypatch.setitem(family.COMMON, "holdout", "")
    write_model(Compact(8, 2).state_dict(), tmp_path / "core", 8, 2)
    small = ["--data", str(data), "--iters", "4", "--batch", "4", "--patch", "48",
             "--warmup", "1", "--workers", "0"]

    def run(out, *extra):
        family.main(["train", "anime", "--core", str(tmp_path / "core"),
                     "--out", str(tmp_path / out), "--", *small, *extra])
        return torch.load(tmp_path / out / "anime" / "last.pt", weights_only=True)

    whole = run("whole")
    run("parts", "--stop-at", "2")
    parts = run("parts")
    for key, value in whole["ema"].items():
        assert torch.equal(value, parts["ema"][key]), key
    assert whole["config"]["sources"] == "drawings=1"

    # "drawings" has no val clips; both fields score the clip of "film".
    monkeypatch.setattr(evaluate_family, "FIELDS", {"anime": ("film",), "real": ("film",)})
    monkeypatch.setattr(evaluate_family, "HOLDOUT", "")
    monkeypatch.setattr(evaluate_family, "GRADES",
                        {"clean": None, "h264-32": ("h264", 32)})
    report = evaluate_family.main([
        "--data", str(data), "--out", str(tmp_path / "eval"), "--core", str(tmp_path / "core"),
        "--member", f"anime={tmp_path / 'whole' / 'anime' / 'last.pt'}", "--old", "",
        "--export", str(tmp_path / "export"), "--size", "48"])
    assert set(report["table"]["anime"]["clean"]) == {
        "core", "anime", "core+anime-0.25", "core+anime-0.5", "core+anime-0.75"}
    assert (tmp_path / "eval" / "table.md").exists()
    assert (tmp_path / "eval" / "compare-anime-h264-32.png").exists()
    assert (tmp_path / "export" / "unmixed" / "orca-sr-anime-x2.bin").exists()
    shipped = (tmp_path / "export" / "orca-sr-anime-x2.bin").exists()
    assert shipped == (report["verdict"]["anime"]["share"] is not None)


def test_adoption_rule():
    def table(**changed):
        core = {"psnr": 30.0, "ssim": 0.9, "sharp": 0.6, "flicker": 4.0, "bleed": 5.0}
        mine = {**core, **changed}
        grades = {g: {"core": core, "anime": mine} for g in evaluate_family.GRADES}
        return {"anime": grades}

    def passes(**changed):
        return evaluate_family.judge(table(**changed), "anime", "anime")[0]

    assert not passes()  # no better
    assert passes(psnr=30.2)
    assert passes(bleed=4.5)
    assert not passes(psnr=31.0, flicker=4.2)
    assert not passes(psnr=31.0, sharp=0.5)  # not by being blurrier
    assert not passes(bleed=4.0, psnr=29.5)


def test_member_settings_parse():
    for member in family.MEMBERS:
        args = train.parse(["--data", "d", "--out", "o", *family.settings(member)])
        assert args.damage == member and args.general_share == 0.3
        assert train.parse_sources(args.sources)


def test_family_notebook_compiles():
    path = evaluate_family.Path(__file__).resolve().parents[1] / "family_video_x2.ipynb"
    notebook = json.loads(path.read_text(encoding="utf-8"))
    for cell in notebook["cells"]:
        if cell["cell_type"] == "code":
            compile("".join(cell["source"]), str(path), "exec")


def test_bleeding_counts_only_colour_beside_edges():
    hr = torch.full((1, 3, 32, 32), 0.5)
    hr[..., :16] = 0.1
    assert evaluate_family.bleeding(hr, hr) == 0
    near, far = hr.clone(), hr.clone()
    near[:, 0, :, 14:18] += 0.2
    far[:, 0, :, 26:] += 0.2
    assert evaluate_family.bleeding(near, hr) > 5
    assert evaluate_family.bleeding(far, hr) == pytest.approx(0, abs=1e-3)
    assert evaluate_family.bleeding(hr, torch.full_like(hr, 0.5)) is None


FAKE = '''
import pathlib, sys
here, args = pathlib.Path(__file__).parent, sys.argv[1:]
with open(here / "calls.txt", "a") as file:
    file.write(pathlib.Path(__file__).stem + " " + " ".join(args) + "\\n")
if pathlib.Path(__file__).stem == "train":
    (pathlib.Path(args[args.index("--out") + 1]) / "last.pt").write_text("saved")
'''


def test_job_trains_both_members_then_evaluates_once(tmp_path):
    code = tmp_path / "code"
    code.mkdir()
    for name in ("train", "evaluate_family"):
        (code / f"{name}.py").write_text(FAKE)
    family.main(["job", "--core", str(tmp_path / "core.pt"), "--data", str(tmp_path / "data"),
                 "--out", str(tmp_path / "out"), "--log", str(tmp_path / "job.log"),
                 "--code", str(code), "--keep-runtime", "--", "--iters", "5"])
    lines = (code / "calls.txt").read_text().splitlines()
    assert [line.split()[0] for line in lines] == ["train", "train", "evaluate_family"]
    for line, member in zip(lines, ("anime", "real")):
        assert f"--damage {member}" in line and f"out{os.sep}{member}" in line
        assert "--init" in line and line.index("--iters 20000") < line.index("--iters 5")
    assert "--member anime=" in lines[2] and "--member real=" in lines[2]
