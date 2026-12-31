# 評価関数の学習と対戦

[alex-trainer](../crates/alex-trainer/src/main.rs) で自己対局と対戦を行い、Python で評価関数を学習します。GUI と CLI は [Stage 7 に終盤補正を加えた評価関数](nnue.md)を使います。[Stage 7 の学習](stage7.md)では、[専用スクリプト](../training/stage7/README.md)で Stage 6 を教師にした実験用のコピーを作成します。

[Stage 6 の学習](nnue-v2.md#速度を優先する場合)を再現できるよう、学習用の `generate`、`diverse`、`label`、`label-mixed` は補正前の Stage 5 を使います。

## 準備

Rust 安定版と Python、NumPy を用意します。NNUE の学習には PyTorch、従来型の評価関数の学習には SciPy も必要です。リポジトリのルートで、以下のコマンドを同じシェルから実行します。

```sh
cargo build --release --locked -p alex-trainer
trainer=target/release/alex-trainer
out=target/training
mkdir "$out"
```

実験ごとに新しい出力先を使います。`target/` 以下は `cargo clean` で消えるため、残すデータは別に保存してください。

**初期配置に注意してください。** 現在は各弓に矢が 2 本あります。学習用の棋譜に `startpos` がない場合は、各弓に矢が 1 本の初期配置で再生します。開始局面を書き換えると棋譜と教師データが対応しなくなります。

## NNUE の学習

`generate` の引数は対局数、1 手のノード数、最初の乱数シード、スレッド数です。`label` で各局面をより多いノード数で探索し、教師データを作ります。学習後は `check` で Rust と PyTorch の推論結果を照合します。

```sh
"$trainer" generate 1000 5000 130000 6 > "$out/games.jsonl"
"$trainer" label "$out/games.jsonl" 20000 6 > "$out/rows.jsonl"
python training/nnue/train.py "$out/rows.jsonl" "$out/model.nnue" \
    --mirror --feature-lr 0.00015 --check "$out/model.ref"
"$trainer" check "$out/model.nnue" "$out/model.ref"
```

- `generate` は初めの 4 手を一様に選び、その後も序盤の一部で探索上位の手から抽選します。序盤の長さや駒の使い方に幅を持たせるには [`diverse`](nnue-v2.md) を使います。
- `label` は棋譜を再生し、ランダムな序盤、同一局内の重複、王手中の局面、駒取りで評価が大きく変わる局面を除きます。探索が完了しなかった局面と勝敗が確定した局面も除外します。
- シードが 5 の倍数の対局は検証用です。学習目標は、手番側から見た対局結果と教師の探索値から求めた勝率の平均です。1,000 手で決着しなかった対局では教師の勝率だけを使います。

## 従来型の評価関数の学習

`selfplay` は従来型の評価関数で対局します。`extract` で特徴量を取り出し、[DEFAULT_WEIGHTS](../crates/alex/src/eval.rs) と同じ順序の整数 19 個を JSON に出力します。学習後にもう一度特徴量を抽出して、整数への丸めを含む評価値を検証します。

```sh
"$trainer" selfplay 1000 5000 10000 6 > "$out/classical.jsonl"
"$trainer" extract "$out/classical.jsonl" > "$out/features.jsonl"
python training/train.py "$out/features.jsonl" "$out/weights.json"
"$trainer" extract "$out/classical.jsonl" "$out/weights.json" > "$out/verify.jsonl"
python training/train.py "$out/verify.jsonl"
```

## 対戦による比較

`arena` の引数は序盤の組数、1 手のノード数、最初のシード、スレッド数、候補モデル、対戦相手です。モデルには NNUE または重みの JSON を指定できます。対戦相手を省略すると従来型の標準評価を使います。

```sh
"$trainer" arena 250 5000 200000 6 "$out/model.nnue" training/nnue/stage5.nnue \
    > "$out/arena.jsonl"
python training/report.py "$out/arena.jsonl"
```

上の例ではランダムに選んだ 8 手の序盤を 250 組使い、先後を入れ替えて計 500 局指します。学習とは別のシードを使います。合法手なしは負け、千日手は[ルール](rules.md)に従い、1,000 手で未決着なら引き分けです。深さ 1 の探索を完了できない場合は、全合法手の直後の静的評価値で手を選びます。
