#!/bin/sh
# Proves that Rust and Blood can use each other's files. In the container:
#
#   sh /src/blood/metrics/exchange/run.sh
#
# Both write the same samples to a store of their own, 160,000 of them in 32
# series. Then each reads the store of the other, goes on writing and packing
# there, and reads again. All answers must be the same, bit for bit.
set -e
here=/src/blood/metrics/exchange
work=/work/lanes/metrics-exchange
rm -rf "$work/stores"
mkdir -p "$work/rust/src" "$work/stores"
cp "$here/Cargo.toml" "$work/rust/"
cp "$here"/src/*.rs "$work/rust/src/"
cp /src/Cargo.lock "$work/rust/Cargo.lock"
cd "$work/rust"
export LIBSQLITE3_FLAGS="SQLITE_DQS=0 -USQLITE_ENABLE_MEMORY_MANAGEMENT SQLITE_ENABLE_DBPAGE_VTAB -DHAVE_FDATASYNC=1"
CC=clang CARGO_TARGET_DIR="$work/target" cargo build --release --offline --quiet -j 4
rust=$work/target/release/metrics-exchange

# The Blood side is a few tests that work on fixed folders. They are put into a
# copy of the package only here.
sh /src/blood/tools/b metrics check metrics > /dev/null
rm -rf "$work/blood"
cp -r /work/lanes/metrics "$work/blood"
cp "$here/steps.blood.in" "$work/blood/metrics/steps_tests.blood"
blood() { (cd "$work/blood" && command blood test --release -k "exchange: $1" 2>&1 | tail -12); }
same() {
    if cmp "$work/$1" "$work/$2"; then echo "$3: the same, $(wc -l < "$work/$1") lines"; else diff "$work/$1" "$work/$2" | head -8; fi
}

$rust write "$work/stores/rust" 0 1 2
blood "write a store"
python3 "$here/compare.py" "$work/stores/rust/metrics.db" "$work/stores/blood/metrics.db" || true

cp -r "$work/stores/rust" "$work/stores/rust-for-blood"
$rust answers "$work/stores/rust" 2 > "$work/rust-on-rust.txt"
$rust answers "$work/stores/blood" 2 > "$work/rust-on-blood.txt"
blood "answer on a store of rust"
same rust-on-rust.txt blood-on-rust.txt "answers of Rust and Blood on a store of Rust"
same rust-on-rust.txt rust-on-blood.txt "answers of Rust on a store of Rust and on one of Blood"

# Now each goes on with the store of the other.
$rust write "$work/stores/blood" 3
blood "go on with a store of rust"
$rust answers "$work/stores/blood" 3 > "$work/rust-after.txt"
blood "answer after going on"
same rust-after.txt blood-after.txt "answers after each went on with the store of the other"
