"""Convert RealESRGAN_x2plus.pth to the ncnn files that upn-engine reads.

    python -I training/convert_x2plus.py RealESRGAN_x2plus.pth <out folder>

The weights are from https://github.com/xinntao/Real-ESRGAN (BSD 3-Clause,
see Real-ESRGAN_LICENSE.txt). Needs torch and numpy.
"""

import argparse
import struct
from collections import Counter
from pathlib import Path

import numpy as np
import torch

NAME = "realesrgan-x2plus"
BLOCKS = 23
FEATURES = 64
GROWTH = 32
SLOPE = "-23310=1,2.000000e-01"  # leaky ReLU after a convolution
RESIDUAL = "-23301=2,2.000000e-01,1.000000e+00"  # a * 0.2 + b
TAG_FP16 = 0x01306B47
FP16_MAX = 65504.0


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


class Net:
    """Layers in the order in which ncnn reads them and their weights."""

    def __init__(self, state):
        self.state = state
        self.layers = []  # (type, inputs, output, parameters)
        self.weights = bytearray()

    def add(self, kind, inputs, params="", output=None):
        output = output or f"b{len(self.layers)}"
        self.layers.append((kind, inputs, output, params))
        return output

    def conv(self, key, source, leaky=False, output=None):
        weight = self.state[f"{key}.weight"].float().numpy()
        bias = self.state[f"{key}.bias"].float().numpy()
        if np.abs(weight).max() > FP16_MAX:
            raise SystemExit(f"{key}: a weight does not fit in FP16")
        data = weight.astype("<f2").tobytes()
        self.weights += struct.pack("<I", TAG_FP16)
        self.weights += data + bytes(-len(data) % 4)
        self.weights += bias.astype("<f4").tobytes()
        params = f"0={weight.shape[0]} 1=3 4=1 5=1 6={weight.size}"
        if leaky:
            params += f" 9=2 {SLOPE}"
        return self.add("Convolution", [source], params, output)

    def param(self):
        """The .param text. ncnn lets a blob be read once, so Split copies it."""
        reads = Counter(name for _, inputs, _, _ in self.layers for name in inputs)
        copies = {}
        lines = []
        blobs = 0

        def line(kind, inputs, outputs, params):
            fields = [f"{kind:<16}", f"{f'{kind.lower()}_{len(lines)}':<20}"]
            fields += [str(len(inputs)), str(len(outputs)), *inputs, *outputs, params]
            lines.append(" ".join(fields).rstrip())

        for kind, inputs, output, params in self.layers:
            line(kind, [copies[n].pop() if n in copies else n for n in inputs],
                 [output], params)
            blobs += 1
            if reads[output] > 1:
                names = [f"{output}_split_{i}" for i in range(reads[output])]
                line("Split", [output], names, "")
                copies[output] = names[::-1]
                blobs += len(names)
        return "\n".join(["7767517", f"{len(lines)} {blobs}", *lines]) + "\n"


def build(state):
    """The same graph as synthetic::rrdb_x2(23) in upn-engine."""
    net = Net(state)
    data = net.add("Input", [], output="data")
    small = net.add("PixelUnshuffle", [data], "0=2")
    first = net.conv("conv_first", small)
    last = first
    for block in range(BLOCKS):
        outer = last
        for dense in (1, 2, 3):
            key = f"body.{block}.rdb{dense}"
            parts = [last]
            for i in range(1, 5):
                joined = net.add("Concat", list(parts)) if i > 1 else last
                parts.append(net.conv(f"{key}.conv{i}", joined, leaky=True))
            detail = net.conv(f"{key}.conv5", net.add("Concat", list(parts)))
            last = net.add("Eltwise", [detail, last], f"0=1 {RESIDUAL}")
        last = net.add("Eltwise", [last, outer], f"0=1 {RESIDUAL}")
    last = net.conv("conv_body", last)
    last = net.add("BinaryOp", [first, last], "0=0")
    for key in ("conv_up1", "conv_up2"):
        last = net.add("Interp", [last], "0=1 1=2.000000e+00 2=2.000000e+00")
        last = net.conv(key, last, leaky=True)
    last = net.conv("conv_hr", last, leaky=True)
    net.conv("conv_last", last, output="output")
    return net


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("source", type=Path, help="RealESRGAN_x2plus.pth")
    parser.add_argument("folder", type=Path, help="where to write the model")
    args = parser.parse_args()

    net = build(load_state(args.source))
    args.folder.mkdir(parents=True, exist_ok=True)
    param = args.folder / f"{NAME}.param"
    weights = args.folder / f"{NAME}.bin"
    param.write_bytes(net.param().encode("ascii"))
    weights.write_bytes(net.weights)
    for path in (param, weights):
        print(f"{path}: {path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
