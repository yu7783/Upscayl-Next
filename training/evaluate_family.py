"""Decide which members of the Orca SR family are shipped.

    python training/evaluate_family.py --data DATA --out OUT/eval --core core.pt \
        --member anime=OUT/anime/last.pt --member real=OUT/real/last.pt [--export FOLDER]

Every method is scored on two fields, on clips that no member trained on:
`anime` (val/sita and the held-out clips of family.HOLDOUT) and `real`
(val/reds_val, val/pd12m_val), clean and after several codecs. The methods are
the old model, the core model, each member alone and mixed with the core model,
and anime and real mixed half and half.

PSNR, SSIM, sharp and flicker as in evaluate.py. bleed is the mean error of Cb
and Cr beside edges of the original, in steps of 0..255: lower is better.

The rule (means over the compressed inputs of the member's own field, against
the core model): a member, at some mixing share, is shipped if it is better
(PSNR +0.1 dB or bleed -3 %) and no worse in anything: PSNR -0.05 dB, SSIM
-0.002, sharp -5 %, bleed +1 %, flicker +0.5 % at most, flicker at most +2 % on
every single input, and clean PSNR -0.2 dB at most.
"""

import argparse
import json
import sys
from pathlib import Path

import torch
from torch.nn import functional as F

sys.path.append(str(Path(__file__).resolve().parent))
import evaluate  # noqa: E402
import ncnn_model  # noqa: E402
from blend import blend, load  # noqa: E402
from degrade import find_h264  # noqa: E402
from degrade_members import compress  # noqa: E402
from family import HOLDOUT, MEMBERS  # noqa: E402
from model import Compact  # noqa: E402
from ncnn_export import write_model  # noqa: E402
from train import chroma, find_items, held_out, source_of  # noqa: E402

SHARES = (0.25, 0.5, 0.75, 1.0)
GRADES = {"clean": None, "h264-23": ("h264", 23), "h264-32": ("h264", 32),
          "h264-37": ("h264", 37), "hevc-32": ("hevc", 32), "vp9-48": ("vp9", 48),
          "mpeg2-8": ("mpeg2", 8)}
FIELDS = {"anime": ("sita",), "real": ("reds_val", "pd12m_val")}
KEYS = ("psnr", "ssim", "sharp", "flicker", "bleed")


def bleeding(out, hr):
    """(T, 3, H, W): colour error within two pixels of an edge of the original."""
    near = F.max_pool2d(evaluate.edges(hr), 5, 1, 2)  # edges() drops the border
    near = (near > 0.2).float()
    if not near.any():
        return None
    error = (chroma(out) - chroma(hr)).abs()[..., 1:-1, 1:-1].mean(1, keepdim=True)
    return float((error * near).sum() / near.sum()) * 255


def clips_of(data, limit):
    """field -> source -> clips. Only what no member trained on."""
    val = find_items(data / "val")
    fields = {
        field: [p for p in val if source_of(p, data / "val") in sources]
        for field, sources in FIELDS.items()
    }
    train = data / "train"
    present = [n for n in HOLDOUT.split(",") if n and (train / n).is_dir()]
    if present:
        fields["anime"] += held_out(find_items(train), train, present)[1]
    found = {}
    for field, items in fields.items():
        groups = {}
        for paths in items:
            groups.setdefault(Path(paths[0]).parent.parent.name, []).append(paths)
        found[field] = {
            name: evaluate.spread(group, min(limit, len(group)))
            for name, group in groups.items()
        }
    return found


def make_input(hr, grade, backend):
    lr = evaluate.half_size(hr)
    if GRADES[grade] is not None:
        lr = compress(backend, lr, *GRADES[grade], "medium")
    return torch.from_numpy(lr).permute(0, 3, 1, 2).to(hr.device).float() / 255


def model_of(checkpoint, device):
    config = checkpoint["config"]
    model = Compact(config["ch"], config["depth"])
    model.load_state_dict(checkpoint["ema"])
    return model.eval().to(device)


