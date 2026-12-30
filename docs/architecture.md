# 内部構成と API

GUI と CLI は Rust の [alex](../crates/alex/src/lib.rs) を共用します。GUI の棋譜と表示位置はサーバーがメモリ上で管理し、CLI は独立した局面を持ちます。

| 構成要素 | 役割 |
|---|---|
| [クライアント](../client/src/App.tsx) | React で操作を受け付け、[API の応答](../client/src/utils/connect.ts)を Redux に保存する。 |
| [サーバー](../crates/alex-server/src/main.rs) | Axum で `static/` と `/api` を配信し、全タブで 1 つの [Game](../crates/alex-server/src/api.rs) を共有する。 |
| [CLI](../crates/alex-cli/src/main.rs) | 標準入力から局面設定、探索、手順数の計測を受け付ける。 |

## 局面の取得と更新

`GET /api/game` は開始局面 `startpos`、選択中の手順 `moves`、現在位置 `current`、現在の局面 `mfen`、評価値一覧 `evaluations`、合法手 `legal`、王手の有無 `check`、千日手の結果 `repetition`、更新番号 `revision` を返します。

`line` は選択中の手順の番号です。本譜を 0 とし、分岐は作成順に 1 から番号を付けます。`forks` は選択中の手順にある分岐を手数ごとに返します。例えば `"2": {"selected": 1, "choices": [[0, "△歩g6"], [1, "△歩a6"]]}` は、2 手目に本譜の △歩g6 と分岐 1 の △歩a6 があり、後者を選んでいることを表します。分岐する前の評価値とコメントは全手順で共有します。

`current` は開始局面から適用した手の数です。`0` が開始局面で、譲位だけの `D` も 1 件と数えます。手番は [MFEN](mfen.md) から読み取ります。

棋譜の `notation` は `moves` と同じ順序で、各手の表示用の `text` と説明の `description` を持ちます。サーバーは指し手の追加時と棋譜の読み込み時に、各手の直前の合法手から移動元の省略を判定し、直後の局面から王手・詰みの記号を付けます。`outcome` は現在の局面の「先手勝ち」「後手勝ち」「千日手」のいずれかで、未終局なら `null` です。これらの表示項目は棋譜ファイルには保存しません。

| API | 用途 |
|---|---|
| `GET /api/board` | 現在の局面を MFEN の文字列で取得する。 |
| `POST /api/board` | 指定した `mfen` から新しい棋譜を始める。省略時は初期局面。 |
| `POST /api/current` | `current` の位置へ移動する。`line` を指定すると手順も切り替える。 |
| `POST /api/move` | `legal` から選んだ指し手を `mfen` に指定する。記録済みの手ならその手をたどり、途中で別の手を指した場合は分岐を作る。 |
| `POST /api/delete` | 選択中の手順の `ply` 手目と、そこから続く全手順を削除し、直前の局面に戻る。削除する総手数 `count` と `revision` は必須。 |
| `GET /api/record?revision=更新番号` | 本譜とすべての分岐を棋譜ファイルの形式で取得する。 |
| `POST /api/game` | 棋譜を `record` に指定して読み込み、本譜の末尾へ移動する。`revision` は必須。 |
| `POST /api/bestmove` | `time` に時間の上限（0.1 秒以上）を指定して現在の局面を検討する。`mfen` で別の局面も指定できる。 |
| `POST /api/bestmove/stream` | 深さごとの途中経過と最終結果を順に返す。`time` には秒数のほか `null`（上限なし）を指定できる。 |
| `POST /api/bestmove/stop` | `id` を指定し、該当する探索を切り上げる。 |

POST の本文は JSON です。直近の `revision` を添えると、別のタブなどで局面が変わった場合に HTTP 409 が返ります。配信開始後は後述の `error` で通知します。その場合は `GET /api/game` で再取得します。

[盤面](../client/src/components/board.tsx)は `legal` を選択中の駒と譲位の有無で絞り込みます。手順の切り替え時は共通の局面まで指し手を戻してから、選択した手順を再生します。

`deletions` は現在位置までに先手・後手が最後に指した手を新しい順に返します。各要素は手数 `ply`、指した側 `side`（`b` または `w`）、その手を含めて削除される総手数 `count` を持ちます。譲位だけの `D` では手番が変わりません。対局中は人間が指した最新の手を選びます。削除時はサーバーで総手数を再計算し、不一致なら HTTP 409 を返します。削除後は分岐番号を詰め、親の参照も更新します。

## 棋譜ファイル

```json
{
  "startpos": "cngkpgnc/llhhhhll/8/8/8/8/LLHHHHLL/CNGPKGNC b - 0 0",
  "moves": ["B1A3", "G7G6"],
  "search_values": [12, null, 7],
  "analysis_values": [10, -5, 9],
  "comments": ["評価値 +10（先手視点） 読み筋 ▲騎a3 △歩g6", null, null],
  "branches": [
    {"parent": 0, "from": 1, "moves": ["A7A6", "B2B3"], "analysis_values": [15, 8]}
  ]
}
```

本譜は従来と同じ形式です。`branches` は分岐があるときだけ保存します。`parent` は本譜または先に収録した分岐の番号、`from` は開始局面から親と共有する手数です。上の例では本譜の 1 手目 `B1A3` の後に `A7A6` と指して分岐します。分岐内の指し手・評価値・コメントは、分岐後の手だけを順に並べます。

