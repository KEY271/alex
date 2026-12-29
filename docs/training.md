# Training and comparing evaluation weights

The trainer fits the existing 19 evaluation parameters. The GUI and CLI use the [Stage 5 hybrid evaluator](nnue.md#hybrid-evaluation). The pilot weights were an experimental opponent.

The pilot used one arrow per archer. New games use two. See
[starting positions and compatibility](nnue.md#starting-positions-and-compatibility)
before reusing existing data.

## Reproduce the pilot

Run from the repository root with stable Rust and Python with NumPy and SciPy. The pilot used NumPy 2.5.3 and SciPy 1.18.1. Generated files live under the ignored `target` directory and will be lost on `cargo clean`.

```sh
cargo build --release --locked -p alex-trainer
mkdir -p target/pilot
trainer=target/release/alex-trainer
out=target/pilot

# Games, nodes per move, first seed, workers
$trainer selfplay 1000 5000 10000 6 > "$out/games.jsonl"
python training/report.py "$out/games.jsonl"
$trainer extract "$out/games.jsonl" > "$out/features.jsonl"
python training/train.py "$out/features.jsonl" "$out/weights.json"

# Rescore using both integer evaluation tables
$trainer extract "$out/games.jsonl" "$out/weights.json" > "$out/verify.jsonl"
python training/train.py "$out/verify.jsonl"

# Opening pairs, nodes per move, first seed, workers, candidate
$trainer arena 250 5000 20000 6 "$out/weights.json" > "$out/arena.jsonl"
python training/report.py "$out/arena.jsonl"
```

Each evaluator allocates about 122 MiB shared across workers. Output order can vary with scheduling. The fit sorts games by seed.

## Protocol

- Start at the standard position and sample eight uniformly random legal moves using the game seed. Each arena seed plays twice with reversed colors. Use a separate range of seeds for matches. The report checks that both games in each pair had the same opening moves.
- Use the engine's normal move rules including combined crown transfers when checked. No legal move loses. The trainer uses the engine's [threefold rule](rules.md#end-of-the-game). Ordinary repetition (`repetition`) scores half a point. Perpetual check (`perpetual_check`) loses for the checking player. The trainer now draws unfinished games after 1,000 plies. The pilot used 300 plies. The historical pilot below counted all fourfold repetitions as draws.
- Count search nodes including quiescence, using an 8,192-slot transposition table for both players. If depth one fails to complete, score every legal successor statically outside the budget and record a fallback. This happened on 2,532 of 164,711 searched moves in self-play and 834 of 69,237 in the arena.
- Store one JSON object per game with the starting MFEN (`startpos`), seed, node budget, opening length, MFEN moves, Black's score, ending and fallback count. Arena records include the candidate's color.
- Replay each game, validating moves. Keep the first occurrence of each position within a game after the opening, excluding checks. Reject positions if baseline quiescence can improve the static score by more than 30 or if its 5,000-node test is inconclusive.
- Reserve games with seed divisible by five for validation. Give each nonempty game equal total weight. Calibrate the sigmoid temperature on baseline training scores, then fix it. Minimize cross-entropy plus 0.001 times the sum of squared relative changes from the original weights. Ratios range from 0.1 to 3, with a lower bound of zero for the board discount.
- Python uses continuous arithmetic for fitting. The second extraction measures the rounded candidate with the Rust evaluator, including per-square truncation. The arena interval uses the standard error across independent opening pairs with a normal approximation.

## Weight format

Each JSON file contains 19 signed integers in the order defined by [DEFAULT_WEIGHTS](../crates/alex/src/eval.rs). The board discount applies to each deployed piece. Both the discount and the multiple-influence factor use a denominator of 1024. Move ordering keeps its original capture priorities.

| Parameter | Original | Pilot |
|---|---:|---:|
| L, H, K, P | 100, 200, 800, 600 | 64, 203, 1891, 673 |
| G, N, R | 400, 400, 400 | 340, 459, 291 |
| A, B, C | 400, 800, 1200 | 227, 383, 976 |
| Influence near own and opposing crowns | 70, 100 | 11, 184 |
| Multiple influence | 1800 | 2380 |
| Defended piece, one and multiple defenders | 30, 30 | 28, 32 |
| Attacked piece, one and multiple attackers | 30, 30 | 33, 31 |
| Board discount | 200 | 78 |
| Crown transfer penalty | 200 | 225 |

## Pilot results

Self-play produced 402 Black wins, 319 White wins and 279 draws (155 repetitions and 124 move limits). Training used 61,988 positions from 800 games. Validation used 15,669 positions from 200 games. The fitted temperature was 2804.173.

| Held-out metric | Original | Pilot |
|---|---:|---:|
| Cross-entropy | 0.633917 | 0.614742 |
| Mean squared error | 0.157136 | 0.148441 |

Across 250 new opening pairs the candidate won 184, drew 104 and lost 212. Its score was 47.20% with an approximate 95% interval of 43.31% to 51.09%. Better prediction of the original engine's results did not establish a playing-strength gain. Keep the original weights as the baseline.
