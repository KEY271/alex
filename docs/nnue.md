# NNUE experiments

See [integer NNUE experiments](nnue-v2.md) for the staged training options and match results.

The CLI and GUI use the embedded [Stage 5 network](../training/nnue/stage5.nnue) with a classical endgame adjustment. The trainer uses raw Stage 5 for `generate`, [`diverse`](nnue-v2.md#stage-6-experiment) and `label`. Only games with a diversity profile use the 128-position sampling limit. The original pilot's `selfplay` command and the default arena opponent use classical evaluation. Loading a network in Rust only requires the engine crate.

## Starting positions and compatibility

Stages 1–5 and the interrupted Stage 6 run used one arrow per archer.
New games start with two arrows per archer. Keep the old results as
one-arrow baselines. Use a fresh output directory for two-arrow experiments.
New trainer games and labels include the starting MFEN in `startpos`.
When replaying trainer games without that field, Alex uses the historical
one-arrow position. Changing the starting MFEN of an existing game would
invalidate its positions and labels.

The embedded Stage 5 weights are unchanged. Both network formats retain
their original feature indices. Each view now allows 44 active features,
including up to eight loose arrows. The existing unary hand features still
saturate at four arrows per side. The board and move generator track all
eight arrows. Rebuild the trainer before using the updated Python scripts.

## Hybrid evaluation

When the network saturates, different continuations can receive identical scores. Timed search and the GUI graph use [the same adjustment](../crates/alex/src/eval.rs) to distinguish progress against the trailing side's crown. The raw NNUE score determines the leader and the weight. The weight is zero through an absolute score of 4,000 and rises linearly to one at 6,000. These thresholds are heuristics.

At full weight the leader receives one sixteenth of its classical material advantage, including pieces in hand. For each destination in the crowned king's or prince's movement pattern, subtract 60 for a potential escape, add 20 per attacking effect and subtract 12 per defending effect other than the crown's own. Count up to two effects per side. An escape estimate uses the current occupancy and attack map, so moving the crown can reveal additional attacks. Each attacking piece except the crown and loose arrows also earns four points per step closer than five squares in Chebyshev distance.

Static scores stay strictly inside the terminal scores of ±20,000. The trainer and the raw `STAGE5` evaluator retain the original network output for comparisons. The network experiments below used the raw models.

## Historical experiments

The tables below report results with the original teachers and one-arrow starting position. Only the selected Stage 5 model ships with Alex. Historical checkpoint files can be found in revision `4b6099a`. The example commands use the current trainer and require fresh output directories. For older opponents, use the outputs from earlier examples or supply a model path explicitly.

## Stage 5 with a neural teacher and a 1,000-ply limit

In the original run, Stage 3 played both sides, scored the opening candidates, filtered quiet positions and supplied both the search targets and the static baseline. A game that ends on ply 1,000 by lack of legal moves or repetition keeps its actual result. Otherwise the trainer records a draw for match scoring and uses only the search target for learning.

The experiment reuses the Stage 4 opening seeds, search budgets and game split. Sampling without replacement within each split keeps the position counts identical despite the longer games. All ten networks train from scratch on the same sample.

~~~sh
cargo build --release --locked -p alex-trainer
trainer=target/release/alex-trainer
out=target/stage5
mkdir "$out"
"$trainer" generate 10000 5000 130000 16 > "$out/games.jsonl"
"$trainer" label "$out/games.jsonl" 20000 16 > "$out/rows.jsonl"
python training/nnue/subsample.py "$out/rows.jsonl" "$out/sample.jsonl" \
    --train 740837 --validation 186932 --seed 42
python training/nnue/sweep.py "$out/sample.jsonl" "$out/sweep" \
    --seeds 43 44 45 46 47 48 49 50 51 52 --device cuda
~~~

Use the [Stage 4 selection procedure](#stage-4-checkpoint-selection) with the new limit in every round. Use `training/nnue/stage5.nnue` as the baseline for new matches. The earlier experiments below used historical trainer versions with a 300-ply limit and a classical teacher. Use commit `45c35d6` for the original Stage 4 generation and labeling commands.

### Stage 5 data

All 10,000 four-ply openings matched Stage 4 by seed. Black won 4,661 games and White won 4,364. Another 627 ended in drawn repetitions and 348 reached the limit. The trainer used 42,704 static fallbacks in 3,688,053 searched moves. The independent move generator agreed on all 3,738,053 positions, including the last position of each game.

The table truncates this same set of games at earlier plies. Of the 5,430 games still in progress after 300 plies, another 4,873 ended in a win and 209 in repetition by ply 1,000.

| Ply limit | Decisive games | Repetitions | Unfinished |
|---:|---:|---:|---:|
| 300 | 4,152 | 418 | 5,430 |
| 500 | 7,299 | 548 | 2,153 |
| 750 | 8,631 | 613 | 756 |
| 1,000 | 9,025 | 627 | 348 |

Labeling excluded 5,836 forced results and 3,500 incomplete searches. The pool contained 1,540,162 training positions and 379,216 validation positions. The sample had mean teacher depth 2.689. Of 740,837 training positions, 60,148 (8.1%) came from unfinished games, down from 205,837 (27.8%) in Stage 4. Of 186,932 validation positions, 174,690 had known outcomes.

### Stage 5 selection

All 64 GPU checkpoints passed 256 Rust reference predictions each with maximum absolute error 0.0029296875. Mean screening scores for epochs 1 through 6 were 63.7%, 57.2%, 51.2%, 31.0%, 24.5% and 15.5%. Five epoch-one models, two epoch-two models and one epoch-three model qualified for round two.

[Stage 5](../training/nnue/stage5.nnue) is seed 49, epoch 1. It scored 154 wins, 11 draws and 27 losses in round two. Seed 50, epoch 1 minimized validation loss. See the [full results](stage5-sweep.csv) for scores by checkpoint. The metrics below use only the Stage 5 validation split. Losses across different datasets cannot measure the change in playing strength.

| Model | Blended cross-entropy | Outcome cross-entropy | Outcome MSE |
|---|---:|---:|---:|
| Stage 3 static evaluation | 0.5475693 | 0.5415322 | 0.1690233 |
| Stage 3 search | 0.5447472 | 0.5374381 | 0.1672451 |
| Stage 5 match selection | 0.5454727 | 0.5341719 | 0.1660062 |
| Stage 5 loss selection | 0.5447347 | 0.5322779 | 0.1652006 |

### Stage 5 match results

The first three matches used the same 250 held-out opening pairs starting at seed 180000. The last match used another 250 pairs starting at 190000. All games used 5,000 nodes per searched move. Intervals use the standard error of the 250 pair averages.

| Candidate | Opponent | W / D / L | Score | Approximate 95% interval |
|---|---|---:|---:|---:|
| Stage 5 | Stage 3 | 365 / 24 / 111 | 75.4% | 71.83–78.97% |
| Stage 5 loss selection | Stage 3 | 372 / 32 / 96 | 77.6% | 74.19–81.01% |
| Stage 4 match selection | Stage 3 | 247 / 29 / 224 | 52.3% | 47.90–56.70% |
| Stage 5 | Stage 4 match selection | 355 / 32 / 113 | 74.2% | 70.58–77.82% |

Stage 5 gained 23.1 percentage points over the Stage 4 candidate against Stage 3 (paired 95% interval 17.62–28.58). The two Stage 5 candidates differed by −2.2 points in selection order (−6.75 to +2.35). We retained the second-round winner to keep the test independent of selection.

Truncating the Stage 5 vs. Stage 3 games at 300 plies gives 153 wins, 279 draws and 68 losses (58.5%). At 1,000 plies only six games reached the limit and 18 drew by repetition. All 500 Stage 4 control games reproduced their previous moves through ply 300 or earlier termination. Their draw count fell from 251 to 29. These comparisons show how the scoring limit affects fixed models. The training experiment changed the teacher, self-play evaluator, position filter and game length together, so it cannot isolate their individual effects. Timed play remains untested.

## Stage 4 after the move generation fixes

Stage 4 trained from scratch on fresh self-play games. Commit `45c35d6` includes both the friendly archer pin fix and the check evasion fixes. Generation, labeling and both sides of each match used this engine. A GPU runtime error occurred before the first epoch, so training ran on the Ryzen 7 5700X CPU with six threads.

Run from the repository root with a fresh output directory.

```sh
cargo build --release --locked -p alex-trainer
trainer=target/release/alex-trainer
out=target/stage4
mkdir "$out"
"$trainer" generate 10000 5000 130000 16 > "$out/games.jsonl"
"$trainer" label "$out/games.jsonl" 20000 16 > "$out/rows.jsonl"
python training/nnue/train.py "$out/rows.jsonl" "$out/stage4.nnue" \
    --device cpu --threads 6 --mirror --feature-lr 0.00015 --check "$out/stage4.ref"
"$trainer" check "$out/stage4.nnue" "$out/stage4.ref"
"$trainer" arena 250 5000 150000 16 "$out/stage4.nnue" target/stage3/stage3.nnue > "$out/stage3.arena.jsonl"
"$trainer" arena 250 5000 150000 16 "$out/stage4.nnue" > "$out/classical.arena.jsonl"
python training/report.py "$out/stage3.arena.jsonl"
python training/report.py "$out/classical.arena.jsonl"
```

Black won 4,172 games and White won 3,806. One game ended in a perpetual-check loss, 142 in drawn repetitions and 1,880 at the move limit. The trainer used static fallbacks on 34,982 of 1,940,366 searched moves. A separate coordinate-based move generator agreed with the engine on all 1,990,366 positions, including the final positions.

Labeling excluded 6,041 forced results and 1,978 incomplete searches. The remaining 927,769 positions had a mean teacher depth of 2.744. Training used 740,837 positions and selected epoch 1 after six epochs. All 256 reference predictions passed the Rust check on both machines with a maximum absolute error of 0.001953125.

Both networks were evaluated on the same Stage 4 validation split. Blended cross-entropy uses all 186,932 positions. The outcome metrics use the 133,519 positions with known results. Lower values are better.

| Validation metric | Classical | Teacher | Stage 3 | Stage 4 |
|---|---:|---:|---:|---:|
| Blended cross-entropy | 0.616637 | 0.613942 | 0.613310 | 0.613026 |
| Outcome cross-entropy | 0.588657 | 0.583555 | 0.563304 | 0.570537 |
| Outcome MSE | 0.199578 | 0.197441 | 0.189348 | 0.191955 |

Each match used the same 250 opening pairs with colors reversed and 5,000 nodes per searched move. Draws count as half a point. The intervals use the standard error across opening pairs.

| Opponent | Stage 4 W / D / L | Score | Approximate 95% interval |
|---|---:|---:|---:|
| Stage 3 | 71 / 276 / 153 | 41.8% | 38.91–44.69% |
| Classical | 274 / 139 / 87 | 68.7% | 65.38–72.02% |

Stage 4 slightly improved the blended training objective on the validation split. Stage 3 predicted outcomes more accurately and won the direct match, so it remained the default at that stage. The comparison measures these two networks under the corrected rules. It does not isolate the effect of any single move generation fix.

### Stage 4 checkpoint selection

We kept the Stage 4 data, split and training settings fixed and trained ten GPU runs with seeds 43 through 52. Early stopping produced 64 checkpoints. Each passed 256 Rust reference predictions with a maximum absolute error of 0.002442 or less. The [per-checkpoint results](stage4-sweep.csv) include every round. Blank fields indicate that a model skipped that round.

To repeat the training in a fresh directory, use the Stage 4 dataset above. The per-seed files such as `44.nnue` minimize validation loss within a run. The numbered directories contain every epoch.

~~~sh
python training/nnue/sweep.py target/stage4/rows.jsonl target/stage4/new-sweep \
    --seeds 43 44 45 46 47 48 49 50 51 52 --device cuda
~~~

On WSL, ROCm intermittently reported `HSA_STATUS_ERROR_MEMORY_APERTURE_VIOLATION` even with the DXG library path configured. Seeds 43–45 completed individually. After retries, seeds 46–52 completed in one process with the split indices computed on the CPU. The cause remains unresolved.

Every round used Stage 3 as the opponent, 5,000 nodes per searched move and both colors for each eight-ply opening. The three rounds used 378 distinct openings in total. Rank by score within each selection round, breaking ties by lower blended validation cross-entropy and then model name.

| Round | First opening seed | Pairs per model | Models | Games |
|---|---:|---:|---:|---:|
| Screen | 160000 | 32 | 64 | 4,096 |
| Top eight | 170000 | 96 | 8 | 1,536 |
| Held-out comparison | 180000 | 250 | 3 | 1,500 |

All eight qualifiers came from epochs 1 and 2. Mean screening scores across the ten runs were 39.1%, 42.7%, 33.8%, 32.4%, 23.9% and 23.4% for epochs 1 through 6. Seed 44 at epoch 1 scored 51.0% in the second round. Its own validation loss reached a minimum at epoch 2, which scored 39.1% in that round.

The final comparison used the second-round winner, the lowest-loss checkpoint across all runs and the original CPU model. The original model's score differs from the earlier 41.8% because the opening set changed.

| Candidate | Blended validation CE | W / D / L | Score vs. Stage 3 | Approximate 95% interval |
|---|---:|---:|---:|---:|
| Match winner, seed 44, epoch 1 | 0.6129403 | 121 / 251 / 128 | 49.3% | 46.29–52.31% |
| Lowest loss, seed 51, epoch 1 | 0.6126183 | 66 / 279 / 155 | 41.1% | 38.22–43.98% |
| Original Stage 4, seed 42, epoch 1 | 0.6130262 | 68 / 258 / 174 | 39.4% | 36.55–42.25% |

For each opening, we averaged the two color scores and subtracted the corresponding control average. The match winner gained 8.2 percentage points over the lowest-loss checkpoint (approximate 95% interval 3.84–12.56) and 9.9 over the original (5.78–14.02). These intervals describe variation across openings for the selected models. One sweep cannot establish how often match selection will outperform loss selection. The winner's interval includes 50% against Stage 3, so Stage 3 remained the default after Stage 4.

## Stage 3 with threefold repetition

The desktop run used a Ryzen 7 5700X for generation, labeling and matches, and a Radeon RX 9060 XT 16 GB for training under WSL2. The training environment used Python 3.12.15, NumPy 2.5.5 and PyTorch 2.16.0+rocm10.2. Select `--device cuda` for ROCm or NVIDIA, or omit it for CPU training. The training tensors reside on the selected device. The exported network still runs on the CPU. The default training batch size is 2,048 and can be changed with `--batch-size`.

Run from the repository root with a fresh output directory. The desktop run split generation and labeling into 20 consecutive batches of 500 games. These commands use the same seeds in one batch. GPU reductions and random sampling may produce different weights on another run.

```sh
cargo build --release --locked -p alex-trainer
trainer=target/release/alex-trainer
out=target/stage3
mkdir -p "$out"
"$trainer" generate 10000 5000 100000 16 > "$out/games.jsonl"
"$trainer" label "$out/games.jsonl" 20000 16 > "$out/rows.jsonl"
python training/nnue/train.py "$out/rows.jsonl" "$out/stage3.nnue" \
    --device cuda --mirror --feature-lr 0.00015 --check "$out/stage3.ref"
"$trainer" check "$out/stage3.nnue" "$out/stage3.ref"
"$trainer" arena 250 5000 120000 16 "$out/stage3.nnue" > "$out/classical.arena.jsonl"
"$trainer" arena 250 5000 120000 16 "$out/stage3.nnue" target/nnue/stage2.nnue > "$out/stage2.arena.jsonl"
python training/report.py "$out/classical.arena.jsonl"
python training/report.py "$out/stage2.arena.jsonl"
```

### Stage 3 results

Self-play and labeling took about 20 minutes. Black won 4,288 games and White won 4,000. One game ended in a perpetual-check loss, 122 in drawn repetitions and 1,590 at the move limit. The engine fell back to static evaluation on 32,477 of 1,837,681 searched moves. The labeler excluded 6,441 forced results and 1,919 incomplete searches.

Training used 700,555 positions and validation used 175,484, including 130,010 with known results. Mean teacher depth was 2.783. Six epochs took 5.44 seconds excluding loading, export and final evaluation. Validation loss reached its minimum at epoch 1. All 256 reference predictions passed the Rust check with a maximum absolute error of 0.001953125.

| Validation metric | Classical | Teacher | Stage 3 |
|---|---:|---:|---:|
| Blended cross-entropy | 0.619399 | 0.616440 | 0.615317 |
| Outcome cross-entropy | 0.596045 | 0.590496 | 0.569366 |
| Outcome MSE | 0.204476 | 0.202147 | 0.193679 |

Both matches used the threefold rule and the same 250 opening pairs, reversing colors at 5,000 nodes per move. Scores count a draw as half a point. The intervals use the standard error across pairs.

| Opponent | Stage 3 W / D / L | Score | Approximate 95% interval |
|---|---:|---:|---:|
| Classical | 360 / 94 / 46 | 81.4% | 78.57–84.23% |
| Stage 2 | 114 / 284 / 102 | 51.2% | 48.37–54.03% |

The direct comparison is inconclusive. Of the 284 draws against Stage 2, 271 reached the 300-ply limit and 13 repeated. Against classical evaluation, 90 reached the limit and four repeated. The historical Stage 2 matches used different seeds and repetition rules, so their scores against classical evaluation are not directly comparable.

## Reproduce the first two runs

The Stage 1 and Stage 2 experiments used fourfold repetition with no penalty for perpetual check. New games use the [threefold rule](rules.md#end-of-the-game), so regenerate the pilot games for a new run under the current rules.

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
    target/nnue/stage2.nnue target/nnue/stage1.nnue > target/nnue/direct.jsonl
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
