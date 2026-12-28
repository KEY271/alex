"""Summarize self-play or paired arena JSONL, with opening-level uncertainty."""

import json
import sys
from collections import Counter, defaultdict

import numpy as np


def summarize(games):
    arena = "candidate" in games[0]
    pairs = defaultdict(dict)
    scores = []
    for game in games:
        key = game["seed"]
        color = game["candidate"] if arena else "b"
        score = game["black_score"] if color == "b" else 1 - game["black_score"]
        if color in pairs[key]:
            raise ValueError(f"Duplicate seed/color: {key}/{color}")
        pairs[key][color] = (game["moves"][:game["opening"]], score)
        scores.append(score)
    print("Candidate" if arena else "Black", "W/D/L:", *(scores.count(x) for x in (1, .5, 0)))
    print(f"Score: {np.mean(scores):.2%}")
    print("Endings:", dict(Counter(g["reason"] for g in games)))
    searched = sum(max(0, len(g["moves"]) - g["opening"]) for g in games)
    print("Fallback moves:", sum(g["fallbacks"] for g in games), "/", searched)
    if arena:
        means = []
        for pair in pairs.values():
            if pair.keys() != {"b", "w"} or pair["b"][0] != pair["w"][0]:
                raise ValueError("Missing game or mismatched openings")
            means.append((pair["b"][1] + pair["w"][1]) / 2)
        if len(means) > 1:
            margin = 1.96 * np.std(means, ddof=1) / np.sqrt(len(means))
            print(f"Approximate 95% paired interval: {np.mean(means)-margin:.2%} to {np.mean(means)+margin:.2%}")


if __name__ == "__main__":
    with open(sys.argv[1]) as f:
        summarize(list(map(json.loads, f)))
