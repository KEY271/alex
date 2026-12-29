"""Screen on common openings and reserve a separate match for the winner."""

import argparse
import json
import subprocess
from pathlib import Path

import numpy as np


def match(args, name, candidate, opponent, pairs, seed):
    path = args.out / f"{name}.jsonl"
    if not path.exists():
        temp = path.with_suffix(".partial")
        with temp.open("w") as f:
            subprocess.run([args.trainer, "arena", str(pairs), str(args.nodes), str(seed),
                            str(args.threads), candidate, opponent], stdout=f, check=True)
        temp.rename(path)
    records = {}
    with path.open() as stream:
        for line in stream:
            game = json.loads(line)
            key = (game["seed"], game["candidate"])
            if key in records or game["nodes"] != args.nodes:
                raise ValueError(f"Invalid match data in {path}")
            records[key] = game
    if len(records) != 2 * pairs:
        raise ValueError(f"Incomplete match {path}")
    scores = []
    for i in range(seed, seed + pairs):
        black, white = (records[i, c] for c in ("b", "w"))
        if black["moves"][:8] != white["moves"][:8]:
            raise ValueError("Opening mismatch")
        scores.extend([black["black_score"], 1 - white["black_score"]])
    means = np.array(scores).reshape(-1, 2).mean(1)
    # An exact randomization test flips each opening pair's centered score.
    dist = np.array([1.])
    for shift in np.abs((means - .5) * 4).astype(int):
        dist = (np.pad(dist, (0, 2*shift)) + np.pad(dist, (2*shift, 0))) / 2
    obs = abs(round((means - .5).sum()*4))
    p = dist[np.abs(np.arange(len(dist))-len(dist)//2) >= obs].sum()
    result = dict(name=name, candidate=str(candidate), opponent=str(opponent), pairs=pairs,
                  wdl=[scores.count(v) for v in (1, .5, 0)], score=float(means.mean()),
                  paired_p=float(p))
    if pairs > 1:
        result["approx_margin95"] = 1.96 * means.std(ddof=1) / np.sqrt(pairs)
    print(json.dumps(result), flush=True)
    return result


def run(args):
    args.out.mkdir(exist_ok=True)
    ranked = []
    for path in sorted(args.models.glob("*/p*.nnue")):
        name = f"{path.parent.name}-{path.stem}"
        ranked.append(match(args, name, path, args.opponent, args.screen, 1200000))
    if not ranked:
        raise ValueError("No candidates")
    ranked.sort(key=lambda row: (-row["score"], row["name"]))
    final = match(args, "final", ranked[0]["candidate"], args.opponent, args.pairs, 1210000)
    result = dict(screen=ranked, final=final)
    if args.controls:
        # Compare the best checkpoint per architecture with its prior small-data model.
        controls = []
        for model in sorted(args.controls.glob("*-full.nnue")):
            arch = model.name.removesuffix("-full.nnue")
            chosen = next((r for r in ranked if r["name"].rsplit("-", 1)[0] == arch), None)
            if chosen:
                controls.append(match(args, f"old-{arch}", chosen["candidate"], model,
                                      args.control_pairs, 1220000))
        result["controls"] = controls
    (args.out / "result.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("models", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--trainer", type=Path, default=Path("src/target/release/alex-trainer"))
    p.add_argument("--opponent", type=Path, default=Path("src/training/nnue/stage5.nnue"))
    p.add_argument("--controls", type=Path)
    p.add_argument("--screen", type=int, default=32)
    p.add_argument("--pairs", type=int, default=250)
    p.add_argument("--control-pairs", type=int, default=64)
    p.add_argument("--nodes", type=int, default=5000)
    p.add_argument("--threads", type=int, default=16)
    run(p.parse_args())
