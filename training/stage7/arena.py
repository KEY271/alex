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
            if key in records or game["ms" if args.timed else "nodes"] != args.nodes:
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
    import itertools
    args.out.mkdir(exist_ok=True, parents=True)
    tiny = args.smoke
    args.timed = False
    args.nodes = 250 if tiny else 5000
    args.threads = 3 if tiny else 16
    args.trainer = Path("src/target/release/alex-trainer")
    opponent = Path("src/training/nnue/stage6.nnue")
    result = {}
    ranking = []
    for path in sorted(args.models.glob("*/p*.nnue")):
        name = f"{path.parent.name}-{path.stem}"
        ranking.append(match(args, name, path, opponent, 1 if tiny else 32, 2300000))
        if tiny and len(ranking) == 3:
            break
    assert len(ranking) == (3 if tiny else 15)
    ranking.sort(key=lambda r: (-r["score"], r["name"]))
    result["screen"] = ranking
    leaders = ranking[:3]
    points = {r["name"]:0. for r in leaders}
    result["league"] = []
    for a, b in itertools.combinations(leaders, 2):
        row = match(args, a["name"]+"-vs-"+b["name"], a["candidate"], b["candidate"],
                    1 if tiny else 100, 2310000)
        result["league"].append(row)
        points[a["name"]] += row["score"]
        points[b["name"]] += 1 - row["score"]
    winner = max(leaders, key=lambda r: points[r["name"]])
    result["points"] = points
    result["final"] = match(args, "final", winner["candidate"], opponent, 1 if tiny else 500, 2320000)
    args.timed = True
    args.nodes = 2 if tiny else 50
    args.trainer = Path("clock/src/target/release/alex-trainer")
    args.threads = 2 if tiny else 8
    result["timed_hybrid"] = match(args, "timed", winner["candidate"], opponent,
                                    1 if tiny else 200, 2330000)
    result["timed_hybrid"]["ms"] = args.nodes
    (args.out / "result.json").write_text(json.dumps(result, indent=2)+"\n")


if __name__=="__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("models",type=Path)
    parser.add_argument("out",type=Path)
    parser.add_argument("--smoke", action="store_true")
    run(parser.parse_args())
