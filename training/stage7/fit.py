"""Stage 7: calibrate on training games, train three mixtures and export quantized checkpoints."""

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
    """Share the decoded inputs across the three runs and validation passes."""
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


def objective(stats, temperature, mix):
    _, result, score, _, _, limit = stats
    teacher = torch.sigmoid(score / temperature)
    return torch.where(limit.bool(), teacher, teacher * mix + result * (1 - mix))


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
                   F.binary_cross_entropy_with_logits(pred, objective(stats, args.temperature, args.mix), reduction="sum").item(),
                   F.binary_cross_entropy_with_logits(pred[known], y, reduction="sum").item(),
                   (pred[known].sigmoid() - y).square().sum().item(),
                   F.binary_cross_entropy_with_logits(stats[4, known] / args.temperature, y,
                                                      reduction="sum").item()]
    n, k, blended, outcome, mse, static = totals
    if not (n and k and np.isfinite(totals).all()):
        raise ValueError("Invalid validation set or predictions")
    return dict(validation=int(n), known=int(k), blended_ce=blended/n, outcome_ce=outcome/k,
                outcome_mse=mse/k, teacher_static_outcome_ce=static/k)



def calibrate(files, dest):
    counts = np.zeros((2, 40001))
    wins = np.zeros_like(counts)
    values = np.arange(-20000, 20001)
    for path in files:
        _, stats = load_shard(path)
        split, result, score, _, _, limit = stats.numpy()
        for k in (0, 1):
            ok = (limit == 0) & (split == k)
            idx = score[ok].astype(np.int64) + 20000
            counts[k] += np.bincount(idx, minlength=len(values))
            wins[k] += np.bincount(idx, weights=result[ok], minlength=len(values))
    if min(counts.sum(1)) == 0:
        raise ValueError("Empty calibration sample")
    lo, hi = 100., 20000.
    for _ in range(48):
        t = (lo + hi) / 2
        if np.sum(values * (counts[0] / (1 + np.exp(-values / t)) - wins[0])) > 0:
            lo = t
        else:
            hi = t
    def loss(t):
        x = values / t
        return float((counts[1] * np.logaddexp(0, x) - wins[1] * x).sum() / counts[1].sum())
    report = dict(temperature=t, export_scale=TEMPERATURE, positions=counts.sum(1).tolist(),
                  validation_ce=loss(t), baseline_ce=loss(TEMPERATURE))
    print(json.dumps(report), flush=True)
    dest.write_text(json.dumps(report, indent=2))


def train(args, files):
    torch.manual_seed(args.seed)
    rng = random.Random(args.seed)
    net = IntegerNetwork("threats", 1.).to(args.device)
    opt = torch.optim.AdamW([
        {"params": [net.feature], "lr": 0.00015},
        {"params": [p for p in net.parameters() if p is not net.feature], "lr": 0.002},
    ])
    length = len(files)
    schedule = torch.optim.lr_scheduler.CosineAnnealingLR(opt, 4 * length, eta_min=0.00005)
    args.out.mkdir(parents=True, exist_ok=True)
    count = steps = 0
    for epoch in range(4):
        order = list(files)
        rng.shuffle(order)
        for i, path in enumerate(order, 1):
            x, stats = load_shard(path)
            x = prepare(x, args.trainer, True).to(args.device)
            ids = torch.where(stats[0] == 0)[0]
            target = objective(stats, args.temperature, args.mix).to(args.device)
            for idx in ids[torch.randperm(len(ids))].to(args.device).split(args.batch_size):
                opt.zero_grad(set_to_none=True)
                loss = F.binary_cross_entropy_with_logits(net(x[idx]), target[idx])
                if not torch.isfinite(loss):
                    raise ValueError("Non-finite training loss")
                loss.backward()
                opt.step()
                count += len(idx)
                steps += 1
            schedule.step()
            if i == length or (epoch == 0 and 2*i == length):
                progress = 100 * epoch + round(100 * i / length)
                val = torch.where(stats[0] == 1)[0].to(args.device)
                snapshot(net, x, val, args.out / f"p{progress:03}.nnue")
            print(f"epoch {epoch+1} shard {i}/{length} samples {count} steps {steps}", flush=True)
            del x
    result = validate(net, files, args)
    result.update(train=count, steps=steps, arch=args.arch, device=args.device, mix=args.mix,
                  temperature=args.temperature, export_scale=TEMPERATURE, seed=args.seed)
    print(json.dumps(result))
    (args.out / "metrics.json").write_text(json.dumps(result, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("rows", type=Path)
    parser.add_argument("calibration", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--mix", type=float, choices=[.25, .5, .75])
    parser.add_argument("--trainer", type=Path, default=Path("src/target/release/alex-trainer"))
    parser.add_argument("--batch-size", type=int, default=8192)
    parser.add_argument("--device", choices=["cuda", "cpu"], default="cuda")
    parser.set_defaults(seed=49, arch="threats")
    args = parser.parse_args()
    torch.set_num_threads(6)
    files = sorted(args.rows.glob("*.jsonl"))
    if not args.out:
        calibrate(files, args.calibration)
    else:
        args.temperature = json.loads(args.calibration.read_text())["temperature"]
        if args.device == "cuda":
            print(torch.cuda.get_device_name(), flush=True)
        train(args, files)
