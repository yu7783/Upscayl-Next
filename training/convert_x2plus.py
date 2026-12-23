"""Convert RealESRGAN_x2plus.pth to the ncnn files that upn-engine reads.

    python -I training/convert_x2plus.py RealESRGAN_x2plus.pth <out folder>

The weights are from https://github.com/xinntao/Real-ESRGAN (BSD 3-Clause,
see Real-ESRGAN_LICENSE.txt). Needs torch and numpy.
"""

import argparse
import sys
from pathlib import Path

import torch

# python -I leaves the folder of the script out of the search path.
sys.path.append(str(Path(__file__).resolve().parent))
from ncnn_export import Net  # noqa: E402

NAME = "realesrgan-x2plus"
BLOCKS = 23
FEATURES = 64
GROWTH = 32
SLOPE = "-23310=1,2.000000e-01"  # leaky ReLU after a convolution
RESIDUAL = "-23301=2,2.000000e-01,1.000000e+00"  # a * 0.2 + b


def expected_shapes():
    """Every tensor of RRDBNet x2 and its shape."""
    convs = {"conv_first": (12, FEATURES)}
    for block in range(BLOCKS):
        for dense in (1, 2, 3):
            for i in range(1, 6):
                convs[f"body.{block}.rdb{dense}.conv{i}"] = (
                    FEATURES + (i - 1) * GROWTH,
                    GROWTH if i < 5 else FEATURES,
                )
    for name in ("conv_body", "conv_up1", "conv_up2", "conv_hr"):
        convs[name] = (FEATURES, FEATURES)
    convs["conv_last"] = (FEATURES, 3)
    shapes = {}
    for name, (inputs, outputs) in convs.items():
        shapes[f"{name}.weight"] = (outputs, inputs, 3, 3)
        shapes[f"{name}.bias"] = (outputs,)
    return shapes


def load_state(path):
    # A pickle from the internet: weights_only refuses to run its code.
    checkpoint = torch.load(path, map_location="cpu", weights_only=True)
    unknown = set(checkpoint) - {"params", "params_ema"}
    if unknown:
        raise SystemExit(f"unexpected entries in the file: {sorted(unknown)}")
    key = "params_ema" if "params_ema" in checkpoint else "params"
    if key not in checkpoint:
        raise SystemExit("the file has neither params_ema nor params")
    state = checkpoint[key]

    shapes = expected_shapes()
    missing = sorted(set(shapes) - set(state))
    extra = sorted(set(state) - set(shapes))
    if missing or extra:
        raise SystemExit(f"wrong keys, missing: {missing[:5]}, unexpected: {extra[:5]}")
    for name, shape in shapes.items():
        tensor = state[name]
        if tuple(tensor.shape) != shape or not tensor.is_floating_point():
            raise SystemExit(
                f"{name}: {tuple(tensor.shape)} {tensor.dtype}, expected {shape} float"
            )
        if not torch.isfinite(tensor).all():
            raise SystemExit(f"{name}: not finite")
    return state


def build(state):
    """The same graph as synthetic::rrdb_x2(23) in upn-engine."""
    net = Net()

    def conv(key, source, leaky=False, output=None):
        weight, bias = state[f"{key}.weight"], state[f"{key}.bias"]
        activation = f"9=2 {SLOPE}" if leaky else ""
        return net.conv(key, source, weight, bias, activation, output)

    data = net.add("Input", [], output="data")
    small = net.add("PixelUnshuffle", [data], "0=2")
    first = conv("conv_first", small)
    last = first
    for block in range(BLOCKS):
        outer = last
        for dense in (1, 2, 3):
            key = f"body.{block}.rdb{dense}"
            parts = [last]
            for i in range(1, 5):
                joined = net.add("Concat", list(parts)) if i > 1 else last
                parts.append(conv(f"{key}.conv{i}", joined, leaky=True))
            detail = conv(f"{key}.conv5", net.add("Concat", list(parts)))
            last = net.add("Eltwise", [detail, last], f"0=1 {RESIDUAL}")
        last = net.add("Eltwise", [last, outer], f"0=1 {RESIDUAL}")
    last = conv("conv_body", last)
    last = net.add("BinaryOp", [first, last], "0=0")
    for key in ("conv_up1", "conv_up2"):
        last = net.add("Interp", [last], "0=1 1=2.000000e+00 2=2.000000e+00")
        last = conv(key, last, leaky=True)
    last = conv("conv_hr", last, leaky=True)
    conv("conv_last", last, output="output")
    return net


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("source", type=Path, help="RealESRGAN_x2plus.pth")
    parser.add_argument("folder", type=Path, help="where to write the model")
    args = parser.parse_args()

    net = build(load_state(args.source))
    args.folder.mkdir(parents=True, exist_ok=True)
    for path in net.save(args.folder / NAME):
        print(f"{path}: {path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
