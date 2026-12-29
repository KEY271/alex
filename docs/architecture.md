# 内部構成と API

GUI と CLI は Rust の [alex](../crates/alex/src/lib.rs) を共用します。GUI の棋譜と表示位置はサーバーがメモリ上で管理し、CLI は独立した局面を持ちます。

| 構成要素 | 役割 |
|---|---|
| [クライアント](../client/src/App.tsx) | React で操作を受け付け、[API の応答](../client/src/utils/connect.ts)を Redux に保存する。 |
| [サーバー](../crates/alex-server/src/main.rs) | Axum で `static/` と `/api` を配信し、全タブで 1 つの [Game](../crates/alex-server/src/api.rs) を共有する。 |
| [CLI](../crates/alex-cli/src/main.rs) | 標準入力から局面設定、探索、手順数の計測を受け付ける。 |

## 局面の取得と更新

`GET /api/game` は開始局面 `startpos`、棋譜全体 `moves`、現在位置 `current`、現在の局面 `mfen`、評価値一覧 `evaluations`、合法手 `legal`、王手の有無 `check`、千日手の結果 `repetition`、更新番号 `revision` を返します。

`current` は開始局面から適用した手の数です。`0` が開始局面で、譲位だけの `D` も 1 件と数えます。手番は [MFEN](mfen.md) から読み取ります。

| API | 用途 |
|---|---|
| `GET /api/board` | 現在の局面を MFEN の文字列で取得する。 |
| `POST /api/board` | 指定した `mfen` から新しい棋譜を始める。省略時は初期局面。 |
| `POST /api/current` | `current` の位置へ移動する。以降の手も残る。 |
| `POST /api/move` | `legal` から選んだ指し手を `mfen` に指定する。合法手と照合後、現在位置より先の手と評価値を置き換える。 |
| `POST /api/game` | 棋譜を `record` に指定して読み込み、末尾へ移動する。`revision` は必須。 |
| `POST /api/bestmove` | `time`（0.1〜100 秒）を指定して現在の局面を解析する。`mfen` で別の局面も指定できる。 |

POST の本文は JSON です。直近の `revision` を添えると、別のタブなどで局面が変わった場合に HTTP 409 が返ります。その場合は `GET /api/game` で再取得します。

[盤面](../client/src/components/board.tsx)は `legal` を選択中の駒と譲位の有無で絞り込みます。記録済みの手をたどるときは `/api/current` を使います。指し直しの確認は GUI が行うため、API から直接 `/api/move` を呼ぶと確認なしで続きが置き換わります。

## 棋譜ファイル

```json
{
  "startpos": "cngkpgnc/llhhhhll/8/8/8/8/LLHHHHLL/CNGPKGNC b - 0 0",
  "moves": ["B1A3", "G7G6"],
  "search_values": [12, null, 7]
}
```

`search_values` は省略できます。先頭は開始局面、以降は各手の直後の探索値で、先手有利が正、未解析が `null` です。読み込み時は別の `Game` で全手を再生して静的評価値を計算し、検証と更新番号の再確認に成功した場合だけ共有棋譜を置き換えます。

## 解析と対局

サーバーは局面を複製してロックを解放し、`spawn_blocking` で探索します。終了後に更新番号を再確認します。現在局面の探索値は先手視点に直して `evaluations[current].search_value` に保存します。この保存では更新番号は変わりません。`mfen` を指定した解析は棋譜に保存しません。

応答の `mfen` は最善手、`pv` はその後の読み筋、`value` は**手番側から見た評価値**です。`root_moves` の候補には評価値の上限しか求まっていない手もあります。合法手がない場合も深さ 1 の探索が時間内に終わらない場合も `resign` が返るため、詰みの判定には `check` と `legal` を使います。

対局設定はタブごとに保持します。Alex の手番では解析結果を `/api/move` に送ります。対局を中断すると、サーバー側の探索が完了してもその手は送りません。

## エンジン

- [position.rs](../crates/alex/src/position.rs) の `Position::new()` は空盤です。対局には MFEN を `parse::<Position>()` で読み込みます。`do_move` と `undo_move` は盤面、ビットボード、駒の一覧、利き、局面履歴をまとめて更新します。
- [bitboard.rs](../crates/alex/src/bitboard.rs) では A1 がビット 0、H8 がビット 63 です。弓の射線と重歩兵の 2 マス前進は途中の駒に依存するため、通常の利きとは別に計算します。
- [movegen.rs](../crates/alex/src/movegen.rs) で候補を生成し、合法性を判定します。外部入力は `playable_moves` の表記と照合します。`read_move` や `is_legal` 単独では任意の入力を検証できません。
- [search.rs](../crates/alex/src/search.rs) は[評価関数](nnue.md)と[置換表](../crates/alex/src/tt.rs)を使って探索します。手順数や探索統計の確認方法は[探索の検証](search-experiments.md)を参照してください。
