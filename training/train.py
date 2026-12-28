"""Fit Alex's 19 evaluation parameters from 'alex-trainer extract' output."""

import argparse
import json
from pathlib import Path

import numpy as np
from scipy.optimize import minimize, minimize_scalar
from scipy.special import expit


def coefficients(w):
    """Expand the two multipliers before scoring the 29 statistics."""
    multiple = w[12] / 1024
    return np.r_[
        w[:10] * (1 - w[17] / 1024),
        w[:10],
        w[10], w[10] * multiple, w[11], w[11] * multiple,
        w[13:17], w[18],
    ]


def load(path):
    with path.open() as f:
        default = np.array(json.loads(next(f))["default"], dtype=float)
        games = sorted(map(json.loads, f), key=lambda g: g["seed"])
    if len({g["seed"] for g in games}) != len(games):
        raise ValueError("Expected one game per opening seed")
    sizes = np.array([len(g["rows"]) for g in games])
    rows = [row for g in games for row in g["rows"]]
    valid = np.array([g["seed"] % 5 == 0 for g in games])
    keep = sizes > 0
    print(f"Games: train={sum(keep & ~valid)} validation={sum(keep & valid)} empty={sum(~keep)}")
    if not (any(keep & valid) and any(keep & ~valid)):
        raise ValueError("Need both training and validation games")
    return (
        default,
        np.array([r[2] for r in rows]),
        np.array([r[:2] for r in rows]),
        np.repeat([g["score"] for g in games], sizes),
        np.repeat(valid, sizes),
        np.repeat(1 / sizes.clip(min=1), sizes),
    )


def loss(logits, y, mass):
    return np.average(np.logaddexp(0, logits) - y * logits, weights=mass)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("features", type=Path)
    parser.add_argument("output", type=Path, nargs="?", help="Omit to compare exact Rust scores")
    args = parser.parse_args()
    base, x, exact, y, valid, mass = load(args.features)
    train = ~valid
    print(f"Positions: train={sum(train)} validation={sum(valid)}")
    result = minimize_scalar(
        lambda t: loss(exact[train, 0] / t, y[train], mass[train]),
        bounds=(10, 10000), method="bounded",
    )
    if not result.success:
        raise RuntimeError(result.message)
    temperature = result.x
    print(f"Temperature: {temperature:.3f}")
    candidate = exact[:, 1]
    if args.output:
        # Regularize relative changes around the hand-written model.
        features = np.ascontiguousarray(x[train] / temperature)
        labels, weights = y[train], mass[train]

        def objective(ratio):
            logits = features @ coefficients(base * ratio)
            return loss(logits, labels, weights) + 0.001 * np.sum((ratio - 1) ** 2)

        bounds = [(0.1, 3.0)] * len(base)
        bounds[17] = (0, 3.0)
        fit = minimize(objective, np.ones_like(base), method="L-BFGS-B", bounds=bounds)
        if not fit.success:
            raise RuntimeError(fit.message)
        w = np.rint(fit.x * base).astype(int)
        args.output.write_text(json.dumps(w.tolist()) + "\n")
        candidate = x @ coefficients(w)
        print(f"Rounded weights: {w.tolist()} (smooth scoring)")
    for name, scores in [("baseline", exact[:, 0]), ("candidate", candidate)]:
        pred = scores[valid] / temperature
        ce = loss(pred, y[valid], mass[valid])
        mse = np.average((expit(pred) - y[valid]) ** 2, weights=mass[valid])
        print(f"{name} validation: cross_entropy={ce:.6f} mse={mse:.6f}")


if __name__ == "__main__":
    main()
