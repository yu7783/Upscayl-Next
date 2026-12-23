"""The networks: the small video model and the teacher."""

import torch
from torch import nn
from torch.nn import functional as F


class Compact(nn.Module):
    """SRVGGNetCompact, the same graph as synthetic::compact in upn-engine."""

    def __init__(self, ch=40, depth=8, scale=2):
        super().__init__()
        self.scale = scale
        body = [nn.Conv2d(3, ch, 3, 1, 1)]
        for _ in range(depth):
            body += [nn.PReLU(ch, init=0.1), nn.Conv2d(ch, ch, 3, 1, 1)]
        body += [nn.PReLU(ch, init=0.1), nn.Conv2d(ch, 3 * scale * scale, 3, 1, 1)]
        self.body = nn.ModuleList(body)
        # Start close to the enlarged input, so training only has to add detail.
        with torch.no_grad():
            body[-1].weight *= 0.1
            body[-1].bias.zero_()

    def forward(self, x):
        y = x
        for layer in self.body:
            y = layer(y)
        base = F.interpolate(x, scale_factor=self.scale, mode="nearest")
        return F.pixel_shuffle(y, self.scale) + base


def conv(inputs, outputs):
    return nn.Conv2d(inputs, outputs, 3, 1, 1)


def leaky(x):
    return F.leaky_relu(x, 0.2)


class DenseBlock(nn.Module):
    def __init__(self):
        super().__init__()
        for i in range(1, 6):
            setattr(self, f"conv{i}", conv(64 + (i - 1) * 32, 32 if i < 5 else 64))

    def forward(self, x):
        parts = [x]
        for layer in (self.conv1, self.conv2, self.conv3, self.conv4):
            parts.append(leaky(layer(torch.cat(parts, 1))))
        return self.conv5(torch.cat(parts, 1)) * 0.2 + x


class Block(nn.Module):
    def __init__(self):
        super().__init__()
        self.rdb1, self.rdb2, self.rdb3 = DenseBlock(), DenseBlock(), DenseBlock()

    def forward(self, x):
        return self.rdb3(self.rdb2(self.rdb1(x))) * 0.2 + x


class Teacher(nn.Module):
    """RRDBNet x2 as in RealESRGAN_x2plus (BSD 3-Clause). Needs even sizes."""

    def __init__(self):
        super().__init__()
        self.conv_first = conv(12, 64)
        self.body = nn.Sequential(*[Block() for _ in range(23)])
        self.conv_body = conv(64, 64)
        self.conv_up1 = conv(64, 64)
        self.conv_up2 = conv(64, 64)
        self.conv_hr = conv(64, 64)
        self.conv_last = conv(64, 3)

    def forward(self, x):
        first = self.conv_first(F.pixel_unshuffle(x, 2))
        y = first + self.conv_body(self.body(first))
        for layer in (self.conv_up1, self.conv_up2):
            y = leaky(layer(F.interpolate(y, scale_factor=2, mode="nearest")))
        return self.conv_last(leaky(self.conv_hr(y)))
