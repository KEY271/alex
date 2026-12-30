set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
export RUSTFLAGS="-C target-cpu=native"
py=${PYTHON:-python3}
trainer=src/target/release/alex-trainer
