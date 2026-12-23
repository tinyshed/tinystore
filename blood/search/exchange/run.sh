#!/bin/sh
# Proves that Rust and Blood can use each other's files. In the container:
#
#   sh /src/blood/search/exchange/run.sh
#
# Both make the same changes to a store of their own, then change and search
# each other's. The tables of the two must be the same, and so must all answers.
set -e
here=/src/blood/search/exchange
work=/work/lanes/search-exchange
rm -rf "$work/stores"
mkdir -p "$work/rust/src" "$work/stores"
cp "$here/Cargo.toml" "$work/rust/"
cp "$here"/src/*.rs "$work/rust/src/"
cp /src/Cargo.lock "$work/rust/Cargo.lock"
cd "$work/rust"
CC=clang CARGO_TARGET_DIR="$work/target" cargo build --release --offline --quiet -j 4
rust=$work/target/release/search-exchange

# The Blood side is a few tests that work on fixed folders. They are put into a
# copy of the package only here.
sh /src/blood/tools/b search check search > /dev/null
rm -rf "$work/blood"
cp -r /work/lanes/search "$work/blood"
cp "$here/steps.blood.in" "$work/blood/search/steps_tests.blood"
blood() { (cd "$work/blood" && command blood test --release -k "exchange: $1" 2>&1 | tail -5); }
same() { cmp "$work/$1" "$work/$2" && echo "$3: the same"; }

$rust build "$work/stores/rust" &
blood "build a store"
wait
python3 "$here/compare.py" "$work/stores/rust/search.db" "$work/stores/blood/search.db"

cp -r "$work/stores/rust" "$work/stores/rust-for-blood"
$rust answers "$work/stores/rust" > "$work/rust-on-rust.txt" &
$rust answers "$work/stores/blood" > "$work/rust-on-blood.txt" &
blood "answer on a store of rust"
wait
same rust-on-rust.txt blood-on-rust.txt "answers of Rust and Blood on a store of Rust"
same rust-on-rust.txt rust-on-blood.txt "answers of Rust on a store of Rust and on one of Blood"

# now each changes the store of the other
$rust more "$work/stores/blood" &
blood "change a store of rust"
wait
$rust answers "$work/stores/blood" > "$work/rust-after.txt" &
blood "answer after the change"
wait
same rust-after.txt blood-after.txt "answers after each changed the store of the other"
