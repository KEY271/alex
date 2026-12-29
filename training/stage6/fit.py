"""Train one pass over shuffled game shards, holding one shard on device."""

import argparse
import json
import math
import random
import sys
from pathlib import Path

import numpy as np
import torch
from torch.nn import functional as F

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "nnue"))
from train import Network, mirror_files, write_reference, evaluate, load
from quantized import ACTIVE, IntegerNetwork, STAGES, prepare

TEMPERATURE = 2804.173


def load_shard(path):
    """Share the decoded inputs across the seven runs and validation passes."""
    stat = path.stat()
    cache = path.with_suffix(".npz")
    key = [stat.st_size, stat.st_mtime_ns, ACTIVE]
    if cache.exists():
        with np.load(cache) as data:
            if data["source"].tolist() == key:
                return torch.from_numpy(data["x"].astype(np.int32)), torch.from_numpy(data["stats"])
    x, stats = load(path)
    temp = cache.with_suffix(".partial.npz")
    np.savez(temp, source=key, x=x.numpy().astype(np.uint16), stats=stats.numpy())
    temp.replace(cache)
    return x, stats


def objective(stats):
    _, result, score, _, _, limit = stats
    teacher = torch.sigmoid(score / TEMPERATURE)
    return torch.where(limit.bool(), teacher, (teacher + result) / 2)


def snapshot(net, x, val, path):
    net.export(path, TEMPERATURE)
    write_reference(path.with_suffix(".ref"), net, x, val, TEMPERATURE)


@torch.no_grad()
def validate(net, files, args):
    totals = np.zeros(6)
    for path in files:
        x, stats = load_shard(path)
        idx = torch.where(stats[0] == 1)[0]
        if not len(idx):
            continue
        x, stats = x[idx], stats[:, idx]
        if args.arch in ("royal", "threats"):
            x = prepare(x, args.trainer, args.arch == "threats")
        pred = evaluate(net, x.to(args.device), torch.arange(len(idx), device=args.device)).cpu()
        known = stats[5] == 0
        y = stats[1, known]
        totals += [len(idx), len(y),
                   F.binary_cross_entropy_with_logits(pred, objective(stats), reduction="sum").item(),
                   F.binary_cross_entropy_with_logits(pred[known], y, reduction="sum").item(),
                   (pred[known].sigmoid() - y).square().sum().item(),
                   F.binary_cross_entropy_with_logits(stats[4, known] / TEMPERATURE, y,
                                                      reduction="sum").item()]
    n, k, blended, outcome, mse, static = totals
    if not (n and k and np.isfinite(totals).all()):
        raise ValueError("Invalid validation set or predictions")
    return dict(validation=int(n), known=int(k), blended_ce=blended/n, outcome_ce=outcome/k,
                outcome_mse=mse/k, teacher_static_outcome_ce=static/k)


def train(args):
    files = sorted(args.rows.glob("*.jsonl"))
    if not files:
        raise ValueError("Missing training shards")
    random.Random(args.seed).shuffle(files)
    torch.manual_seed(args.seed)
    torch.set_num_threads(args.threads)
    net = (Network() if args.arch == "legacy"
           else IntegerNetwork(args.arch, args.context_scale)).to(args.device)
    opt = torch.optim.AdamW([
        {"params": [net.feature], "lr": 0.00015},
        {"params": [p for p in net.parameters() if p is not net.feature], "lr": 0.002},
    ])
    schedule = torch.optim.lr_scheduler.CosineAnnealingLR(opt, len(files), eta_min=0.00005)
    count = steps = 0
    args.out.mkdir(exist_ok=True, parents=True)
    snapshots = {math.ceil(len(files)*p/100): p for p in (25, 50, 100)}
    for i, path in enumerate(files, 1):
        x, stats = load_shard(path)
        if args.arch in ("royal", "threats"):
            x = prepare(x, args.trainer, args.arch == "threats")
        train_ids = torch.where(stats[0] == 0)[0]
        val = torch.where(stats[0] == 1)[0].to(args.device)
        x = x.to(args.device)
        target = objective(stats).to(args.device)
        perm = train_ids[torch.randperm(len(train_ids))].to(args.device)
        for idx in perm.split(args.batch_size):
            opt.zero_grad(set_to_none=True)
            inputs = x[idx]
            if args.arch in ("legacy", "wide", "pair"):
                flip = torch.rand(len(idx), 1, 1, device=args.device) < 0.5
                inputs = torch.where(flip, mirror_files(inputs), inputs)
            loss = F.binary_cross_entropy_with_logits(net(inputs), target[idx])
            if not torch.isfinite(loss):
                raise ValueError("Non-finite training loss")
            loss.backward()
            opt.step()
            steps += 1
            count += len(idx)
        schedule.step()
        if i in snapshots:
            snapshot(net, x, val, args.out / f"p{snapshots[i]:03}.nnue")
            print(f"Shard {i}/{len(files)}, {count} positions, {steps} steps", flush=True)
        del x
    result = validate(net, files, args)
    result.update(train=count, steps=steps, arch=args.arch, device=args.device,
                  context_scale=args.context_scale, seed=args.seed)
    print(json.dumps(result))
    (args.out / "metrics.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("rows", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--arch", choices=["legacy", *STAGES], required=True)
    parser.add_argument("--device", choices=["cpu", "cuda"], default="cuda")
    parser.add_argument("--trainer", type=Path, default=Path("src/target/release/alex-trainer"))
    parser.add_argument("--seed", type=int, default=49)
    parser.add_argument("--context-scale", type=float, default=1.)
    parser.add_argument("--batch-size", type=int, default=8192)
    parser.add_argument("--threads", type=int, default=6)
    train(parser.parse_args())
