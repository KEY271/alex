"""Train independent NNUE models in a single process, retaining every epoch."""

import argparse
from contextlib import redirect_stdout
from pathlib import Path

from train import architecture_args, parse_args, train, training_data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--seeds", type=int, nargs="+", required=True)
    parser.add_argument("--device", choices=["cpu", "cuda"], default="cpu")
    architecture_args(parser)
    args = parser.parse_args()
    root = args.directory
    root.mkdir(parents=True, exist_ok=True)
    dataset = training_data(args.dataset, args)
    for seed in args.seeds:
        print(f"Training seed {seed}", flush=True)
        run = parse_args([
            str(args.dataset), str(root / f"{seed}.nnue"), "--seed", str(seed),
            "--arch", args.arch, "--context-scale", str(args.context_scale),
            "--device", args.device, "--mirror", "--feature-lr", "0.00015",
            "--check", str(root / f"{seed}.ref"), "--checkpoint-dir", str(root / str(seed)),
        ])
        with (root / f"{seed}.log").open("x") as log, redirect_stdout(log):
            train(run, dataset)


if __name__ == "__main__":
    main()
