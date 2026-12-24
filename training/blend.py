"""Mix two checkpoints of the same shape, to choose the strength after training.

    python training/blend.py BASE.pt SHARP.pt --share 0.5 --out OUT.pt

The averaged weights are mixed linearly, `share` of SHARP and the rest of BASE.
evaluate.py and ncnn_export.py take OUT.pt like any last.pt.
"""

import argparse
from pathlib import Path

import torch


def load(path):
    return torch.load(path, map_location="cpu", weights_only=True)


def blend(base, sharp, share):
    """Two checkpoints -> one with only what a finished model needs."""
    shape = {key: base["config"][key] for key in ("ch", "depth")}
    other = {key: sharp["config"][key] for key in shape}
    if shape != other:
        raise SystemExit(f"not the same model: {shape} and {other}")
    mixed = {name: (1 - share) * value + share * sharp["ema"][name]
             for name, value in base["ema"].items()}
    return {"ema": mixed, "config": shape}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("base", type=Path)
    parser.add_argument("sharp", type=Path)
    parser.add_argument("--share", type=float, required=True, help="of SHARP, 0 to 1")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)
    if not 0 <= args.share <= 1:
        parser.error("--share must be from 0 to 1")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    torch.save(blend(load(args.base), load(args.sharp), args.share), args.out)
    print(f"wrote {args.out}")


if __name__ == "__main__":
    main()
