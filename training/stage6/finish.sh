#!/usr/bin/env bash
# From ~/alex-data/stage6. Launch in a second tmux session alongside generate.sh.
set -euo pipefail
trap 'echo "$(date -Is) failed at line $LINENO"' ERR
py=${PYTHON:-"$HOME/alex-data/stage3/.venv/bin/python"}
export LD_LIBRARY_PATH="$HOME/alex-data/stage3/dxg${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
trainer=src/target/release/alex-trainer
scripts=src/training/stage6
until grep -qx complete generate.log; do
    tmux has-session -t alex-stage6 || grep -qx complete generate.log
    sleep 60
done
echo "$(date -Is) labeling"
bash "$scripts/label.sh" > label.log 2>&1
options=(--production)
if [[ ${LABEL_MODE:-label} == label-mixed ]]; then options+=(--mixed); fi
if [[ ${LABEL_MODE:-label} == label-fast ]]; then options+=(--fast); fi
"$py" -u "$scripts/inspect_data.py" rows coverage.json "${options[@]}" > coverage.log
cat coverage.json
mkdir -p models
for name in pair legacy threats-scaled crown threats royal wide; do
    echo "$(date -Is) training $name"
    arch=${name%-scaled}
    scale=1
    if [[ "$name" == threats-scaled ]]; then scale=0.05; fi
    dest="models/$name"
    if [[ ! -f "$dest/metrics.json" ]]; then
        for device in cuda cuda cpu; do
            if "$py" -u "$scripts/fit.py" rows "$dest" --arch "$arch" --device "$device" \
                --context-scale "$scale" >> "models/$name.log" 2>&1; then
                break
            fi
            echo "$(date -Is) $device training attempt failed for $name"
            sleep 5
        done
    fi
    cat "$dest/metrics.json"
    for checkpoint in p025 p050 p100; do
        "$trainer" check "$dest/$checkpoint.nnue" "$dest/$checkpoint.ref"
    done
done
echo "$(date -Is) starting paired matches"
"$py" -u "$scripts/arena.py" models arena --controls controls | tee arena.log
echo "$(date -Is) complete"
