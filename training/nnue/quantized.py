"""Integer NNUE training with straight-through rounding and exact export."""

import struct

import torch
from torch import nn
from torch.nn import functional as F

FT = 512
Q = 4096
DENSE = 256 * 255
STAGES = ["wide", "pair", "crown"]
CROWN_ROWS = 1478 + 8 * 1344 + 20 * 225


def crown_features(x):
    """Share absolute, bucket and exact relative terms across both views."""
    crown = torch.where((x >= 1344) & (x < 1408), x - 1344, 0).sum(-1, keepdim=True)
    flip = (crown % 8 >= 4) * 7
    c = crown ^ flip
    x = torch.where((x < 1280) | ((x >= 1344) & (x < 1472)), x ^ flip, x)
    file, rank = c % 8, c // 8
    bucket = torch.where(rank == 0, file, torch.where(
        rank == 1, 4 + file // 2, torch.where(rank < 4, 6, 7)))
    kp = 1478 + bucket * 1344 + x
    delta = (x % 64 // 8 + 7 - rank) * 15 + x % 8 + 7 - file
    relative = 1478 + 8 * 1344 + (x // 64) * 225 + delta
    return torch.cat([torch.where(x < 1478, x, CROWN_ROWS),
                      torch.where(x < 1344, kp, CROWN_ROWS),
                      torch.where(x < 1280, relative, CROWN_ROWS)], dim=-1)


def rounded(x):
    return x + (x.round() - x).detach()


def weight(x, scale, limit):
    return rounded((scale * x).clamp(-limit, limit))


def activation(x, scale):
    x = x.clamp(0, 255 * scale)
    y = (x + scale / 2) // scale
    return x / scale + (y - x / scale).detach()


def pair(x):
    a, b = x.chunk(2, dim=-1)
    return activation(a * b, 255)


def nonlinear(x):
    h = activation(x, 256)
    return torch.cat([h, activation(h * h, 255)], dim=-1)


class IntegerNetwork(nn.Module):
    def __init__(self, stage):
        super().__init__()
        self.stage = STAGES.index(stage)
        self.feature = nn.Parameter(torch.randn(CROWN_ROWS if self.stage >= 2 else 1478, FT) * 0.01)
        self.common = nn.Parameter(torch.randn(32, FT) * 0.01)
        groups = [i // 64 for i in range(1280)]
        for side in range(2):
            for kind, count in enumerate([8, 8, 4, 4, 4, 4]):
                groups.extend([20 + side * 6 + kind] * count)
        self.register_buffer("groups", torch.tensor(groups))
        self.bias = nn.Parameter(torch.zeros(FT))
        inputs, hidden, outputs = (512, 64, 128) if self.stage else (1024, 32, 32)
        self.layers = nn.ModuleList([nn.Linear(inputs, 32), nn.Linear(hidden, 32),
                                     nn.Linear(outputs, 1)])

    def embedding(self):
        return weight(self.feature + F.pad(self.common[self.groups], (0, 0, 0, len(self.feature) - 1344)), Q, 32767)

    def dense(self, i, x):
        layer = self.layers[i]
        w = weight(layer.weight, 256, 127)
        b = weight(layer.bias, DENSE, 1 << 27)
        return F.linear(x, w, b)

    def forward(self, x):
        if self.stage >= 2:
            x = crown_features(x)
        w = self.embedding()
        sums = F.embedding_bag(x.flatten(0, 1), F.pad(w, (0, 0, 0, 1)), mode="sum",
                               padding_idx=len(w)) + weight(self.bias, Q, 32767)
        h = activation(sums.clamp(0, Q) * 255, Q)
        if self.stage:
            z = self.dense(0, pair(h).reshape(-1, FT))
            a = nonlinear(z)
            b = nonlinear(self.dense(1, a))
            skip = z[:, 30] - z[:, 31]
            return (self.dense(2, torch.cat([a, b], 1)).flatten() + skip) / DENSE
        h = h.reshape(-1, FT * 2)
        for i in range(2):
            h = activation(self.dense(i, h), 256)
        return self.dense(2, h).flatten() / DENSE

    @torch.no_grad()
    def export(self, path, temperature):
        with path.open("wb") as f:
            def write(x, dtype):
                if not torch.isfinite(x).all():
                    raise ValueError("Non-finite parameter")
                f.write(x.cpu().numpy().astype(dtype).tobytes())

            f.write(struct.pack("<8sIf", b"ALXNNUE2", self.stage, temperature))
            write(self.embedding(), "<i2")
            write(weight(self.bias, Q, 32767), "<i2")
            for layer in self.layers:
                write(weight(layer.weight.T, 256, 127), "i1")
                write(weight(layer.bias, DENSE, 1 << 27), "<i4")
