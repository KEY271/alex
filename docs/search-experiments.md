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

## Hybrid search parameters

The next experiment used `cdbef9a` as the reference. It kept the evaluator and network fixed. The first phase used positions from the 320 games at 20 ms above. Sample plies 8, 40, 100, 180, 300, 500 and 720, adding the zero-based game index modulo 17 to each ply. Replay all earlier moves to preserve history.

### Calibration

An 80,000-node search yielded 1,548 distinct position keys with a completed iteration. In the 1,526 cases with a nonterminal depth-four result, the median absolute score change from depth three was 74 points and the 90th percentile was 229. The old aspiration window had a half-width of 80. Including retries, 6,386 of 13,142 completed window attempts failed.

Fresh scout searches at reduced and nominal depth also tested late move reductions. With a one-ply reduction, 183 of 7,688 replayed fail-lows exceeded alpha at nominal depth. With a two-ply reduction, 226 of 6,647 did. Each replay had up to 5,000 nodes with the same window and history but fresh tables and ordering. These counts measure disagreement between two selective searches.

The first 100 games supplied 491 cases for 40 profiles at 10,000 nodes. The sweep varied 17 settings individually across aspiration, reverse and quiet futility, quiet move limits, late move reductions, ProbCut, SEE, internal iterative reductions, singular extension and correction history. The next 100 games supplied 481 cases for 22 combinations at 12,000 nodes. On disputed moves in these two sets, a separate 40,000-node search evaluated each proposed continuation. Several deeper pruning settings rarely affected a decision at these budgets.

The last 120 games supplied 581 cases for a 40,000-node comparison. The table shows failed attempts divided by all completed aspiration attempts, mean completed depth, and moves matching the reference at 80,000 nodes. Agreement favors settings similar to the reference. The last column comes from separate exploratory matches against `cdbef9a` at 20 ms using the same 32 openings for every candidate (seeds 810000–810031).

| Half-width | Reverse futility per ply | Failed attempts | Depth | Moves matching | W / D / L | Score |
|---:|---:|---:|---:|---:|---:|---:|
| 80 | 220 | 49.1% | 6.34 | 483 | — | — |
| 240 | 220 | 10.7% | 6.41 | 434 | 25 / 7 / 32 | 44.5% |
| 240 | 360 | 13.5% | 6.14 | 403 | 36 / 6 / 22 | 60.9% |
| 400 | 540 | 3.9% | 5.89 | 399 | 19 / 7 / 38 | 35.2% |

The highest scoring combination, 240 and 360, went into `06db8a6` for hybrid evaluation. The ±40 adjustment for improvement and cut prediction stayed fixed. The classical and raw neural evaluators kept their original margins. On all 581 cases the implementation reproduced the chosen profile's move, score, depth, aspiration counts and LMR counts.

### Reverse futility checks

Sample up to 16 reverse futility cutoffs per reference search, one at each successive 2,500-node threshold starting at zero. At each sample, rerun the scout with that cutoff disabled at the sampled ply. Preserve the position history, previous static comparison, cut prediction, depth and window. Use fresh tables, correction history and ordering, with a limit of 5,000 nodes. All 9,046 probes completed.

Applying the new threshold to the old tree would have avoided 3,359 cutoffs. In 217 of these (6.5%), the replay scored below beta. Among 5,687 retained cutoffs, 117 (2.1%) scored below beta. This indicates where the extra work goes. Changes to ordering and pruning can also change the tree and the final move.

Of the 217 disagreements in the avoided group, 200 occurred with one ply left. A further trial used 360 only at that depth and 220 elsewhere, keeping a half-width of 240. Mean depth recovered to 6.25 on the same 581 positions with a failure rate of 13.6%. It still fell short of the reference depth of 6.34. This exploratory variant did not enter the confirmation matches.

### Independent matches

The selected profile faced `cdbef9a` on seeds 820000–820099 at 20 ms and 830000–830023 at 100 ms. Intervals and p-values use the opening-pair method above. Depth and time averages exclude turns that required a fallback. The candidate appears first in each pair of columns.

| Time | W / D / L | Score | 95% interval | Paired p | Depth | Mean ms | Fallbacks |
|---|---:|---:|---:|---:|---:|---:|---:|
| 20 ms | 82 / 26 / 92 | 47.5% | 41.2–53.8% | 0.48 | 3.69 / 3.82 | 20.27 / 20.24 | 141 / 150 |
| 100 ms | 23 / 1 / 24 | 49.0% | 37.1–60.8% | 1.00 | 5.67 / 5.86 | 100.49 / 100.49 | 1 / 0 |

The exploratory lead did not replicate. Both intervals include 50%. Fewer retries came with a shallower completed search and no demonstrated gain in play, so the per-ply increase was dropped.

### Flat margin follow-up

A second trial kept the 240-point half-width and applied the 360-point margin and its ±40 adjustment once regardless of depth. This gives the same one-ply threshold as the selected profile and prunes more aggressively at two to four plies. At 40,000 nodes the mean depth was 6.336 compared with 6.337 for the reference. Window failures fell to 12.8%. The two engines selected different moves on 130 of 581 positions. The timed implementation reproduced the sweep's move, score, depth, aspiration and LMR counts on all 581 cases.

This follow-up used new seeds 840000–840099 at 20 ms and 850000–850023 at 100 ms, again against `cdbef9a`. Some matches shared CPU time with builds and single-worker diagnostics. Compare the two players within each row. The sets of openings and machine load differ across runs.

| Time | W / D / L | Score | 95% interval | Paired p | Depth | Mean ms | Fallbacks |
|---|---:|---:|---:|---:|---:|---:|---:|
| 20 ms | 89 / 21 / 90 | 49.75% | 42.9–56.6% | 1.00 | 3.69 / 3.72 | 20.22 / 20.21 | 127 / 102 |
| 100 ms | 21 / 3 / 24 | 46.9% | 31.8–61.9% | 0.77 | 6.02 / 5.90 | 100.34 / 100.34 | 5 / 10 |

The flat margin recovered depth at 100 ms without a demonstrated strength gain. The 38 pairs at 20 ms and 21 pairs at 100 ms without any fallback each scored 50%. The small samples allow substantial uncertainty, especially at 100 ms. The tests do not establish strength at longer clocks.

### Decision

Keep the reference half-width of 80 and the reverse futility margin of 220 ±40 per ply. Revision `fd9a197` names the constants and tests the cutoff boundary at depths one through four. It reproduced the reference move, score, depth, window counts and LMR counts in all 581 cases. The reference rules verified every move and result in the 688 new games (305,456 plies). The opening sequences for screening and both follow-ups were distinct from the tuning games and from each other.
