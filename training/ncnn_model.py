"""Read the ncnn models that the app ships, to start from them and to compare
with them. Only the layers that Compact x2 and realesr-animevideov3 use.

    python training/ncnn_model.py models/orca-sr-core-x2 core.pt
"""

import argparse
import struct
from pathlib import Path

import numpy as np
import torch
from torch.nn import functional as F

from model import Compact
from ncnn_export import TAG_FP16

RESIZE = {1: "nearest", 2: "bilinear", 3: "bicubic"}


def read(prefix):
    """[(type, inputs, outputs, parameters, weights)] of <prefix>.param and .bin."""
    lines = Path(f"{prefix}.param").read_text(encoding="ascii").split("\n")
    data = Path(f"{prefix}.bin").read_bytes()
    at = 0

    def take(count, kind):
        nonlocal at
        size = count * (2 if kind == "<f2" else 4)
        array = np.frombuffer(data, kind, count, at).astype(np.float32)
        at += size + (-size % 4)
        return torch.from_numpy(array)

    layers = []
    for line in filter(None, lines[2:]):
        fields = line.split()
        kind, inputs, outputs = fields[0], int(fields[2]), int(fields[3])
        names = fields[4 : 4 + inputs + outputs]
        params = dict(f.split("=") for f in fields[4 + inputs + outputs :])
        params = {int(k): float(v) for k, v in params.items()}
        weights = ()
        if kind == "Convolution":
            out, size, count = int(params[0]), int(params[1]), int(params[6])
            (tag,) = struct.unpack_from("<I", data, at)
            at += 4
            if tag not in (TAG_FP16, 0):
                raise ValueError(f"{prefix}: unknown weight storage {tag:#x}")
            weight = take(count, "<f2" if tag == TAG_FP16 else "<f4")
            weights = (weight.reshape(out, -1, size, size), take(out, "<f4"))
        elif kind == "PReLU":
            weights = (take(int(params[0]), "<f4"),)
        layers.append((kind, names[:inputs], names[inputs:], params, weights))
    if at != len(data):
        raise ValueError(f"{prefix}: {len(data) - at} bytes of the .bin are left over")
    return layers


class Ncnn(torch.nn.Module):
    """Runs the graph on (N, 3, H, W)."""

    def __init__(self, prefix):
        super().__init__()
        self.layers = read(prefix)
        # Only says how many mirrored pixels evaluate.upscale adds.
        self.body = [None] * sum(layer[0] != "Split" for layer in self.layers)
        self.scale = 2

    def forward(self, x):
        blobs = {}
        for kind, inputs, outputs, params, weights in self.layers:
            a = [blobs[name] for name in inputs]
            if kind == "Input":
                y = x
            elif kind == "Split":
                y = a[0]
            elif kind == "Convolution":
                weight, bias = (w.to(x.device, x.dtype) for w in weights)
                y = F.conv2d(a[0], weight, bias, padding=weight.shape[-1] // 2)
            elif kind == "PReLU":
                y = F.prelu(a[0], weights[0].to(x.device, x.dtype))
            elif kind == "PixelShuffle":
                y = F.pixel_shuffle(a[0], int(params[0]))
            elif kind == "Interp":
                mode = RESIZE[int(params[0])]
                y = F.interpolate(a[0], scale_factor=(params[1], params[2]), mode=mode,
                                  align_corners=None if mode == "nearest" else False)
            elif kind == "BinaryOp" and int(params.get(0, 0)) == 0:
                y = a[0] + a[1]
            else:
                raise ValueError(f"unknown layer {kind}")
            for name in outputs:
                blobs[name] = y
        return blobs["output" if "output" in blobs else outputs[0]]


def checkpoint(prefix):
    """A shipped Compact model as what train.py --init and blend.py read."""
    layers = read(prefix)
    weights = [layer[4] for layer in layers if layer[0] in ("Convolution", "PReLU")]
    ch, depth = weights[0][0].shape[0], (len(weights) - 3) // 2
    state = {}
    for i, values in enumerate(weights):
        state[f"body.{i}.weight"] = values[0].clone()
        if len(values) > 1:
            state[f"body.{i}.bias"] = values[1].clone()
    Compact(ch, depth).load_state_dict(state)  # refuses another graph
    return {"ema": state, "config": {"ch": ch, "depth": depth}}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("prefix", help="of <prefix>.param and <prefix>.bin")
    parser.add_argument("out", type=Path)
    args = parser.parse_args(argv)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    torch.save(checkpoint(args.prefix), args.out)
    print(f"wrote {args.out}")


if __name__ == "__main__":
    main()
