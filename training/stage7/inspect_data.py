"""Check shard provenance and measure crown coverage in training games only."""

import argparse
import json
from collections import Counter
from pathlib import Path

import numpy as np


def check_mixed(game):
    rows = game["rows"]
    deep = set(game["deep_rows"])
    if (game["nodes"] != 5000 or game["retry_nodes"] != 20000
            or game.get("startpos") != "cngkpgnc/llhhhhll/8/8/8/8/LLHHHHLL/CNGPKGNC b - 0 0"
            or not len(deep) <= game["retries"] <= 128
            or sorted(deep) != game["deep_rows"] or not deep.issubset(range(len(rows)))
            or any(row[2] < 2 and i not in deep for i, row in enumerate(rows))):
        raise ValueError(f"Invalid mixed labels at {game['seed']}")


def inspect(paths, production=False, mixed=False, fast=False):
    seen = set()
    starts = set()
    games = Counter()
    positions = Counter()
    ranks = np.zeros(8, dtype=np.int64)
    bucket_seen = np.zeros(8 * 1344, dtype=np.int64)
    relative_seen = np.zeros(20 * 225, dtype=np.int64)
    for shard, path in enumerate(paths):
        views = []
        with path.open() as stream:
            for line in stream:
                game = json.loads(line)
                starts.add(game.get("startpos"))
                if len(starts) > 1:
                    raise ValueError("Mixed starting positions in training data")
                seed = game["seed"]
                if seed in seen:
                    raise ValueError(f"Duplicate game {seed}")
                seen.add(seed)
                if fast and (game["nodes"] != 2000 or "retry_nodes" in game
                             or game.get("startpos") != "cngkpgnc/llhhhhll/8/8/8/8/LLHHHHLL/CNGPKGNC b - 0 0"):
                    raise ValueError(f"Invalid fast labels at {seed}")
                if mixed:
                    check_mixed(game)
                    positions["retries"] += game["retries"]
                    positions["deep"] += len(game["deep_rows"])
                if production:
                    if (not 0 <= seed - 2100000 - 1000 * shard < 1000
                            or game["teacher"] != "stage6" or game["profile"] != [0,1,2,3,4,5,0,1,2,3,4,5,0,1,4,5,0,5,5,5][seed // 5 % 20]
                            or (not mixed and not fast and (game["nodes"] != 20000 or "retry_nodes" in game))
                            or len(game["rows"]) > 128):
                        raise ValueError(f"Unexpected game metadata at {seed}")
                if seed % 5 == 0:
                    games["validation"] += 1
                    positions["validation"] += len(game["rows"])
                    continue
                games["train"] += 1
                positions["train"] += len(game["rows"])
                games[f'profile_{game.get("profile", "original")}'] += 1
                advanced = False
                for row in game["rows"]:
                    for view in row[4:6]:
                        c = next(i - 1344 for i in view if 1344 <= i < 1408)
                        ranks[c // 8] += 1
                        advanced |= c >= 32
                        views.append((view, c, games["train"]))
                games["advanced"] += int(advanced)
        if not views:
            continue
        start = 0
        while start < len(views):
            # Keep each game in one chunk so repeated features count once.
            end = min(start + 20000, len(views))
            while end < len(views) and views[end][2] == views[end - 1][2]:
                end += 1
            chunk = views[start:end]
            start = end
            x = np.full((len(chunk), max(len(v) for v, _, _ in chunk)), 1478, dtype=np.int32)
            for i, (v, _, _) in enumerate(chunk):
                x[i, :len(v)] = v
            c = np.array([c for _, c, _ in chunk])[:, None]
            ids = np.array([game for _, _, game in chunk])
            flip = (c % 8 >= 4) * 7
            c ^= flip
            x = np.where(x < 1280, x ^ flip, x)
            file, rank = c % 8, c // 8
            b = np.where(rank == 0, file, np.where(rank == 1, 4 + file // 2, np.where(rank < 4, 6, 7)))
            rel = (x // 64) * 225 + (x % 64 // 8 + 7 - rank) * 15 + x % 8 + 7 - file
            for table, idx, mask in [(bucket_seen, b * 1344 + x, x < 1344),
                                     (relative_seen, rel, x < 1280)]:
                row, col = np.nonzero(mask)
                keys = np.unique(ids[row] * len(table) + idx[row, col])
                table += np.bincount(keys % len(table), minlength=len(table))
        print(path, len(seen), positions, flush=True)
    if production and (len(seen) != 100000 or games["train"] != 80000):
        raise ValueError("Incomplete Stage 7 dataset")
    if not ranks.sum():
        raise ValueError("No training positions")
    result = dict(games=dict(games), positions=dict(positions), crown_ranks=ranks.tolist(),
                  first_rank_fraction=ranks[0] / ranks.sum(),
                  advanced_game_fraction=games["advanced"] / games["train"])
    for name, table in [("buckets", bucket_seen), ("relative", relative_seen)]:
        result[f"observed_{name}"] = int(np.count_nonzero(table))
        result[f"rare_{name}"] = int(np.count_nonzero((table > 0) & (table < 10)))
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("rows", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--production", action="store_true")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--mixed", action="store_true")
    mode.add_argument("--fast", action="store_true")
    args = parser.parse_args()
    files = sorted(args.rows.glob("*.jsonl")) if args.rows.is_dir() else [args.rows]
    result = inspect(files, args.production, args.mixed, args.fast)
    args.output.write_text(json.dumps(result, indent=2) + "\n")
    print(result)
