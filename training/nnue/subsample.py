"""Sample fixed numbers of labeled positions without changing the game split."""

import argparse
import json
import random
from pathlib import Path


def subsample(source, output, train, validation, seed):
    games = {}
    totals = [0, 0]
    with source.open("rb") as data:
        while True:
            offset = data.tell()
            line = data.readline()
            if not line:
                break
            game = json.loads(line)
            key = game["seed"]
            if key in games:
                raise ValueError(f"Duplicate game seed {key}")
            games[key] = offset
            totals[key % 5 == 0] += len(game["rows"])

        rng = random.Random(seed)
        # Sampling indices in seed order makes the result independent of worker scheduling.
        selected = [set(rng.sample(range(total), count))
                    for total, count in zip(totals, (train, validation))]
        print(f"Available positions: {totals[0]} training, {totals[1]} validation")
        indices = [0, 0]
        with output.open("x") as out:
            for key, offset in sorted(games.items()):
                data.seek(offset)
                game = json.loads(data.readline())
                split = key % 5 == 0
                start = indices[split]
                indices[split] += len(game["rows"])
                game["rows"] = [row for i, row in enumerate(game["rows"], start)
                                if i in selected[split]]
                print(json.dumps(game, separators=(",", ":")), file=out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--train", type=int, required=True)
    parser.add_argument("--validation", type=int, required=True)
    parser.add_argument("--seed", type=int, default=42)
    args = parser.parse_args()
    subsample(args.source, args.output, args.train, args.validation, args.seed)
