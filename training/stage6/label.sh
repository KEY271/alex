#!/usr/bin/env bash
# Run after generation. Complete shards can be reused after interruption.
set -euo pipefail
mkdir -p rows
mode=${LABEL_MODE:-label}
nodes=20000
case "$mode" in
    label|label-mixed) ;;
    label-fast) mode=label; nodes=2000 ;;
    *) echo "Invalid label mode" >&2; exit 1 ;;
esac
for ((i=0; i<100; i++)); do
    name=$(printf '%03d.jsonl' "$i")
    test "$(wc -l < "games/$name")" = 1000
    if [[ $nodes == 2000 ]] && grep -qv '"nodes":2000,' "games/$name"; then
        echo "Expected 2000-node games in $name" >&2
        exit 1
    fi
    if [[ ! -f "rows/$name" ]]; then
        src/target/release/alex-trainer "$mode" "games/$name" "$nodes" 16 > "rows/$name.partial"
        test "$(wc -l < "rows/$name.partial")" = 1000
        mv "rows/$name.partial" "rows/$name"
    fi
    test "$(wc -l < "rows/$name")" = 1000
    echo "$(date -Is) $name"
done
echo complete
