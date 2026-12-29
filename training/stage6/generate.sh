#!/usr/bin/env bash
# Run in a dedicated experiment directory containing the source tree in src/.
set -euo pipefail
mkdir -p games
nodes=5000
if [[ ${LABEL_MODE:-label} == label-fast ]]; then nodes=2000; fi
# One-arrow runs predate the startpos field. Do not append to those runs.
for shard in games/*.jsonl rows/*.jsonl; do
    if [[ -f "$shard" ]] && ! grep -qm1 '"startpos":' "$shard"; then
        echo "Legacy shard $shard. Use a fresh directory for two-arrow games." >&2
        exit 1
    fi
done
for ((i=0; i<100; i++)); do
    file=$(printf 'games/%03d.jsonl' "$i")
    if [[ ! -f "$file" ]]; then
        src/target/release/alex-trainer diverse 1000 "$nodes" "$((1000000+i*1000))" 16 > "$file.partial"
        test "$(wc -l < "$file.partial")" = 1000
        mv "$file.partial" "$file"
    fi
    test "$(wc -l < "$file")" = 1000
    echo "$(date -Is) $file"
done
echo complete
