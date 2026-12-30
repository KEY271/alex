#!/usr/bin/env bash
source env.sh
exec 8>production.lock
flock -n 8
trap 'echo "ERROR $(date -Is) line $LINENO"' ERR
if [[ -f completed ]]; then exit 0; fi
d=src/training/stage7
echo "$(date -Is) waiting for 100000 games"
while [[ ! -f generated ]]; do
    if ! tmux has-session -t =alex-stage7-generate 2>/dev/null && [[ ! -f generated ]]; then
        echo "$(date -Is) generation stopped before completion"
        exit 1
    fi
    sleep 30
done
test -f generated
mkdir -p rows
for ((i=0;i<100;i++)); do
    file=$(printf '%03d.jsonl' "$i")
    test "$(wc -l < "games/$file")" = 1000
    if [[ ! -f rows/$file ]]; then
        echo "$(date -Is) label $file"
        "$trainer" label-mixed "games/$file" 20000 16 > "rows/$file.partial"
        test "$(wc -l < "rows/$file.partial")" = 1000
        mv "rows/$file.partial" "rows/$file"
    fi
    test "$(wc -l < "rows/$file")" = 1000
done
echo "$(date -Is) validate and calibrate"
"$py" -u "$d/inspect_data.py" rows coverage.json --mixed --production
"$py" -u "$d/fit.py" rows calibration.json
for weight in 50 25 75; do
    out=models/m$weight
    if [[ ! -s $out/metrics.json ]]; then
        echo "$(date -Is) train $out"
        "$py" -u "$d/fit.py" rows calibration.json --mix ".$weight" --out "$out"
    fi
    for p in "$out"/p{050,100,200,300,400}.nnue; do
        "$trainer" check "$p" "${p%.nnue}.ref"
    done
done
echo "$(date -Is) arena"
"$py" -u "$d/arena.py" models arena
test -s arena/result.json
touch completed
echo "$(date -Is) complete"