def mixtures(core, members):
    """name -> checkpoint."""
    made = {"core": core}
    for name, member in members.items():
        for share in SHARES:
            label = name if share == 1 else f"core+{name}-{share}"
            made[label] = blend(core, member, share)
    if len(members) == 2:
        first, second = members
        made[f"{first}+{second}-0.5"] = blend(members[first], members[second], 0.5)
    return made


def judge(table, label, field):
    """(passes, the differences to core) of one method on one field."""
    squeezed = [g for g in GRADES if GRADES[g] is not None]

    def over(method, key):
        return evaluate.mean([table[field][g][method][key] for g in squeezed])

    gain = {}
    for key in KEYS:
        mine, core = over(label, key), over("core", key)
        if mine is None or core is None:
            mine = core = 0.0
        relative = key in ("sharp", "flicker", "bleed")
        gain[key] = (mine / core - 1 if core else 0.0) if relative else mine - core
    gain["flicker_worst"] = max(
        (table[field][g][label]["flicker"] / table[field][g]["core"]["flicker"] - 1
         for g in GRADES
         if table[field][g][label]["flicker"] and table[field][g]["core"]["flicker"]),
        default=0.0)
    clean = table[field]["clean"]
    gain["clean_psnr"] = clean[label]["psnr"] - clean["core"]["psnr"]
    better = gain["psnr"] >= 0.1 or gain["bleed"] <= -0.03
    no_worse = (gain["psnr"] >= -0.05 and gain["ssim"] >= -0.002 and gain["sharp"] >= -0.05
                and gain["bleed"] <= 0.01 and gain["flicker"] <= 0.005
                and gain["flicker_worst"] <= 0.02 and gain["clean_psnr"] >= -0.2)
    return better and no_worse, gain


def decide(table, members):
    """member -> the share to ship (None: not shipped) and the numbers."""
    verdict = {}
    for name in members:
        tried = {}
        for share in SHARES:
            label = name if share == 1 else f"core+{name}-{share}"
            passes, gain = judge(table, label, name)
            tried[share] = {"passes": passes, "label": label, **gain}
        passing = [s for s in SHARES if tried[s]["passes"]]
        best = max(passing, key=lambda s: tried[s]["psnr"]) if passing else None
        verdict[name] = {"share": best, "shares": tried}
        if "real" in members and "anime" in members:
            other = next(f for f in FIELDS if f != name)
            verdict[name]["other_field"] = judge(table, name, other)[1]
    return verdict


def markdown(table, verdict, counts):
    lines = ["# Orca SR evaluation", "", f"Clips per field and source: {counts}", ""]
    for field, grades in table.items():
        for grade, methods in grades.items():
            lines += [f"## {field}, {grade}", "", "| method | " + " | ".join(KEYS) + " |",
                      "| --- |" + " --- |" * len(KEYS)]
            for method, row in methods.items():
                cells = ["-" if row[k] is None else f"{row[k]:.4f}" if k == "ssim"
                         else f"{row[k]:.3f}" for k in KEYS]
                lines.append(f"| {method} | " + " | ".join(cells) + " |")
            lines.append("")
    lines += ["## Verdict", ""]
    for name, entry in verdict.items():
        share = entry["share"]
        lines.append(f"- {name}: " + ("not shipped" if share is None
                                      else f"shipped at share {share}"))
        for tried, gain in entry["shares"].items():
            lines.append(
                f"  - {tried}: PSNR {gain['psnr']:+.2f} dB, bleed {gain['bleed']:+.1%}, "
                f"sharp {gain['sharp']:+.1%}, flicker {gain['flicker']:+.1%} "
                f"(worst {gain['flicker_worst']:+.1%}), clean {gain['clean_psnr']:+.2f} dB"
                f"{', passes' if gain['passes'] else ''}")
        if "other_field" in entry:
            other = entry["other_field"]
            lines.append(f"  - alone on the other field: PSNR {other['psnr']:+.2f} dB, "
                         f"bleed {other['bleed']:+.1%}, flicker {other['flicker']:+.1%}")
    return "\n".join(lines) + "\n"


