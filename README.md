# Alex

Alex is a free Macedonian shogi engine with a graphical user interface (GUI).

Macedonian shogi is a shogi variant created by Hitoshi Iwaaki for his historical manga *Historie*, in which a character invents the game.

## Documentation

- [Rules of Macedonian shogi](docs/rules.md) covers the starting position, piece movement, archers and arrows, check, and crown transfers.
- [MFEN and move notation](docs/mfen.md) explains how to read and write positions and moves, with examples of special moves.
- [Architecture](docs/architecture.md) describes the GUI, server, and engine, how they handle moves and analysis, and how to check changes.
- [Training and matches](docs/training.md) explains how to reproduce the self-play pilot and compare evaluation weights.
- [NNUE experiments](docs/nnue.md) covers neural evaluation, dataset generation and the training runs.

## License

Alex is distributed under the GNU General Public License version 3 (GPL v3) because it includes code derived from [Stockfish](https://github.com/official-stockfish/Stockfish) and [Apery](https://github.com/HiraokaTakuya/apery_rust).

## Running the GUI

The GUI and CLI combine the embedded Stage 5 NNUE with a [classical endgame adjustment](docs/nnue.md#hybrid-evaluation) for large advantages. Inference runs on the CPU and requires no external model files.

Install stable Rust, Node.js with npm, and just. Run these commands from the repository root.

```sh
(cd client && npm ci)
just build
just run
```

Open http://127.0.0.1:3001. For development, run `cargo run --release --bin alex-server -- --server-only` and `just dev` in separate terminals. Vite proxies `/api` to the Rust server.

## Playing and reviewing a game

The Japanese GUI opens in review mode. The two buttons beside the move list are **Reset** and **Analyze**.

- **Play a match.** Choose a human or Alex for Black and White in the top bar, set the search time per move and start from the displayed position. The default is human Black against Alex. When you play White against Alex, the board turns to face you. You can also play locally with two humans or watch two engines. Stop the match to review the record. Reloading the page also returns to review mode.
- **Read the evaluation graph.** The blue line shows the static hybrid score for each position. Orange dots show the latest completed search at each position, before the suggested move. Positive values favor Black. Hover to inspect a score and click to jump to that position in review mode. The vertical marker tracks the displayed position.
- **Play a move.** Select a piece on the board or in hand, then click a highlighted square. To transfer the crown, press **譲位** first and then play a highlighted move. Press **取消** to cancel the transfer selection. If several moves are possible, choose between moving and shooting or select how many arrows to load into an archer.
- **Review the game.** Click a move to see the position immediately after it. Use the left and right arrow keys to step through the record, or Home and End to jump to either end. A standalone crown transfer occupies one row and leaves the same player to move.
- **Save a game.** Click **棋譜をエクスポート** to download a JSON file with the starting position, all moves and recorded search scores. The file includes the continuation even when you are reviewing an earlier move.
- **Load a game.** In review mode, click **棋譜をインポート**, select a JSON file and confirm replacement of the shared game. The server checks every move and opens the final position. If validation fails, the current game stays intact.
- **Change the continuation.** Replaying the next recorded move advances one row. Playing a different move replaces the rest of the record after confirmation.
- **Analyze a position.** Analyze shows the best move, score from the perspective of the side to move, search depth, and principal variation without changing the position.

The server keeps one game record in memory. All tabs share the record and the current position. Reloading the page retrieves the latest state. Resetting the game or stopping the server clears the record.

## Checks

```sh
cargo test --workspace --release --locked
(cd client && npm run lint && npm run build)
```
