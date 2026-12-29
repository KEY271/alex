# Timed search regression

The [search diagnostics](architecture.md#search-diagnostics) showed a smaller tree after the changes from `e9a4c2f` to `929d6b6`. A prior 20 ms match gave `929d6b6` only 32.5% against `e9a4c2f` over 200 games. The tests below isolate the regression and check the fix in `cdbef9a`.

## Match design

Each player used its revision's single-threaded release search, the same embedded Stage 5 hybrid evaluator and the same nominal time per move. Main table setup was outside the engine clock. Timings vary with scheduling and clock polling. The initial screen ran up to seven games concurrently and later matches ran up to six.

Each seed generated eight uniformly random legal plies with the [trainer's opening procedure](training.md). Both players received the entire history. Each opening was played twice with reversed colors. Games ended on immobility or repetition, including perpetual check. Unfinished games drew at 1,000 plies. If depth one did not finish, the harness chose the best one-ply static hybrid move outside the clock, using the same fallback for both sides.

Scores count draws as half. Each 95% interval uses a two-sided Student t critical value and the standard error of opening-pair averages. Tests use the two-sided exact sign-flip distribution over pairs. Intervals and tests are per comparison. The first ten comparisons share openings and are exploratory. Their scores cannot be added together.

## Successive changes

Each candidate faced the preceding row at 20 ms on seeds 730000–730019. The first opponent was `e9a4c2f`.

| Candidate | Change | W / D / L | Score |
|---|---|---:|---:|
| `73bb862` | Counters | 15 / 3 / 22 | 41.25% |
| `85770cd` | Stronger late move reductions | 15 / 5 / 20 | 43.75% |
| `d5ffc46` | Improving and predicted cut nodes | 19 / 4 / 17 | 52.50% |
| `0b23f64` | Cross-history bound reuse | 20 / 4 / 16 | 55.00% |
| `c0eae67` | Quiescence table and material pruning | 11 / 3 / 26 | 31.25% |
| `fc86c63` | Normal search SEE | 20 / 4 / 16 | 55.00% |
| `1c97a6d` | Correction history | 14 / 4 / 22 | 40.00% |
| `d8efc5e` | Internal iterative reductions | 21 / 5 / 14 | 58.75% |
| `af0a7af` | ProbCut | 12 / 11 / 17 | 43.75% |
| `3ca4859` | Singular extension | 16 / 7 / 17 | 48.75% |

The final reporting change in `929d6b6` computes rates after search. At 10,000 nodes on 187 positions, both reporting changes matched their respective predecessors on the selected move, score, depth, selective depth, nodes and root lines. Small timed matches can yield uneven scores even with the same search decisions at a fixed node budget.

## Single-change tests

Each temporary build changed only one feature of `929d6b6` and played against that revision at 20 ms on seeds 740000–740039.

| Change | W / D / L | Score | 95% interval |
|---|---:|---:|---:|
| Remove the quiescence material margin | 52 / 5 / 23 | 68.1% | 60.4–75.8% |
| Disable the quiescence bound table | 42 / 5 / 33 | 55.6% | 45.0–66.3% |
| Restore the earlier quiet reduction schedule | 33 / 7 / 40 | 45.6% | 36.1–55.2% |

Only the first comparison clearly supported a change. The margin assumed that twice the victim's value plus 240 bounded the gain from a capture. The regression test `scouts_keep_captures_with_large_neural_gains` uses a position from seed 710002 after nine plies. White can take heavy infantry with `B8C6`. Stand pat scores −3,891. The old ceiling is −3,251, yet full-window quiescence scores −2,755. A scout at the ceiling missed the capture. The fix uses the opponent's actual stand-pat score outside check, after testing repetition and before probing the quiescence table.

A diagnostic sampled every fifth position starting after four plies in the prior 200 games. It retained 6,917 cases outside check with a nonterminal improvement from a capture and completed probes within 20,000 nodes each. For full-window quiescence value V, a scout at [V−1, V] should reach V. The old search missed 2,269 cases, the material rule alone missed 2,222 and SEE alone missed 152. The fix reduced misses to 152. With both rules disabled there were zero misses. This deliberately challenging threshold tests consistency with quiescence, not the frequency of errors in live play.

## Held-out games

The fixed revision `cdbef9a` played both opponents on the same fresh openings within each clock. The 20 ms run used seeds 750000–750079 and the 100 ms run used seeds 760000–760023.

| Time per move | Opponent | W / D / L | Score | 95% interval | Paired p |
|---|---|---:|---:|---:|---:|
| 20 ms | Before fix `929d6b6` | 110 / 12 / 38 | 72.5% | 65.9–79.1% | <0.000001 |
| 20 ms | Original `e9a4c2f` | 75 / 12 / 73 | 50.6% | 44.0–57.2% | 0.93 |
| 100 ms | Before fix `929d6b6` | 27 / 3 / 18 | 59.4% | 47.0–71.8% | 0.18 |
| 100 ms | Original `e9a4c2f` | 23 / 3 / 22 | 51.0% | 35.3–66.8% | 1.00 |

The clearest gain is at 20 ms against the pre-fix build. Mean completed depth fell from 4.04 to 3.88 in that match. The fixed engine and its opponent averaged 20.52 and 20.56 ms respectively on completed searches. The fallback ran 83 times in 32,536 turns for the fixed build and 124 times in 32,500 turns for its opponent. In the 19 pairs with no fallback on either side, the fixed build scored 71.1%. This subset depends on search behavior and is descriptive only.

The 100 ms comparisons have wide intervals. These games do not establish superiority over the original engine or predict strength at multi-second clocks. All 1,056 games (458,396 plies) replayed successfully under the original revision's rules, including terminal results.
