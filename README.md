# Alex

Alex は、岩明均の漫画『ヒストリエ』に登場するマケドニア将棋の対局・検討ソフトです。ブラウザで人同士の対局、Alex との対局、棋譜の解析ができます。

## 起動

Rust 安定版、Node.js（npm を含む）、just を用意し、リポジトリのルートで次を実行します。

```sh
(cd client && npm ci)
just build
just run
```

ブラウザで [http://127.0.0.1:3001](http://127.0.0.1:3001) を開きます。[Stage 6 の評価モデル](docs/stage6.md)は組み込み済みで、CPU で動作します。

## 対局と検討

起動時は検討モードです。先手・後手の担当と 1 手の思考時間を選び、**対局開始**を押すと表示中の局面から始まります。**対局中断**で検討に戻ります。

- **指す**　盤上の駒か持ち駒を選び、光ったマスをクリックします。弓の移動と射撃、弓を打つときの矢の本数は、候補が複数あるときに選べます。譲位する場合は先に**譲位**を押します。
- **指し直す**　棋譜の行をクリックするか、左右キーで前後の局面に移ります。Home と End で先頭と末尾に移れます。途中で別の手を指すと、確認後にそれ以降の棋譜を置き換えます。
- **解析する**　局面を進めずに、最善手・手番側から見た評価値・探索深さ・読み筋を表示します。グラフは常に先手視点で、正の値が先手有利です。青線は静的評価値、橙の点はその局面での直近の探索値です。検討中はグラフからも局面に移れます。

**棋譜は全タブで共有され、リセットやサーバーの停止で消えます。** 「棋譜をエクスポート」で、表示位置より先の手と解析済みの評価値を含む棋譜全体を JSON に保存できます。検討中に「棋譜をインポート」で読み込むと、全手の検証後に共有棋譜を置き換えます。

## 資料

- [ルール](docs/rules.md)・[局面と指し手の表記（MFEN）](docs/mfen.md)
- [内部構成と API](docs/architecture.md)・[探索の検証](docs/search-experiments.md)
- [評価関数の学習と対戦](docs/training.md)・[NNUE と終盤補正](docs/nnue.md)・[整数版 NNUE](docs/nnue-v2.md)

## 開発

開発時は別々の端末で `cargo run --release --bin alex-server -- --server-only` と `just dev` を実行します。Vite が `/api` へのリクエストを Rust サーバーに転送します。

動作確認には次のコマンドを使います。

```sh
cargo test --workspace --release --locked
(cd client && npm run lint && npm run build)
```

## ライセンス

Alex は [Stockfish](https://github.com/official-stockfish/Stockfish) と [Apery](https://github.com/HiraokaTakuya/apery_rust) に由来するコードを含み、[GNU GPL v3](LICENSE) で配布しています。
