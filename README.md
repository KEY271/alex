# Alex

Alex is a free Macedonian shogi engine, including a graphical user interface (GUI).

Macedonian shogi is a shogi variant invented by Hitoshi Iwaaki, who writes a historical manga series *Historie*, and Macedonian shogi appears in *Historie* as a game invented by a character of it.

## License

Alex is free and distributed under the GNU General Public License version 3 (GPL v3) since there is source code derived from [Stockfish](https://github.com/official-stockfish/Stockfish) and [Apery](https://github.com/HiraokaTakuya/apery_rust).

## Running the GUI

Install Rust stable, Node.js with npm, and just. From the repository root, run

```sh
(cd client && npm ci)
just build
just run
```

Open http://127.0.0.1:3001. For development, run `cargo run --release --bin alex-server -- --server-only` and `just dev` in separate terminals. Vite proxies `/api` to the Rust server.

## 局面検討

- 駒または持ち駒を選び、強調表示されたマスを押すと着手します。射撃と移動の両方ができる場合や、弓に装填する矢の本数を選べる場合は選択肢が出ます。
- 棋譜の行を押すとその手を指した直後の局面を表示します。左右の矢印キーで一手ずつ、Home / End で先頭・末尾に移動できます。単独の譲位は手番を変えず、棋譜には一行として記録します。
- 途中で元と同じ手を指すと一手進みます。別の手を指すと確認後に後続の棋譜が置き換わります。
- 「解析する」は局面を進めずに最善手、手番側から見た評価値、探索深さ、読み筋を表示します。「最善手」はその手を実行します。未解析の場合や考慮時間を変更した場合は、探索してから指します。
- サーバーは一つの棋譜をメモリ上に保持します。ブラウザーを再読み込みすると最新の局面が復元されます。全タブで棋譜と表示位置を共有し、リセットまたはサーバーの終了で棋譜が消えます。

## Checks

```sh
cargo test --workspace --release --locked
(cd client && npm run lint && npm run build)
```
