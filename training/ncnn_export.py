"""Write ncnn .param/.bin files that upn-engine reads.

    python training/ncnn_export.py OUT/last.pt <folder>/<name>
"""

import argparse
import struct
from collections import Counter
from pathlib import Path

import numpy as np

TAG_FP16 = 0x01306B47
FP16_MAX = 65504.0


def checked(name, tensor):
    """A float32 array, refused if the engine could not use it in FP16."""
    array = tensor.detach().cpu().float().numpy()
    if not np.isfinite(array).all():
        raise ValueError(f"{name}: not finite")
    if np.abs(array).max() > FP16_MAX:
        raise ValueError(f"{name}: a value does not fit in FP16")
    return array


def conv_bytes(name, weight, bias):
    """Tag, FP16 weights padded to four bytes, FP32 bias."""
    data = checked(f"{name}.weight", weight).astype("<f2").tobytes()
    tail = checked(f"{name}.bias", bias).astype("<f4").tobytes()
    return struct.pack("<I", TAG_FP16) + data + bytes(-len(data) % 4) + tail


def prelu_bytes(name, slope):
    """PReLU slopes have no tag."""
    return checked(f"{name}.weight", slope).astype("<f4").tobytes()


class Net:
    """Layers in the order in which ncnn reads them and their weights."""

    def __init__(self):
        self.layers = []  # (type, inputs, output, parameters)
        self.weights = bytearray()

    def add(self, kind, inputs, params="", output=None):
        output = output or f"b{len(self.layers)}"
        self.layers.append((kind, inputs, output, params))
        return output

    def conv(self, name, source, weight, bias, activation="", output=None):
        """A 3x3 convolution. `activation` is appended to the parameters."""
        if tuple(weight.shape[2:]) != (3, 3):
            raise ValueError(f"{name}: only 3x3 convolutions")
        self.weights += conv_bytes(name, weight, bias)
        params = f"0={weight.shape[0]} 1=3 4=1 5=1 6={weight.numel()}"
        if activation:
            params += f" {activation}"
        return self.add("Convolution", [source], params, output)

    def prelu(self, name, source, slope):
        self.weights += prelu_bytes(name, slope)
        return self.add("PReLU", [source], f"0={slope.numel()}")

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

    def save(self, path_prefix):
        """Write <path_prefix>.param and <path_prefix>.bin."""
        param = Path(f"{path_prefix}.param")
        weights = Path(f"{path_prefix}.bin")
        param.parent.mkdir(parents=True, exist_ok=True)
        param.write_bytes(self.param().encode("ascii"))
        weights.write_bytes(self.weights)
        return param, weights


def write_model(state, path_prefix, ch, depth, scale=2):
    """Write the state dict of model.Compact, the graph of synthetic::compact."""
    # Conv at even places of `body`, PReLU between them.
    last = 2 * depth + 2
    shapes = {}
    for i in range(0, last + 1, 2):
        inputs = 3 if i == 0 else ch
        outputs = 3 * scale * scale if i == last else ch
        shapes[f"body.{i}.weight"] = (outputs, inputs, 3, 3)
        shapes[f"body.{i}.bias"] = (outputs,)
        if i < last:
            shapes[f"body.{i + 1}.weight"] = (ch,)
    found = {name: tuple(tensor.shape) for name, tensor in state.items()}
    if found != shapes:
        wrong = sorted(set(found.items()) ^ set(shapes.items()))[:4]
        raise ValueError(f"not a {ch} channel, {depth} layer x{scale} model: {wrong}")

    net = Net()
    data = net.add("Input", [], output="data")
    blob = data
    for i in range(0, last + 1, 2):
        key = f"body.{i}"
        blob = net.conv(key, blob, state[f"{key}.weight"], state[f"{key}.bias"])
        if i < last:
            blob = net.prelu(f"body.{i + 1}", blob, state[f"body.{i + 1}.weight"])
    detail = net.add("PixelShuffle", [blob], f"0={scale}")
    factor = f"{float(scale):.6e}"
    base = net.add("Interp", [data], f"0=1 1={factor} 2={factor}")
    net.add("BinaryOp", [detail, base], "0=0", output="output")
    return net.save(path_prefix)


def main():
    import torch

    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("checkpoint", type=Path, help="last.pt of train.py")
    parser.add_argument("prefix", help="writes <prefix>.param and <prefix>.bin")
    args = parser.parse_args()

    checkpoint = torch.load(args.checkpoint, map_location="cpu", weights_only=True)
    config = checkpoint["config"]
    # The averaged weights are the ones to ship.
    paths = write_model(checkpoint["ema"], args.prefix, config["ch"], config["depth"])
    for path in paths:
        print(f"{path}: {path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
