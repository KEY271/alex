#!/usr/bin/env bash
source env.sh
exec 9>generate.lock
flock -n 9
trap 'echo "ERROR $(date -Is) line $LINENO"' ERR
mkdir -p games
echo 'a5c0a15549590f9affaae2c9dca4e103874393d9b5d318ea78985afc1e8cf54b  src/training/nnue/stage6.nnue' | sha256sum -c -
(cd src && cargo build --locked --offline --release -p alex-trainer && cargo test --locked --offline --release -p alex-trainer)
for ((i=0;i<100;i++)); do
 file=$(printf 'games/%03d.jsonl' "$i")
 if [[ ! -f $file ]]; then
   echo "$(date -Is) start $file"
   "$trainer" diverse 1000 5000 "$((2100000+i*1000))" 16 > "$file.partial"
   test "$(wc -l < "$file.partial")" = 1000
   mv "$file.partial" "$file"
 fi
 test "$(wc -l < "$file")" = 1000
 echo "$(date -Is) done $file"
done
touch generated
echo complete