対局の `search_values` と解析・検討の `analysis_values` はそれぞれ省略できます。旧形式の `search_values` は対局の値として扱います。本譜の先頭は開始局面、以降は各手の直後の探索値で、先手有利が正、未検討が `null` です。読み込み時は別の `Game` で全手を再生して静的評価値を計算し、検証と更新番号の再確認に成功した場合だけ共有棋譜を置き換えます。

`comments` は開始局面を先頭に、各局面のコメントを改行を含む文字列で保存します。解析時は先頭行が「評価値 +10（先手視点） 読み筋 ▲騎a3」のように符号付きの整数と ▲ または △ から始まる読み筋を含む自動生成形式なら、その行だけを上書きします。それ以外は元のコメントの前に解析結果を 1 行追加します。コメントのない局面は `null`、全局面にコメントがなければ配列を省略します。検討で `analysis_values` が変わってもコメントは保持します。

## 検討・解析・対局

サーバーは局面を複製してロックを解放し、`spawn_blocking` で探索します。終了後に更新番号を再確認します。現在局面の探索値は先手視点に直し、`score_kind` が `match`（既定）なら `evaluations[current].search_value`、`analysis`（検討）と `review`（解析）なら `evaluations[current].analysis_value` に保存します。この保存では更新番号は変わりません。`mfen` を指定した検討は棋譜に保存しません。

応答の `mfen` は最善手、`pv` はその後の読み筋、`value` は**手番側から見た評価値**です。`root_moves` の候補には評価値の上限しか求まっていない手もあります。合法手がない場合も深さ 1 の探索が時間内に終わらない場合も `resign` が返るため、詰みの判定には `check` と `legal` を使います。

どちらの検討 API も `multipv`（正の整数、省略時は 1）で読み筋の本数を指定できます。`variations` は、同じ深さで探索を完了した候補を評価値の高い順に並べた配列です。各要素に初手 `mfen`、評価値 `value`、初手に続く手順 `pv` が入ります。先頭の候補は応答直下の同名フィールドと一致します。探索対象の手が指定本数より少なければその数まで、`resign` なら空配列です。

各候補の `notation` は初手を含む手順全体に対応し、要素数は `pv` より 1 つ多くなります。`outcome` はその手順の最終局面の結果です。どちらも検討開始局面の複製に手順を適用して求めます。

各候補の `positions` は再生用の局面を MFEN で並べた配列です。先頭が検討開始局面で、`positions[i + 1]` が `notation[i]` の直後の局面です。再生ダイアログは選択時の候補を保持し、共有棋譜を操作する API を呼ばずに局面を切り替えます。

次の例では、現在の局面を 5 秒間検討し、上位 3 本を受け取ります。

```sh
curl -N -H 'Content-Type: application/json' \
  -d '{"time":5,"multipv":3}' http://127.0.0.1:3001/api/bestmove/stream
```

時間の上限を設けない場合も `time` は省略せず、`{"time":null,"multipv":3}` のように指定します。上限なしでも、エンジンの最大深さ（64）に達した場合などは終了します。

配信の応答ヘッダー `X-Search-Id` に探索番号が入ります。例えば番号が 7 なら、別の接続で `POST /api/bestmove/stop` に `{"id":7}` を送ると、その探索だけを切り上げます。停止要求の応答は受け付けた場合に `true`、既に終了している場合などは `false` です。最終結果は元の配信から受け取ります。対局中断などで配信を切断した場合、サーバーは切断を検知すると探索を中止します。

配信形式は NDJSON（`application/x-ndjson`）で、1 行に 1 件の JSON を返します。

| `type` | `data` の内容 |
|---|---|
| `info` | 深さが 1 段階完了するたびに、その時点の検討結果を返す。 |
| `bestmove` | 最終結果。最後に完了した深さの読み筋を採用し、探索局面数と時間には中断した反復も含める。 |
| `error` | 配信中の局面変更などを `status` と `message` で通知して終了する。 |

`info` と `bestmove` の `data` は通常の検討 API と同じ形式です。途中経過は表示だけに使い、評価値の保存と自動着手には最終結果を使います。最終結果を受信せずに通信が切れた場合は着手しません。

解析ではクライアントが開始局面から末尾まで `/api/current` で順に移動し、各局面で `score_kind: "review"` を指定して配信用 API を呼びます。解析の最終結果だけに `comment` を付け、同じ文字列を `evaluations[current].comment` に保存します。時間の上限は全局面で共通です。終局や譲位しかできない局面では探索しません。

検討・解析・対局の設定はタブ内で別々に保持します。Alex の手番では検討結果を `/api/move` に送ります。対局を中断すると、サーバー側の探索が完了してもその手は送りません。

## エンジン

- [position.rs](../crates/alex/src/position.rs) の `Position::new()` は空盤です。対局には MFEN を `parse::<Position>()` で読み込みます。`do_move` と `undo_move` は盤面、ビットボード、駒の一覧、利き、局面履歴をまとめて更新します。
- [bitboard.rs](../crates/alex/src/bitboard.rs) では A1 がビット 0、H8 がビット 63 です。弓の射線と重歩兵の 2 マス前進は途中の駒に依存するため、通常の利きとは別に計算します。
- [movegen.rs](../crates/alex/src/movegen.rs) で候補を生成し、合法性を判定します。外部入力は `playable_moves` の表記と照合します。`read_move` や `is_legal` 単独では任意の入力を検証できません。
- [search.rs](../crates/alex/src/search.rs) は[評価関数](nnue.md)と[置換表](../crates/alex/src/tt.rs)を使って探索します。手順数や探索統計の確認方法は[探索の検証](search-experiments.md)を参照してください。
