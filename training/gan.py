"""The discriminator of the fine-tuning stage: a small U-Net that says for every
pixel of a frame whether it looks like an original. It is trained from scratch on
our own data, so no pretrained weights and their licences come in."""

import torch
from torch import nn
from torch.nn import functional as F
from torch.nn.utils.parametrizations import spectral_norm


def leaky(x):
    return F.leaky_relu(x, 0.2)


def down(inputs, outputs):
    return spectral_norm(nn.Conv2d(inputs, outputs, 4, 2, 1, bias=False))


def same(inputs, outputs):
    return spectral_norm(nn.Conv2d(inputs, outputs, 3, 1, 1, bias=False))


def enlarge(x):
    return F.interpolate(x, scale_factor=2, mode="bilinear", align_corners=False)


class Discriminator(nn.Module):
    """As in Real-ESRGAN, but narrower. Sides must be multiples of 8."""

    def __init__(self, ch=32):
        super().__init__()
        self.first = nn.Conv2d(3, ch, 3, 1, 1)
        self.down1 = down(ch, ch * 2)
        self.down2 = down(ch * 2, ch * 4)
        self.down3 = down(ch * 4, ch * 8)
        self.up3 = same(ch * 8, ch * 4)
        self.up2 = same(ch * 4, ch * 2)
        self.up1 = same(ch * 2, ch)
        self.body1 = same(ch, ch)
        self.body2 = same(ch, ch)
        self.last = nn.Conv2d(ch, 1, 3, 1, 1)

    def forward(self, x):
        """(N, 3, H, W) in 0..1 -> (N, 1, H, W) scores and the encoder's features."""
        x0 = leaky(self.first(x - 0.5))
        x1 = leaky(self.down1(x0))
        x2 = leaky(self.down2(x1))
        x3 = leaky(self.down3(x2))
        y = leaky(self.up3(enlarge(x3))) + x2
        y = leaky(self.up2(enlarge(y))) + x1
        y = leaky(self.up1(enlarge(y))) + x0
        y = leaky(self.body2(leaky(self.body1(y))))
        return self.last(y), [x0, x1, x2, x3]


def discriminator_loss(real, fake):
    """Hinge: scores beyond 1 and -1 are not pushed further, which keeps it calm."""
    return F.relu(1 - real).mean() + F.relu(1 + fake).mean()


def generator_loss(fake):
    return -fake.mean()


def feature_loss(fake, real):
    """How differently the discriminator sees the output and the original."""
    parts = [F.l1_loss(a.float(), b.float().detach()) for a, b in zip(fake, real)]
    return torch.stack(parts).mean()
