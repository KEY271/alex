"""Train and export the small, two-perspective Alex network."""

import argparse
import json
import math
import struct
import time
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from quantized import IntegerNetwork, STAGES, prepare

INPUTS = 1478
ACTIVE = 40  # 32 pieces, four loose arrows, two crowns, two transfer counters
BATCH = 2048


def mirror_files(x):
    """Flip files on both boards and both crowns, preserving hand/count features."""
    square = (x < 1280) | ((x >= 1344) & (x < 1472))
    return torch.where(square, x ^ 7, x)


class Network(nn.Module):
    def __init__(self):
        super().__init__()
        # Train a common term for each piece class in addition to the
        # square-specific residual. Fold the terms together at export.
        groups = [i // 64 for i in range(1280)]
        for side in range(2):
            for kind, count in enumerate([8, 8, 4, 4, 4, 4]):
                groups.extend([20 + 6 * side + kind] * count)
        self.register_buffer("groups", torch.tensor(groups))
        self.common = nn.Parameter(torch.randn(32, 128) * 0.01)
        self.feature = nn.Parameter(torch.randn(INPUTS, 128) * 0.01)
        self.bias = nn.Parameter(torch.zeros(128))
        self.layers = nn.ModuleList([nn.Linear(256, 32), nn.Linear(32, 32), nn.Linear(32, 1)])

    def embedding(self):
        common = F.pad(self.common[self.groups], (0, 0, 0, INPUTS - len(self.groups)))
        return self.feature + common

    def forward(self, x):
        weights = F.pad(self.embedding(), (0, 0, 0, 1))
        h = F.embedding_bag(x.flatten(0, 1), weights, mode="sum", padding_idx=INPUTS)
        h = (h + self.bias).reshape(-1, 256)
        for layer in self.layers:
            h = layer(h.clamp(0, 1))
        return h.flatten()

    @torch.no_grad()
    def export(self, path, temperature):
        with path.open("wb") as f:
            f.write(struct.pack("<8sf", b"ALXNNUE1", temperature))
            tensors = [self.embedding(), self.bias]
            for layer in self.layers:
                tensors.extend([layer.weight.T, layer.bias])
            for t in tensors:
                if not torch.isfinite(t).all():
                    raise ValueError("Non-finite parameter")
                f.write(t.cpu().numpy().astype("<f4").tobytes())


def load(path):
    # Keep only file offsets until the exact number of positions is known.
    games = {}
    count = 0
    with path.open("rb") as f:
        while True:
            offset = f.tell()
            line = f.readline()
            if not line:
                break
            game = json.loads(line)
            seed = game["seed"]
            if seed in games:
                raise ValueError(f"Duplicate game seed {seed}")
            games[seed] = offset
            count += len(game["rows"])
        x = np.full((count, 2, ACTIVE), INPUTS, dtype=np.int32)
        stats = np.empty((count, 6), dtype=np.float32)
        i = 0
        for seed, offset in sorted(games.items()):
            f.seek(offset)
            game = json.loads(f.readline())
            limit = game["reason"] == "limit"
            for black, score, depth, static, us, them in game["rows"]:
                x[i, 0, :len(us)] = us
                x[i, 1, :len(them)] = them
                result = game["score"] if black else 1 - game["score"]
                stats[i] = seed % 5 == 0, result, score, depth, static, limit
                i += 1
    print(f"{len(games)} games, {count} positions, mean teacher depth {stats[:,3].mean():.3f}")
    return torch.from_numpy(x), torch.from_numpy(stats).T


@torch.no_grad()
def evaluate(net, x, ids):
    return torch.cat([net(x[idx]) for idx in ids.split(BATCH)])


def write_reference(path, net, x, val, temperature):
    ids = val[::max(1, len(val) // 256)][:256]
    with path.open("w") as out:
        for pair, value in zip(x[ids, :, :ACTIVE].tolist(), (evaluate(net, x, ids) * temperature).tolist()):
            inputs = [[i for i in view if i != INPUTS] for view in pair]
            print(json.dumps([*inputs, value]), file=out)


def train(args, dataset=None):
    if args.checkpoint_dir:
        args.checkpoint_dir.mkdir(parents=True, exist_ok=False)
    torch.manual_seed(args.seed)
    torch.set_num_threads(args.threads)
    device = torch.device(args.device)
    x, stats = training_data(args.dataset, args) if dataset is None else dataset
    # Split on the host before transferring the data to the accelerator.
    valid, limit = stats[0], stats[5]
    train = torch.where(valid == 0)[0].to(device)
    val = torch.where(valid == 1)[0].to(device)
    test_result = torch.where((valid == 1) & (limit == 0))[0].to(device)
    x = x.to(device)
    _, result, score, _, static, limit = stats.to(device)
    print(f"Device {device}, batch size {args.batch_size}", flush=True)
    if not len(train) or not len(test_result):
        raise ValueError("Need training games and held-out games with known results")
    print(f"Train {len(train)}, validation {len(val)}, known validation results {len(test_result)}")
    # Keep the same evaluation units across runs. Timeouts carry no WDL label.
    temperature = args.temperature
    teacher = torch.sigmoid(score / temperature)
    y = torch.where(limit.bool(), teacher, torch.lerp(result, teacher, args.mix))
    net = (Network() if args.arch == "legacy"
           else IntegerNetwork(args.arch, args.context_scale)).to(device)
    opt = torch.optim.AdamW([
        {"params": [net.feature], "lr": args.feature_lr},
        {"params": [p for p in net.parameters() if p is not net.feature], "lr": 0.002}
    ])
    schedule = torch.optim.lr_scheduler.CosineAnnealingLR(opt, args.epochs, eta_min=0.00005)
    best, best_epoch = math.inf, 0
    for epoch in range(1, args.epochs + 1):
        start = time.perf_counter()
        for idx in train[torch.randperm(len(train), device=device)].split(args.batch_size):
            opt.zero_grad(set_to_none=True)
            inputs = x[idx]
            if args.mirror and args.arch in ("legacy", "wide", "pair"):
                flip = torch.rand(len(idx), 1, 1, device=device) < 0.5
                inputs = torch.where(flip, mirror_files(inputs), inputs)
            loss = F.binary_cross_entropy_with_logits(net(inputs), y[idx])
            loss.backward()
            opt.step()
        schedule.step()
        pred = evaluate(net, x, val)
        ce = F.binary_cross_entropy_with_logits(pred, y[val]).item()
        if not math.isfinite(ce):
            raise ValueError("Non-finite validation loss")
        elapsed = time.perf_counter() - start
        print(f"epoch {epoch:2}  validation CE {ce:.7f}  {elapsed:.3f}s", flush=True)
        if args.checkpoint_dir:
            path = args.checkpoint_dir / f"epoch-{epoch:02}.nnue"
            net.export(path, temperature)
            if args.check:
                write_reference(path.with_suffix(".ref"), net, x, val, temperature)
        if ce < best:
            best = ce
            best_epoch = epoch
            state = {k: v.clone() for k, v in net.state_dict().items()}
        if epoch - best_epoch >= 5:
            break
    net.load_state_dict(state)
    net.export(args.output, temperature)
    print(f"Selected epoch {best_epoch}, blended validation CE {best:.7f}")
    for name, pred in [("baseline", static / temperature), ("teacher", score / temperature),
                       ("network", evaluate(net, x, torch.arange(len(x), device=device)))]:
        ce = F.binary_cross_entropy_with_logits(pred[test_result], result[test_result])
        mse = F.mse_loss(pred[test_result].sigmoid(), result[test_result])
        blended = F.binary_cross_entropy_with_logits(pred[val], y[val])
        print(f"{name}: blended CE {blended:.7f}, outcome CE {ce:.7f}, outcome MSE {mse:.7f}")
    if args.check:
        write_reference(args.check, net, x, val, temperature)


def architecture_args(parser):
    parser.add_argument("--trainer", type=Path, default=Path("target/release/alex-trainer"))
    parser.add_argument("--context-scale", type=float, default=1.0,
                        help="Scale bucket and relative embeddings before quantization")
    parser.add_argument("--arch", choices=["legacy", *STAGES], default="legacy")


def training_data(path, args):
    x, stats = load(path)
    if args.arch in ("royal", "threats"):
        x = prepare(x, args.trainer, args.arch == "threats")
    return x, stats


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("output", type=Path)
    architecture_args(parser)
    parser.add_argument("--device", choices=["cpu", "cuda"], default="cpu",
                        help="Use cuda for ROCm and NVIDIA GPUs")
    parser.add_argument("--batch-size", type=int, default=BATCH)
    parser.add_argument("--epochs", type=int, default=24)
    parser.add_argument("--threads", type=int, default=2)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--temperature", type=float, default=2804.173)
    parser.add_argument("--mix", type=float, default=0.5)
    parser.add_argument("--mirror", action="store_true", help="Randomly reflect training positions")
    parser.add_argument("--feature-lr", type=float, default=0.0008)
    parser.add_argument("--check", type=Path, help="Save reference predictions for Rust")
    parser.add_argument("--checkpoint-dir", type=Path,
                        help="Save each epoch and optional references in a new directory")
    args = parser.parse_args(argv)
    if (not 0 <= args.context_scale <= 1 or not 0 <= args.mix <= 1
            or args.batch_size < 1 or args.epochs < 1 or args.threads < 1
            or not 0 < args.temperature < math.inf or not 0 < args.feature_lr < math.inf):
        parser.error("Invalid training parameters")
    return args


if __name__ == "__main__":
    train(parse_args())
