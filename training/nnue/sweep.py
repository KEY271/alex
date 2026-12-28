"""Train independent NNUE models in a single process, retaining every epoch."""

import argparse
from contextlib import redirect_stdout
from pathlib import Path

from train import load, parse_args, train


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--seeds", type=int, nargs="+", required=True)
    parser.add_argument("--device", choices=["cpu", "cuda"], default="cpu")
    args = parser.parse_args()
    root = args.directory
    root.mkdir(parents=True, exist_ok=True)
    dataset = load(args.dataset)
    for seed in args.seeds:
        print(f"Training seed {seed}", flush=True)
        run = parse_args([
            str(args.dataset), str(root / f"{seed}.nnue"), "--seed", str(seed),
            "--device", args.device, "--mirror", "--feature-lr", "0.00015",
            "--check", str(root / f"{seed}.ref"), "--checkpoint-dir", str(root / str(seed)),
        ])
        with (root / f"{seed}.log").open("x") as log, redirect_stdout(log):
            train(run, dataset)


if __name__ == "__main__":
    main()
