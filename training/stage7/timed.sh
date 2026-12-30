source env.sh
mkdir -p clock/src
cp -R src/crates src/Cargo.* clock/src/
ln -sfn "$PWD/src/training" clock/src/training
patch -d clock/src -p1 < src/training/stage7/timed.patch
(cd clock/src && cargo build --release --locked --offline -p alex-trainer -j 3)
