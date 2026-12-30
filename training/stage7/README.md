# Stage 7 の本番学習

Stage 6 を教師に、シード 2100000〜2199999 で 10 万局を生成します。自己対局は各手 5,000 ノードです。1 局あたり最大 128 局面を抽出し、探索未完了、深さ 1 以下、静的評価値との差が 500 以上の局面と、残りの約 5% を 20,000 ノードで再探索します。詰み評価は学習から除外します。

シードが 5 の倍数の 2 万局を検証用に取り分けます。学習側の勝敗が判明した局面で温度を推定し、教師評価の重みを 50%、25%、75% として各 4 エポック学習します。手数上限に達した対局では教師評価のみを使います。

## 新しい実験の実行

Linux で Bash、Rust、Git、patch、flock、CUDA 版 PyTorch と NumPy を使います。実行用の仮想環境を有効にするか、環境変数 `PYTHON` に Python の絶対パスを指定してください。ビルドはオフラインで行うため、先に依存パッケージを取得します。

リポジトリのルートで以下を実行します。準備スクリプトは静止探索の変更を含む `974f936` から実験専用のコピーを作り、そこだけに教師と序盤の変更を適用します。時間制限付きの比較には別のコピーを使います。

```bash
set -e
mkdir -p records
bash training/stage7/prepare.sh records/stage7-new
cd records/stage7-new
(cd src && cargo fetch --locked)
bash timed.sh
bash generate.sh >>generate.log 2>&1
bash production.sh >>production.log 2>&1
```

本番機では生成を tmux の `alex-stage7-generate` で実行し、後続処理を別セッションで待機させています。上記のように順番に実行する場合は、生成完了を示す `generated` が既にあるため tmux は不要です。

## 結果の確認

- `games/` と `rows/` に各 1,000 局ずつ棋譜と教師データを保存します。
- `coverage.json` に局面分布、`calibration.json` に推定温度と検証誤差を保存します。
- `models/` の各条件で 0.5、1、2、3、4 エポックのモデルを出力し、Rust で推論結果を照合します。
- Stage 6 戦で上位 3 モデルを選び、総当たりで決めた候補を別の序盤で Stage 6 と比較します。固定ノードで 1,000 局、終盤補正を含む 1 手 50 ミリ秒の対戦で 400 局を行い、結果を `arena/result.json` に保存します。
