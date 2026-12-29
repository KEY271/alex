# 整数版 NNUE

GUI と CLI は整数版の `threats` を使います。[学習手順](training.md)の `train.py` または `sweep.py` に `--arch` で構成を指定します。省略時は[浮動小数点版](nnue.md)の `legacy` です。`alex-trainer check` と `arena` は両形式を扱えます。

## モデル構成

各列の数値は片方の視点で使う特徴量の出力次元です。

| ID | `--arch` | 盤面 | 王・王子の周辺 | 駒同士の利きや弓の射線 |
|---:|---|---:|---:|---:|
| 0 | `wide` | 512 | 0 | 0 |
| 1 | `pair` | 512 | 0 | 0 |
| 2 | `crown` | 512 | 0 | 0 |
| 3 | `royal` | 448 | 64 | 0 |
| 4 | `threats` | 384 | 64 | 64 |

- `wide` は両視点の出力を連結して 1,024 → 32 → 32 → 1 の全結合層に通します。他の構成は各出力を前半と後半に分けて要素ごとに掛け、両視点で計 512 個の値にします。隠れ層では 0〜1 に制限した値とその二乗を使います。[Stockfish の NNUE](https://github.com/official-stockfish/Stockfish/blob/master/src/nnue/nnue_architecture.h) を参考にしています。
- `crown`、`royal`、`threats` は自分の王冠が A〜D 筋に来るよう左右をそろえます。ランダムな左右反転は行いません。王冠の位置を 8 区域に分けた駒配置・持ち駒と、王冠からの各駒の相対位置を追加します。`--context-scale` はこの 2 種類の特徴量の倍率で、既定値は 1 です。
- `royal` と `threats` は、王と王子の周囲 8 マスの占有、利き、移動範囲、譲位の可否などを使います。`threats` は攻撃側と標的の組、射線上の最初の駒までの距離、矢の回収・補給・弓打ちの可能性も使います。[特徴量の計算](../crates/alex/src/nnue/geometry.rs)は Rust と Python で共通です。

## 学習と照合

[NNUE の学習](training.md)で作った `rows.jsonl` を使う例です。リポジトリのルートで実行します。

```sh
out=target/training
python training/nnue/train.py "$out/rows.jsonl" "$out/royal.nnue" \
    --arch royal --epochs 1 --feature-lr 0.00015 --check "$out/royal.ref"
target/release/alex-trainer check "$out/royal.nnue" "$out/royal.ref"
python -B -m unittest discover -s training/nnue
```

## ファイル形式と量子化

識別子 `ALXNNUE2` の後に構成 ID（`u32`）、正の評価値スケール（`f32`）、盤面の埋め込みとバイアス、構成に応じた追加の埋め込み（587 × 32、3,442 × 64）、全結合 3 層の重みとバイアスが続きます。数値はリトルエンディアンです。

| 対象 | 型 | 倍率 |
|---|---|---:|
| 埋め込みと盤面のバイアス | `i16` | 4,096 |
| 全結合層の重み | `i8` | 256 |
| 全結合層のバイアス | `i32` | 65,280 |

加算には `i32` を使います。活性値は 0〜1 に制限して 0〜255 の整数に丸め、要素同士の積も同じ尺度に戻します。最後に評価値スケールを適用するときだけ浮動小数点に変換します。

## 大規模な自己対局

`diverse` はシードに応じて、序盤を一様に選ぶ 2 種類（4 手、12 手）、王冠の前進や移動を優先する 20 手、譲位を優先する 8 手、弓矢の操作を優先する 16 手を使い分けます。`label` はこの形式に限り、1 局から最大 128 局面を抽出します。そのうち最大 32 局面はどちらかの王冠が自陣の奥から 3 段目以降にある局面を優先します。

[一括処理スクリプト](../training/stage6/)は 10 万局を 1,000 局ずつ生成し、教師データ作成、学習、照合、対戦を行います。専用の作業ディレクトリにリポジトリを `src/` として置き、NumPy と PyTorch を使える Python のパスを環境変数 `PYTHON` に設定します。

```sh
(cd src && RUSTFLAGS="-C target-cpu=native" cargo build --release --locked -p alex-trainer)
"$PYTHON" -B -m unittest discover -s src/training/stage6
bash src/training/stage6/generate.sh > generate.log 2>&1
bash src/training/stage6/finish.sh > finish.log 2>&1
```

同じ作業ディレクトリで再実行すると完了済みの棋譜、モデル、対戦結果を再利用します。入力や設定を変える場合は別のディレクトリを使ってください。

### 速度を優先する場合

新しい作業ディレクトリで、生成と学習の両方に同じ設定を指定します。

```sh
export LABEL_MODE=label-fast
bash src/training/stage6/generate.sh > generate.log 2>&1
bash src/training/stage6/finish.sh > finish.log 2>&1
```

自己対局と教師付けをともに 2,000 ノードで行います。完了した探索値は深さ 1 でも使い、候補手からの抽選などで探索値がない局面だけ同じ予算で探索します。評価差による早期終局や終盤の探索量削減は行いません。`inspect_data.py --production --fast` で初期配置と探索予算を検査します。

### 一部の局面を深く再探索する場合

全局面を 20,000 ノードで再探索する代わりに、上の手順の最後の行を次のように変更できます。別の方式で作成済みの `rows/` がない作業ディレクトリを使ってください。

```sh
LABEL_MODE=label-mixed bash src/training/stage6/finish.sh > finish.log 2>&1
```

`alex-trainer label-mixed games.jsonl 20000 16` は、`diverse` が記録した Stage 5 の探索値のうち深さ 2 以上のものを使います。深さ 1 以下、候補手からの抽選などで探索値がない場合は 20,000 ノードで再探索します。自己対局は毎手 5,000 ノードの設定を維持し、評価差による早期終局は行いません。終局条件と 1 局あたり最大 128 局面の抽出規則は共通です。

出力の `nodes` は自己対局時の予算、`retry_nodes` は再探索時の予算、`retries` は不採用分も含む再探索回数です。`deep_rows` には再探索して採用した局面の `rows` 内の添字を 0 始まりで記録します。`inspect_data.py --production --mixed` は矢 2 本の初期配置、両方の探索予算、再探索した局面の記録を検査します。
