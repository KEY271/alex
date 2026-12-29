#!/usr/bin/env bash
# Run in a dedicated experiment directory containing the source tree in src/.
set -euo pipefail
mkdir -p games
for ((i=0; i<100; i++)); do
    file=$(printf 'games/%03d.jsonl' "$i")
    if [[ ! -f "$file" ]]; then
        src/target/release/alex-trainer diverse 1000 5000 "$((1000000+i*1000))" 16 > "$file.partial"
        test "$(wc -l < "$file.partial")" = 1000
        mv "$file.partial" "$file"
    fi
    test "$(wc -l < "$file")" = 1000
    echo "$(date -Is) $file"
done
echo complete
