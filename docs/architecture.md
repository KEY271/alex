# Alex architecture

The Rust library `alex` powers both the GUI and the CLI. The server keeps the GUI's game record in memory. The CLI runs in a separate process and maintains its own position.

```text
Browser (client) -- HTTP /api/* --> alex-server --+
                                                  +--> alex
Standard input/output <----------> alex-cli -----+
```

| Entry point | Responsibility |
|---|---|
| [client/src/App.tsx](../client/src/App.tsx) | Handles user actions in React, calls the API, and stores game snapshots in Redux. |
| [alex-server/src/main.rs](../crates/alex-server/src/main.rs) | Registers Axum routes and creates one shared game. |
| [alex-server/src/api.rs](../crates/alex-server/src/api.rs) | Manages the position and game record, matches legal moves, navigates history, and runs analysis. |
| [alex-cli/src/main.rs](../crates/alex-cli/src/main.rs) | Reads commands from standard input to set up positions, search, and count move sequences. |
| [alex/src/lib.rs](../crates/alex/src/lib.rs) | Exposes board representation, legal move generation, evaluation, and search. |

See the [README](../README.md#running-the-gui) for setup. In a normal build, `just build` builds the GUI and copies it to `static/`. The server started by `just run` serves both the GUI and the API at `127.0.0.1:3001`. During development, `--server-only` disables static file serving and [Vite](../client/vite.config.ts) proxies `/api` to the server.

## How the GUI plays a move

1. On startup, `App` calls `GET /api/game`. The server's `Game::snapshot` returns the current position, game record, legal moves, check status and a Japanese `repetition` message (`null` while play continues). [connect.ts](../client/src/utils/connect.ts) defines the request helper and response types.
2. The `Position` class in [game.ts](../client/src/utils/game.ts) decodes the [MFEN](mfen.md) for display. [board.tsx](../client/src/components/board.tsx) filters the server's `legal` array by the selected piece and highlights destinations. The transfer button switches the highlighted moves to those with a trailing `D`. The client sends the complete move in one request. The only move choices are moving or shooting with an archer and selecting the arrow load for an archer drop.
3. `App.commitMove` sends the move and current `revision` to `POST /api/move`. The server checks the revision, then `Game::play` matches the string against the legal moves for the position.
4. The server records the move together with the side that played it, applies it with `Position::do_move`, increments `current` and `revision`, and returns a new snapshot. The GUI updates Redux and renders the new position.

The CLI and server use `Position::playable_moves` to include optional transfers and compatible standalone transfers. Search and perft use `GenType::Legal`. In check, search considers every legal combined transfer. Outside check, it considers a transfer only when the same move without a transfer would expose the crown. This includes moving a pinned piece or returning an arrow. The safety test uses the final position, accounting for a moving recipient, captured attackers and changed lines of attack. See the [rules](rules.md).

## Game record and current position

All requests share one `Game` through `Arc<Mutex<Game>>`. Every tab uses the same record and current position. Stopping the server discards the record.

| Field | Meaning |
|---|---|
| `startpos` | MFEN of the starting position. |
| `moves` | Entire record, including any continuation after the current position. Stored as `(Move, Side)` pairs and returned as strings. |
| `evaluations` | One entry per position, starting at index zero. Each contains the hybrid `static_value` and an optional `search_value`, both from Black's perspective. |
| `current` | Number of entries applied from the beginning. Zero denotes the starting position and `moves.len()` the end of the record. |
| `position` | Result of applying `moves[..current]` to `startpos`. Returned as `mfen`. |
| `revision` | Version number incremented when playing a move, setting the current index, or setting up a position. |

A standalone transfer takes up one entry, so the parity of the index cannot determine whose turn it is. For example, both entries in `D A2A3` belong to Black. [SideMenu.tsx](../client/src/components/SideMenu.tsx) reads the starting side from `startpos` and switches sides after every entry except a standalone transfer.

### Navigating and replacing a continuation

For `POST /api/current`, `Game::seek` calls `undo_move` or `do_move` until it reaches the requested index. It preserves the continuation.

Suppose the record is `B1A3 G7G6` and the user goes back to the first move. Selecting `G7G6` again advances `current` to 2. Selecting `A7A6` instead prompts for confirmation before the GUI sends `POST /api/move`. The server checks legality before truncating the record at `current` and appending the new move.

**The GUI checks whether the move matches the recorded continuation and asks for confirmation before replacing it.** Direct API clients should use `/api/current` to advance along an existing continuation.

`POST /api/board` starts a fresh record with the supplied MFEN or the initial position if omitted. `GET /api/board` returns just the current MFEN as plain text.

### Game files

The browser exports the complete move list from its snapshot. A JSON file contains the starting MFEN, moves in play order and optional search scores from Black's perspective. Index zero represents the starting position. Each subsequent entry corresponds to one move, including standalone transfers. Use `null` for an unsearched position.

```json
{
  "startpos": "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0",
  "moves": ["B1A3", "G7G6"],
  "search_values": [12, null, 7]
}
```

To import, send the file contents as `record` alongside the live game's `revision` in `POST /api/game`. The server replays the moves in a separate game, recomputes static evaluations and checks the revision again before replacing the shared game. The returned snapshot opens at the end of the record.

### Concurrent tabs

The GUI sends the last known `revision` with updates and analysis requests. If it differs from the server's revision, the server returns HTTP 409. The GUI discards analysis results and fetches the latest game state. The server does not push updates to other tabs. API clients can omit `revision`, which skips the conflict check when the request arrives.

## Position analysis

The server evaluates each new position once and keeps the scores when the cursor moves. Replacing a continuation drops its evaluations. A successful search of the current position caches its score at `current` after the revision check. This leaves the revision unchanged. Searches with an explicit `mfen` bypass this cache. The GUI updates the current graph point immediately from the search response.

Match settings belong to the browser tab. Each time the GUI receives a new position during a match, it checks the side to move in the MFEN. For an engine turn it searches and submits the chosen move using the usual revision checks. Stopping a match aborts the pending browser request. A search already running on the server can finish, but the browser will not submit its move. Errors and terminal positions return the tab to review mode.

The Analyze button sends the time limit (0.1–100 seconds) and revision to `POST /api/bestmove`.

1. Under the game lock, the server clones the current position and records the revision. If the request supplies an explicit `mfen`, the server parses that position instead.
2. The server releases the lock and runs `search` with `spawn_blocking`. Search makes and unmakes moves only on the analysis position.
3. After the search, the server checks the revision again. If the record or current index changed, it returns HTTP 409.
4. The response includes the best move in `mfen`, the subsequent principal variation in `pv`, and the score from the perspective of the side to move in `value`. The GUI prepends the best move to the variation for display. Scores for other moves in `root_moves` may be upper bounds.

The API and CLI report `depth` for the last completed iteration and `seldepth` for the deepest ply visited in that iteration, including quiescence. Total visits (`nodes`), nodes per second (`nps`), and elapsed milliseconds (`elapsed_ms` in the API, `time` in the CLI) include retries and interrupted work. The timer starts after evaluation and search table initialization. The GUI converts table occupancy (`hashfull`) from parts per thousand to a percentage.

In match mode, Alex submits the search result through the usual move submission path. If the root position has no legal moves or the first search iteration fails to finish in time, `search` returns `None`. The API result `resign` alone therefore cannot establish checkmate.

## Engine modules

| File | Responsibility |
|---|---|
| [types.rs](../crates/alex/src/types.rs) | Types and bit encodings for squares, sides, pieces, hands, and moves. Formats moves as strings. |
| [bitboard.rs](../crates/alex/src/bitboard.rs) | Precomputed movement and line tables. Accounts for blockers when calculating arrow paths and two-square heavy infantry advances. |
| [position.rs](../crates/alex/src/position.rs) | Reads and writes positions, makes and unmakes moves, locates crowned pieces, and detects attacks and checks. |
| [zobrist.rs](../crates/alex/src/zobrist.rs) | Generates reproducible 64-bit keys for piece placements, hands, transfer counts and the side to move. |
| [see.rs](../crates/alex/src/see.rs) | Estimates exchanges on one square using the least valuable attacker, including shots and ammunition changes. |
| [tt.rs](../crates/alex/src/tt.rs) | Caches search bounds, remaining depth and preferred moves by position key. |
| [movegen.rs](../crates/alex/src/movegen.rs) | Generates candidates by move type, handles check evasions, and filters for legality. |
| [movepick.rs](../crates/alex/src/movepick.rs) | Orders moves for search. Normally prioritizes high-value captures and generates evasions when in check. |
| [eval.rs](../crates/alex/src/eval.rs) | Evaluates material on the board and in hand, crown locations, square control, and crown transfer counts. |
| [search.rs](../crates/alex/src/search.rs) | Runs iterative deepening with alpha-beta search. At the depth limit, quiescence search examines captures or check evasions. |
| [perft.rs](../crates/alex/src/perft.rs) | Recursively makes and unmakes legal moves to count sequences reaching a given depth. |

### Keeping position data consistent

`Position::new()` creates an empty board. To obtain a playable position, call `parse::<Position>()` on an MFEN string such as the initial position. The engine maintains several representations for different lookups.

- `grid` maps squares to pieces. The 64-bit bitboards in `boards` and `sides` represent occupied squares by piece type and side. A1 is bit 0 and H8 is bit 63.
- `piece_list` and `piece_count` track locations and counts by side and type. The `index` array maps a square back to its entry in the piece list.
- `effects` counts attacks from ordinary movement. Archer shots and two-square heavy infantry advances depend on blockers, so the engine calculates them separately as needed.
- `states` stores a stack of information including checking pieces and blockers shielding the king or prince. It starts with one entry, grows by one for each move including a standalone transfer, and shrinks by one on undo.

Changing only `grid` leaves the other representations inconsistent. When changing the effects of a move, check `do_move` and `undo_move` together. Both search and history navigation depend on this pair.

### Mate in one

Following the approach in [YaneuraOu](https://github.com/yaneurao/YaneuraOu/blob/82dc23c24e7a2f94c6131499974924322c73771e/source/engine/yaneuraou-engine/yaneuraou-search.cpp), normal search probes for mate before pruning on a table miss outside check, except during singular verification. Quiescence probes after stand-pat and table cutoffs, before searching captures. Checked nodes already search evasions. At the root a proven mate, including a countercheck, is the only move searched and reported in `root_moves`. Search stops after depth one because all winning lines have the same score.

`Position::mate_in_one` filters steps and drops by checking squares. It also considers discovered checks, arrow returns and supplies. The engine plays each legal candidate, checks for a crown escape with the updated occupancy, and verifies that no legal evasion exists, including a combined crown transfer. The static evaluation remains unchanged.

### Iterative deepening

Each completed iteration supplies the preferred line and score for the next depth. A timeout unwinds all moves and preserves the last completed result.

- **Move ordering.** Bounded history scores reward cutoffs and penalize unsuccessful zero-window probes outside check. Quiet scores include a continuation indexed by the previous and current move types and destinations. Capture scores combine victim value with side, attacker, target and victim history. A shot exposes an arrow.
- **Aspiration windows.** Starting at depth four, the initial window extends 80 points on either side of the previous score. See the [hybrid parameter comparisons](search-experiments.md#hybrid-search-parameters). A fail-low or fail-high widens the corresponding side and retries the same depth. The widening increment doubles after each failure.
- **Principal variation search (PVS).** The first legal move uses the current window. Later moves use a zero window between alpha and alpha + 1. A score strictly inside the original window triggers a search with that window to establish the score and continuation.
- **Singular extension.** From depth six, test the first move when a matching-history lower or exact bound is at most three plies shallower. Search the alternatives at half depth against the bound minus 24 points per ply. If all fail low, extend that move by one ply, at most once per path. The exclusion node bypasses table cutoffs and writes. Track `singular_probes` and `singular_extensions`.
- **ProbCut.** In deep scouts outside check, try captures against beta plus 300 in quiescence and verify successful probes at child depth `depth - 4`. Count attempts, verifications and successes in `probcut_probes`, `probcut_verifications` and `probcut_cutoffs`. Skip transfers and repeated positions.
- **Internal iterative reductions.** Reduce a non-decisive scout by one ply when it has neither a table move nor a previous principal variation, has at least five plies left and is at least two plies below the root. Exclude checks. Store the reduced depth and count it in `iir_reductions`.
- **Correction history.** A search-local table indexed by side, crowns, infantry and hands adjusts normal static scores by at most 160 for pruning and improving comparisons. With at least two plies left, learn from quiet best moves with informative bounds, ignoring terminal scores, synthetic positions and saturated dependency filters. Raw evaluations, quiescence and GUI static scores remain unchanged. `correction_updates` counts changes to the table.
- **Null move pruning.** After finding a legal move, a zero-window node at least two plies below the root with depth five or more may pass if the static evaluation reaches beta. Skip checks, decisive bounds and positions with fewer than four friendly non-arrow pieces. Search the pass in a separate history with nested passes disabled. At depth eight or more, verify a cutoff with a reduced search of real moves.
- **Reverse futility pruning.** At a zero-window node with at most four plies left, the baseline margin above beta is 220 points per remaining ply. An improvement over the same side two plies earlier raises it to 260. At a predicted cut node without improvement it falls to 180 and the normal quiet move budget halves. Missing scores use the baseline. Scout searches predict a cutoff, then first replies alternate that prediction. The engine first verifies that a legal move exists, since immobility loses even outside check.
- **Late move pruning and futility pruning.** After the first legal move, search up to `3 + depth²` additional quiet moves. If the static score falls short of alpha by at least 240 points per remaining ply, search only `depth` additional quiet moves. Check late steps and drops for potential checks and repeated position keys before making them. Keep moves that reach a repetition and keep searching until at least one move scores above a forced loss.
- **Static exchange evaluation (SEE).** In zero-window quiescence searches and shallow normal scouts, skip captures estimated to lose more than 100 points. Keep checks, evasions, transfers and repetitions. The estimate considers only exchanges on the target square. Normal search counts these skips in `see_prunes` and requires a prior legal move scoring above a loss, at least two plies from the root and at most three plies left.
- **Late move reductions (LMR).** Starting with the second legal move at non-root nodes with at least three plies left, start with a two-ply reduction for quiet probes and reduce by up to four plies depending on depth and move number. Leave at least one reply. Wide windows and special moves (drops, shots, returns and supplies) each decrease the reduction by one ply. Combined quiet and continuation scores of at least 128 decrease the reduction by one ply. Scores of −128 or less increase it by one in zero-window searches, subject to the same four-ply cap. A reduced score above alpha must pass a full-depth zero-window search before it can cause a cutoff or trigger a full-window search.

Both futility rules and the quiet move limit apply only to zero-window nodes at least two plies from the root, outside check, with more than one friendly piece on the board and bounds away from win and loss scores. For move pruning and reductions, a quiet move must neither give nor evade check, capture a piece, nor transfer the crown. The root searches every candidate at its nominal depth unless the window fails high or the budget runs out. Selective search can miss a strong move, so fixed-depth results can differ from exhaustive search.

### Position identity and transpositions

`Position::zobrist_key()` combines the incremental board key with the current turn, both hands and both crown transfer counts. The board key distinguishes each archer load and every arrow on the board. The hand keys use the actual counts after a capture or drop, so a loaded archer in hand contributes an empty archer and its arrows separately. Counts of zero and two transfers grant different rights even though both put the crown on the king. Playing `D` followed by a shot produces the same key as the corresponding combined transfer and shot.

Normal and quiescence search check for repetition before using cached scores or static evaluation. The [threefold rule](rules.md#end-of-the-game) takes precedence. To stop cycles early, search also scores a second occurrence if both positions are strictly after the root. A return to the root itself still requires three occurrences. A draw scores zero and perpetual check scores a win for the defender. An explicit MFEN starts a new history.

Each search shares a table of 2²⁰ slots across iterative deepening passes. A lookup checks the entire key. Normal search uses a stored score for a cutoff when the bound proves the score lies outside the open alpha-beta window and the history since the last crown transfer matches. Scouts can also reuse bounds across real histories when a 64-bit filter of visited positions is disjoint from the new ancestors. The filter includes descendants, skipped repetition candidates and dependencies of table hits. Any adjudicated repetition or synthetic entry disables this relaxation. Collisions conservatively reject reuse. Earlier positions cannot recur because transfer counts only increase. Wide windows require equal remaining depth. Zero-window probes also accept deeper results. It searches in-window hits to build the principal variation. A stored move can still guide ordering across depths and histories, after the previous principal variation takes priority. Both normal and quiescence search reuse static evaluations in a separate position-only cache local to the evaluator and search. Zero-window quiescence uses a separate table of 2¹⁷ bounds (2¹² in training) with exact history matching. Compare `qtt_cutoffs` with `qtt_probes`. A material estimate cannot bound a neural score. After a capture the opponent’s actual stand-pat score can refute the move outside check. Test it after repetition detection and before the table lookup. `q_futility_prunes` counts zero-window stand-pat cutoffs below the quiescence root. `q_see_prunes` counts moves skipped by SEE.

### Checking legality

The CLI and server match each input move against the exact MFEN notation of the moves produced by `Position::playable_moves`. Both reject moves after repetition. The engine uses `is_legal` to filter generated candidates. Neither `is_legal` nor `is_pseudo_legal` alone validates arbitrary input.

## Checking changes

- **Movement and special moves.** Check attacks, candidate generation, and making and unmaking moves. The [engine test](../crates/alex/src/test.rs) plays random legal moves, checks board and attack data, and verifies that undo restores the previous position.
- **Legal move comparison.** Run `cargo test --release -p alex --test legal_moves` to compare the engine with a [coordinate-based reference generator](../crates/alex/tests/legal_moves.rs). It checks fixed positions and seeded random games for missing, extra and duplicate moves without external game files.
- **Notation.** Check Rust parsing and formatting, the CLI's accepted characters, GUI position decoding and move selection, and the server's `notation` function.
- **History and analysis.** The [server tests](../crates/alex-server/src/api.rs) cover replacing a continuation, standalone transfers, conflicts, preservation of the record during analysis, and special moves. The [README](../README.md#checks) lists the test and GUI check commands.

To compare move generation before and after a change, run `cargo run --release --bin alex-cli` from the repository root and enter the following lines in order.

```text
position startpos moves
perft 1
perft 2
perft 3
```

The current engine reports `nodes: 16`, `nodes: 256`, and `nodes: 4918` from the initial position. These counts exclude standalone crown transfers added by the GUI server. Use `perft 1 debug` to list each candidate. Press Ctrl+C to exit.

### Search diagnostics

See [timed search experiments](search-experiments.md) for the stage comparisons and the quiescence regression.

Use `position startpos moves` followed by `go 5 stats` in the CLI. The optional `info stats` line contains JSON. The best-move API exposes the same `iterations`, `nodes`, `rates` and `stats` fields. Rates are fractions from zero to one or `null` when the denominator is zero. Each completed iteration records depth, selective depth, nodes spent at that depth (including retries) and cumulative nodes. The aggregate counters include interrupted work. Use the following ratios when the denominator is nonzero.

| Metric | Numerator | Denominator |
|---|---|---|
| First move share of non-root normal move cutoffs | first_move_cutoffs | beta_cutoffs |
| Reduced probes requiring verification | lmr_researches | lmr_probes |
| Normal table hit rate | tt_hits | tt_probes |
| Normal table cutoff rate | tt_cutoffs | tt_probes |
| Quiescence table cutoff rate | qtt_cutoffs | qtt_probes |
| Quiescence share | qnodes | nodes |
| Failed aspiration attempts | fail_low + fail_high | aspiration_attempts |

Aspiration attempts count finished root passes from depth four, including retries. A reduced probe counts when started and a verification counts when requested. Compare cumulative nodes at a common depth across several positions. A smaller tree alone does not establish playing strength.
