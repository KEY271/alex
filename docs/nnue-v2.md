# Integer NNUE experiments

The production evaluator remains Stage 5 hybrid. The trainer can load both
`ALXNNUE1` and `ALXNNUE2` in `arena` and `check`. Use `--arch` with
`training/nnue/train.py` or `training/nnue/sweep.py`. The default is `legacy`.

| ID | Architecture | Shared board width per view | Royal width | Threat width |
|---:|---|---:|---:|---:|
| 0 | wide | 512 | 0 | 0 |
| 1 | pair | 512 | 0 | 0 |
| 2 | crown | 512 | 0 | 0 |
| 3 | royal | 448 | 64 | 0 |
| 4 | threats | 384 | 64 | 64 |

## Design

All variants use two player perspectives and put the moving side first.
The wide control keeps the original clipped 32 → 32 → 1 head with 1,024 inputs.
The other variants pair the two halves of each block by elementwise multiplication
after clipping, separately for each royal. The 512 combined values feed a
32-unit affine layer. Each hidden layer produces 32 clipped and 32 squared
clipped activations. The second affine layer consumes the first 64 activations.
The output reads all 128 activations and adds the difference of the last two
pre-activations from the first affine layer. These mechanisms draw on
[Stockfish's NNUE architecture](https://github.com/official-stockfish/Stockfish/blob/master/src/nnue/nnue_architecture.h).

The crown, royal and threats models fold files so the perspective's own crown
is on A–D. They ignore random reflection. In addition to the 1,478 legacy
indices, each view has 8 × 1,344 bucket-specific piece and hand indices and
20 × 225 exact piece offsets relative to its crown. Rank 1 uses four buckets,
rank 2 uses two (AB and CD), ranks 3–4 share one, and ranks 5–8 share one.
`--context-scale` multiplies the last two tables before quantization.
The default is 1. The scale is folded into the export. Search caches active
sets and sums by color and exact normalized crown square, following the
[Finny table approach](https://yaneuraou.yaneu.com/2026/08/11/finny-tables-implemented-in-yaneuraou/).
Undo and skipped nodes use the same set difference as normal moves.

[Local features](../crates/alex/src/nnue/geometry.rs) are recomputed from
legacy sparse views. Each royal has eight neighbor features combining occupancy,
attacks, defenders excluding itself (both capped at two), and its movement
pattern. Status distinguishes the current crown, potential successor, exhausted
transfer rights and absence. The last feature counts attacks on the royal.
These are geometric effects with current blockers, not legal escape tests.
A combined transfer can still resolve an attack on the successor.

Threats include repeated attacker–target pairs, the nearest occupied square on
each archer ray by direction, load, target and range (1, 2–3 or 4+), clear
return lines, supply and loaded-drop resources. A loaded archer contributes one
attack per target even if both a step and a shot reach it. The Rust trainer
streams the same features to Python with `geometry [threats]`, reading padded
44-element little-endian u16 views and writing 20 or 348 u16 indices per view.
The extra slots use the table sizes as padding. The Python loader trims unused
threat slots. The original records remain unchanged.

## File format and arithmetic

After the eight-byte magic `ALXNNUE2`, read the u32 stage and positive f32
score scale, then the board embedding and its bias, optional 587 × 32 royal
and 3,442 × 64 threat embeddings, and three dense weight/bias pairs.
Numbers are little-endian. Each matrix stores contiguous outputs per input.
Embeddings and the board bias use signed 16-bit values scaled by 4,096. Sums
use i32. Dense weights use signed bytes scaled by 256 and biases use i32
scaled by 65,280. Clip inputs into [0, 1] and round to a byte with 255
representing one. Products of two bytes round back to that scale. The skip and
dense output use the same units. Convert to floating point for the final
score scale only. Training uses straight-through rounding. Run `check` to
compare serialized inference with PyTorch and a freshly initialized Rust
accumulator. The portable Rust loops allow compiler vectorization.

## Reproduction

Build from the repository root. Use the [Stage 5](nnue.md) sample and a
Python environment with NumPy and PyTorch. Keep the release trainer in sync
with the Python code. Pass `--trainer` to select another binary.

~~~sh
cargo build --release --locked -p alex-trainer
trainer=target/release/alex-trainer
mkdir -p target/v2
for arch in wide pair crown royal threats; do
    model=target/v2/$arch-full
    python training/nnue/train.py target/stage5/sample.jsonl "$model.nnue" \
        --arch "$arch" --epochs 1 --seed 49 --threads 4 --mirror \
        --feature-lr 0.00015 --check "$model.ref"
    "$trainer" check "$model.nnue" "$model.ref"
    "$trainer" arena 16 5000 930000 5 "$model.nnue" training/nnue/stage5.nnue \
        > "target/v2/$arch.arena.jsonl"
    python training/report.py "target/v2/$arch.arena.jsonl"
done
python -B -m unittest discover -s training/nnue
~~~

## Initial screen

Each CPU model trained once on 740,837 positions. Validation used 186,932
positions including 174,690 with known outcomes. The six matches used the
same 16 openings with colors reversed, 5,000 nodes per move and raw Stage 5 as
opponent. Draws count for half a point. All 256 unrounded reference predictions
per model matched exactly. The last row used five CPU training threads and
`--context-scale 0.05`.

| Architecture | Blended CE | Outcome CE | W / D / L | Score |
|---|---:|---:|---:|---:|
| wide | 0.5455088 | 0.5316556 | 10 / 2 / 20 | 34.38% |
| pair | 0.5455161 | 0.5337532 | 13 / 3 / 16 | 45.31% |
| crown | 0.5519544 | 0.5372404 | 0 / 0 / 32 | 0.00% |
| royal | 0.5510092 | 0.5357725 | 0 / 0 / 32 | 0.00% |
| threats | 0.5515364 | 0.5363496 | 0 / 1 / 31 | 1.56% |
| threats, scaled | 0.5476198 | 0.5331867 | 1 / 0 / 31 | 3.12% |

This is a single-seed screen. The pair result is inconclusive. These matches
do not establish equal-time strength or isolate the effect of quantization.
The local blocks replace some board channels, so the last two stages also
change the width of the board embedding.

On the same 12,028 plies from the pair match, 659 non-capturing moves changed
the mover's crown square. Mean absolute static score changes after accounting
for the turn were 356 for pair, 642 for crown, 719 for threats and 470 for
scaled threats. This is a diagnostic of sensitivity. It does not distinguish
legitimate tactical changes from evaluation errors.

## Coverage of the Stage 5 training split

Count each game only once per feature, using both player views. The sample
contains 740,302 distinct sorted side-to-move feature sets in 740,837 rows.
The same 8,000 training seeds produced the larger pool. Most observed inputs
are distinct, but many positions share a game result.

| Measure | Sample | All rows |
|---|---:|---:|
| Positions | 740,837 | 1,540,162 |
| Distinct side-to-move inputs | 740,302 | 1,538,072 |
| Games with either own crown on relative ranks 5–8 | 690 | 778 |
| Observed bucket × piece/hand indices | 9,959 | 10,041 |
| Of those, seen in fewer than ten games | 1,421 | 1,268 |
| Observed piece × relative square indices | 2,941 | 2,985 |
| Of those, seen in fewer than ten games | 563 | 537 |

The rare bucket indices accounted for only 0.053% of bucket activations in
the sample. Their count alone cannot explain the match regression. The
training split excludes checks and many tactical positions. A separate
experiment would need new games or a different sampling policy to test
generalization to these positions.

A follow-up trained `crown` on `target/stage5/rows.jsonl` with batch size
4,255 and five threads, keeping seed 49, one epoch and 362 optimizer steps.
Rescoring on the original 186,932 validation positions gave blended CE
0.561407 and outcome CE 0.547216, compared with 0.551954 and 0.537240 for
the sample. Both models lost all 32 games on the same openings. Additional
rows from the existing games did not rescue this configuration. The batch
size and sampling changed together, so the experiment cannot isolate the
effect of dataset size.

## Stage 6 experiment

The original run used one arrow per archer. Start a new directory for the
two-arrow run. See [data compatibility](nnue.md#starting-positions-and-compatibility).

Raw Stage 5 plays 100,000 games at 5,000 nodes per move. Each profile has
16,000 training and 4,000 validation games. Seeds divisible by five go to
validation. The profile is the integer quotient of the seed by five, modulo
five. The opening policy weights legal moves and never forces a particular
move.

| Profile | Opening plies | Sampling preference |
|---|---:|---|
| 0 | 4 | Uniform |
| 1 | 12 | Uniform |
| 2 | 20 | Advancing or moving the crown |
| 3 | 8 | Transferring the crown |
| 4 | 16 | Shooting, retrieving or supplying arrows |

All profiles sample search candidates after the opening. Profiles 1–4
also sample on an additional 5% of eligible plies before ply 160.
The trainer replays each game, excludes the opening, checks legality,
deduplicates positions within the game and filters for quiet positions.
It reserves up to 32 slots for positions with either crown on relative
rank three or higher, then fills up to 128 slots at random from the
remaining candidates. Stage 5 searches these at 20,000 nodes. The coverage
report uses ranks **five** through eight for comparison with Stage 5.

The trainer assigns the next game or opening pair to the first free worker.
New `diverse` records store the score and depth of each completed single-PV
search. The labeler can reuse these when the requested budget matches the
game budget. The 20,000-node experiment always searches again because
the games use 5,000 nodes.

### Running the experiment

Use a fresh working directory with the repository in `src/`. Build the
trainer there and set `PYTHON` to a Python interpreter with NumPy and
PyTorch. If available, place previous models for optional comparisons in
`controls/` as `<architecture>-full.nnue`, including `threats-scaled-full.nnue`.

~~~sh
(cd src && RUSTFLAGS="-C target-cpu=native" cargo build --release --locked -p alex-trainer)
"$PYTHON" -B -m unittest discover -s src/training/stage6
bash src/training/stage6/generate.sh > generate.log 2>&1
bash src/training/stage6/finish.sh > finish.log 2>&1
~~~

Generation and labeling save 1,000 games per shard. Rerunning these commands
in the same directory reuses completed shards, models with metrics and
completed matches. Keep the inputs, builds and settings fixed when resuming.
The first training pass also caches decoded arrays in `rows/*.npz` for
subsequent passes. These are disposable and cost 184 bytes per position.

Each model trains for one pass over shuffled shards with seed 49 and batches
of up to 8,192 positions. The loss averages the game result and the search
probability, using the latter alone for unfinished games. The run checks
Rust predictions against PyTorch at 25%, 50% and 100% of the shards.
The final checkpoint metrics include the raw teacher's static outcome CE
on the same validation positions with known outcomes.

All 21 checkpoints play raw Stage 5 on 32 shared openings with colors
reversed. The highest score wins, with lexical ordering to break ties.
Only this winner plays the independent 250-opening match. Each architecture's
screen winner also plays its available small-data control on 64 other
openings. All matches use 5,000 nodes per move. The paired test flips the
sign of each opening's centered score independently. Screen results are
exploratory. Data volume, sampling, teacher and optimization changed together.
