#!/usr/bin/env bash
# Run after generation. Complete shards can be reused after interruption.
set -euo pipefail
mkdir -p rows
for ((i=0; i<100; i++)); do
    name=$(printf '%03d.jsonl' "$i")
    test "$(wc -l < "games/$name")" = 1000
    if [[ ! -f "rows/$name" ]]; then
        src/target/release/alex-trainer label "games/$name" 20000 16 > "rows/$name.partial"
        test "$(wc -l < "rows/$name.partial")" = 1000
        mv "rows/$name.partial" "rows/$name"
    fi
    test "$(wc -l < "rows/$name")" = 1000
    echo "$(date -Is) $name"
done
echo complete
