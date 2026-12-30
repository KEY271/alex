#!/usr/bin/env bash
# Run from the repository root. Keep both trainer variants outside the checkout.
set -euo pipefail
run=${1:?Specify a new experiment directory}
mkdir "$run"
mkdir "$run/src"
git archive 974f936 Cargo.toml Cargo.lock crates training/nnue | tar -x -C "$run/src"
cp -R training/stage7 "$run/src/training/"
cp training/stage7/{env,generate,production,timed}.sh "$run/"
patch -d "$run/src" -p1 < training/stage7/teacher.patch