@torch.no_grad()
def main(argv=None):
    models = Path(__file__).resolve().parents[1] / "models"
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    add = parser.add_argument
    add("--data", type=Path, required=True)
    add("--out", type=Path, required=True)
    add("--core", type=Path, required=True, help="core .pt, or a shipped model's prefix")
    add("--member", action="append", default=[], metavar="NAME=last.pt")
    add("--old", default=str(models / "realesr-animevideov3-x2"),
        help="prefix of the older model; empty to leave it out")
    add("--export", type=Path, help="write the ncnn files of the family there")
    add("--limit", type=int, default=20, help="clips per source at most")
    add("--frames", type=int, default=5)
    add("--size", type=int, default=512)
    args = parser.parse_args(argv)

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    backend = find_h264()
    core = (load(args.core) if args.core.suffix == ".pt"
            else ncnn_model.checkpoint(args.core))
    members = {}
    for text in args.member:
        name, _, path = text.partition("=")
        if name not in MEMBERS or not path:
            parser.error(f"--member {text}: use anime=FILE or real=FILE")
        members[name] = load(path)
    made = mixtures(core, members)
    methods = {}
    if args.old:
        methods["animevideov3"] = ncnn_model.Ncnn(args.old).eval().to(device)
    methods.update({name: model_of(c, device) for name, c in made.items()})
    shown = [n for n in ("animevideov3", "core", *(f"core+{m}-0.5" for m in members),
                         *members) if n in methods]

    args.out.mkdir(parents=True, exist_ok=True)
    fields = clips_of(args.data, args.limit)
    counts = {f: {s: len(c) for s, c in groups.items()} for f, groups in fields.items()}
    table = {}
    for field, groups in fields.items():
        if not groups:
            raise SystemExit(f"no clips for the {field} field under {args.data}")
        table[field] = {}
        for grade in GRADES:
            scores = {m: {} for m in methods}
            rows = []
            for source, clips in groups.items():
                for number, paths in enumerate(clips):
                    hr = evaluate.load_clip(paths, args.frames, args.size, device)
                    lr = make_input(hr, grade, backend)
                    pictured = {}
                    for name, model in methods.items():
                        out = evaluate.eight_bit(torch.cat(
                            [evaluate.upscale(model, frame[None]) for frame in lr]))
                        scores[name].setdefault(source, []).append({
                            "psnr": evaluate.mean([evaluate.psnr(a, b) for a, b in zip(out, hr)]),
                            "ssim": evaluate.mean(
                                [evaluate.ssim(a[None], b[None]) for a, b in zip(out, hr)]),
                            "sharp": evaluate.sharpness(out, hr),
                            "flicker": evaluate.flicker(out, hr),
                            "bleed": bleeding(out, hr),
                        })
                        pictured[name] = out[0]
                    if number == len(clips) // 2:
                        small = F.interpolate(lr[:1], scale_factor=2, mode="nearest")[0]
                        rows.append([small, *(pictured[n] for n in shown), hr[0]])
            evaluate.picture(rows, ["input", *shown, "original"],
                             args.out / f"compare-{field}-{grade}.png")
            table[field][grade] = {
                name: {
                    key: evaluate.mean([evaluate.mean([r[key] for r in part])
                                        for part in by_source.values()])
                    for key in KEYS}
                for name, by_source in scores.items()}
            print(f"{field} {grade}: " + ", ".join(
                f"{n} {table[field][grade][n]['psnr']:.2f}" for n in shown), flush=True)

    verdict = decide(table, members)
    steps = {name: c.get("step") for name, c in members.items()}
    report = {"table": table, "verdict": verdict, "clips": counts, "steps": steps}
    (args.out / "metrics.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    text = markdown(table, verdict, counts)
    (args.out / "table.md").write_text(text, encoding="utf-8")
    print(text[text.index("## Verdict"):], flush=True)

    if args.export:
        config = core["config"]
        write = lambda checkpoint, name: write_model(  # noqa: E731
            checkpoint["ema"], args.export / name, config["ch"], config["depth"])
        write(core, "orca-sr-core-x2")
        for name, member in members.items():
            write(member, f"unmixed/orca-sr-{name}-x2")
            share = verdict[name]["share"]
            if share is not None:
                write(blend(core, member, share), f"orca-sr-{name}-x2")
    return report


if __name__ == "__main__":
    main()
