#!/bin/sh
# Proves that Rust and Blood can use each other's files. In the container:
#
#   sh /src/blood/records/exchange/run.sh
#
# The Rust writes 12,000 events and deletes some. Blood reads them and copies
# them to a store of its own. Then each goes on with the store of the other,
# appending, packing and merging. After each step both print every event and what
# counts and the most frequent values are: it must be the same.
#
# `run.sh keep` also makes testdata/today.db anew and says what
# tests/released_tests.blood must expect of it.
set -e
here=/src/blood/records/exchange
work=/work/lanes/records-exchange
rm -rf "$work/stores"
mkdir -p "$work/rust/src" "$work/stores"
cp "$here/Cargo.toml" "$work/rust/"
cp "$here"/src/*.rs "$work/rust/src/"
cp /src/Cargo.lock "$work/rust/Cargo.lock"
cd "$work/rust"
export LIBSQLITE3_FLAGS="SQLITE_DQS=0 -USQLITE_ENABLE_MEMORY_MANAGEMENT SQLITE_ENABLE_DBPAGE_VTAB -DHAVE_FDATASYNC=1"
CC=clang CARGO_TARGET_DIR="$work/target" cargo build --release --offline --quiet -j 4
rust=$work/target/release/records-exchange

if [ "$1" = keep ]; then
    $rust write "$work/stores/small" 16
    $rust events "$work/stores/small" > "$work/small.txt"
    cp "$work/stores/small/records.db" "$here/../testdata/today.db"
    python3 -c 'import sys, zlib; text = open(sys.argv[1], "rb").read(); print(text.count(b"\n"), "events, CRC-32", zlib.crc32(text))' "$work/small.txt"
fi

# The Blood side is two tests that work on fixed folders. They are put into a
# copy of the package only here.
sh /src/blood/tools/b records check records > /dev/null
rm -rf "$work/blood"
cp -r /work/lanes/records "$work/blood"
cp "$here/steps.blood.in" "$work/blood/records/steps_tests.blood"
blood() { (cd "$work/blood" && command blood test --release -k "exchange: $1" 2>&1 | tail -12); }
same() {
    if cmp "$work/$1" "$work/$2"; then echo "$3: the same, $(wc -l < "$work/$1") lines"; else diff "$work/$1" "$work/$2" | head -8; fi
}

$rust write "$work/stores/rust" 40
cp -r "$work/stores/rust" "$work/stores/rust-for-blood"
$rust answers "$work/stores/rust" > "$work/rust-on-rust.txt"
blood "copy a store of rust"
same rust-on-rust.txt blood-on-rust.txt "answers of Rust and Blood on a store of Rust"
$rust answers "$work/stores/blood" > "$work/rust-on-blood.txt"
same rust-on-rust.txt rust-on-blood.txt "answers of Rust on a store of Rust and on one of Blood"

# Now each goes on with the store of the other.
$rust more "$work/stores/blood"
$rust answers "$work/stores/blood" > "$work/rust-after.txt"
blood "go on with a store of rust"
same rust-after.txt blood-after.txt "answers after each went on with the store of the other"
