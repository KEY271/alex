# NNUE experiments

The trainer supports two experimental networks, [stage 1](../training/nnue/stage1.nnue) and [stage 2](../training/nnue/stage2.nnue). The regular CLI and GUI continue to use the original evaluation. Loading a network in Rust only requires the engine crate.

## Reproduce the runs

The recorded experiments used fourfold repetition with no penalty for perpetual check. New games use the [threefold rule](rules.md#end-of-the-game), so regenerate the pilot games for a new run under the current rules.

Run these commands from the repository root. Training uses CPU PyTorch and NumPy. These runs used PyTorch 2.16.0 and NumPy 2.5.3 on arm64 macOS. Use separate seeds for training and evaluation. Keep intermediate data outside version control. Cleaning the Cargo target directory removes the generated data.

```sh
cargo build --release --locked -p alex-trainer
trainer=target/release/alex-trainer
out=target/nnue
mkdir -p "$out" target/pilot

# Stage 1 reuses the original pilot games. Regenerate only if missing.
if [ ! -s target/pilot/games.jsonl ]; then
    "$trainer" selfplay 1000 5000 10000 6 > target/pilot/games.jsonl
fi
"$trainer" label target/pilot/games.jsonl 20000 7 > "$out/pilot.jsonl"

# Stage 2 uses new games. Each seed is independent of the worker count.
"$trainer" generate 10000 5000 40000 8 > "$out/games.jsonl"
"$trainer" label "$out/games.jsonl" 20000 8 > "$out/rows.jsonl"
python training/report.py "$out/games.jsonl"

# Fit independent networks. The loader sorts games by seed.
for stage in stage1 stage2; do
    data=rows
    if [ "$stage" = stage1 ]; then data=pilot; fi
    python training/nnue/train.py "$out/$data.jsonl" "$out/$stage.nnue" \
        --mirror --feature-lr 0.00015 --check "$out/$stage.ref"
    "$trainer" check "$out/$stage.nnue" "$out/$stage.ref"
    "$trainer" arena 250 5000 60000 6 "$out/$stage.nnue" > "$out/$stage.arena.jsonl"
    python training/report.py "$out/$stage.arena.jsonl"
done
```

For a direct comparison, pass two model paths to `arena`. The first is the candidate. Either may be an NNUE file or an original JSON array of 19 weights. Omitting the opponent selects the default classical evaluation.

```sh
target/release/alex-trainer arena 250 5000 61000 6 \
    training/nnue/stage2.nnue training/nnue/stage1.nnue > target/nnue/direct.jsonl
python training/report.py target/nnue/direct.jsonl
```

## Games and targets

- The [pilot](training.md) and paired arena use eight uniformly random opening plies. Each arena seed plays both colors. Every match search has the same node limit and transposition table size. These tests measure performance at equal node budgets.
- Stage 2 uses the classical engine and a 5,000-node budget per searched move. The first four plies are uniformly random. Plies 5–16 sample the top four moves. Plies 17–40 sample the top three with probability 0.1. Other plies use the best move. The opening sampler uses the last completed MultiPV iteration. It discards moves more than 200 points behind the best and weights the rest by the exponential of their score difference divided by 100. The game record includes the zero-based indices of sampled plies.
- No legal move loses. In these experiments, four occurrences of a position drew. Games stop after 300 plies. If the budget expires before depth one, the trainer records a fallback and picks the best static successor.
- The labeler checks the legality of every move. It skips the initial uniform opening, repeated positions within a game, checks and positions that fail the pilot's quietness test. The original engine searches each retained position with 20,000 nodes. Missing iterations and forced wins or losses are excluded and counted.
- Each JSONL record holds the seed, Black's score, end reason, teacher budget, exclusion counts and rows. Each row contains the Black-to-move flag, teacher score, completed depth, baseline static score and two sparse index lists. Scores are relative to the player to move.
- Validation uses seeds divisible by five. Training samples positions equally. The target averages the actual result in the moving player's perspective and the sigmoid of the teacher score divided by 2804.173, the temperature from the pilot. Drawn repetitions score 0.5. For games stopped at 300 plies the target uses only the teacher prediction.
- The optimizer minimizes binary cross-entropy with AdamW and a cosine learning-rate schedule for up to 24 epochs. Stop after five epochs without improvement and export the best validation checkpoint. Both views receive the same random file reflection on half of the training examples. The feature learning rate is 0.00015 and the remaining learning rate starts at 0.002. The batch size is 2,048. The seed is 42.

## Representation and inference

The two views share an embedding with 1,478 rows and 128 columns. Each view sees its own army moving up the board. White rotates the board by 180 degrees.

| Indices | Features |
|---|---|
| 0–1279 | Own then opposing pieces, in L H K P G N R A B C order, 64 squares each |
| 1280–1343 | Own then opposing hand counts, unary encoding with capacities 8, 8, 4, 4, 4, 4 for L H G N R A |
| 1344–1471 | Own then opposing crown square |
| 1472–1477 | Own then opposing transfer count, three states each |

The first layer sums the active rows and adds a bias. Training includes a shared term for each piece class and each kind of piece in hand, folded into the embedding on export. Concatenate the side-to-move view first. The remaining layers have 256 → 32 → 32 → 1 units with activations clipped to [0, 1] before each linear map. Multiply the output logit by the temperature to recover engine score units.

Files start with the eight bytes `ALXNNUE1`, followed by the scale, embedding, first bias and each dense weight matrix and bias in order. All numbers are little-endian float32. Matrices store a contiguous output row for each input. Rust uses search-local active sets for each color and updates the first-layer sums for changed indices only. The sums use float64 to limit drift across moves and undo. The `check` command compares unrounded predictions against up to 256 PyTorch references with an absolute tolerance of 0.05 engine points.

## Measured results

Stage 2 took about 62 minutes for generation and labeling in 20 batches of 500, including contention with the stage 1 experiments. The games ended with 3,897 Black wins, 3,417 White wins, 1,468 repetitions and 1,218 move limits. There were 31,894 static fallbacks in 1,722,377 searched moves.

| Measure | Stage 1 | Stage 2 |
|---|---:|---:|
| Games | 1,000 | 10,000 |
| Excluded forced results / unfinished searches | 566 / 154 | 5,723 / 1,892 |
| Retained positions | 76,937 | 826,320 |
| Training positions | 61,422 | 662,171 |
| Validation positions | 15,515 | 164,149 |
| Mean completed teacher depth | 2.785 | 2.809 |
| Selected epoch | 2 | 1 |
| Classical blended cross-entropy | 0.629469 | 0.625223 |
| NNUE blended cross-entropy | 0.631739 | 0.622083 |
| Classical outcome cross-entropy | 0.617361 | 0.612598 |
| NNUE outcome cross-entropy | 0.612161 | 0.594529 |

The outcome metric excludes move limits. Validation sets differ between stages. Game-level splitting allows some transpositions across sets. In stage 2, 818 validation rows shared their side and active inputs with training rows. Each exported model passed 256 cross-language predictions with a maximum absolute error below 0.002 points. Run `python -B -m unittest discover -s training/nnue` for the data and network tests.

An initial stage 1 trial without reflection and with a feature learning rate of 0.0008 overfit after one epoch (validation cross-entropy 0.640929, match score 20.5%). The two saved networks use reflection and a smaller feature learning rate. Both are trained from scratch.

### Paired matches

Each comparison used 250 opening pairs, 5,000 nodes per searched move and the trainer's repetition and 300-ply limits. Intervals use the standard error across pairs. The first two rows used seeds 60000–60249. The last row used 61000–61249.

| Candidate | Opponent | W / D / L | Score | Approximate 95% interval |
|---|---|---|---:|---:|
| Stage 1 | Classical | 165 / 231 / 104 | 56.1% | 53.01–59.19% |
| Stage 2 | Classical | 301 / 160 / 39 | 76.2% | 73.48–78.92% |
| Stage 2 | Stage 1 | 175 / 309 / 16 | 65.9% | 63.75–68.05% |

In the direct match, 230 games repeated and 79 reached the ply limit. The training games and arena games have different opening policies. Differences between stages include both data quantity and opening selection.

A separate single-worker timing sample used 659 positions taken every eight plies after the opening in the first 32 pilot games by seed, staggering the starting offset by game index modulo eight. Both engines searched each position with 5,000 nodes, alternating which model went first by game. Mean search time was 2.39 ms for classical and 5.03 ms for stage 2. Equal-time playing strength remains unmeasured.
