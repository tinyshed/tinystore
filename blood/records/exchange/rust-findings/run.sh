#!/bin/sh
# Shows on the unmodified Rust what the review found in both, by the numbers of
# notes/reviews/records-neon.md, see notes/rust.md. In the container:
#
#   sh /src/blood/records/exchange/rust-findings/run.sh
set -e
here=/src/blood/records/exchange/rust-findings
work=/work/lanes/records-rust-findings
mkdir -p "$work/src"
cp "$here/Cargo.toml" "$work/"
cp "$here/src/main.rs" "$work/src/"
cp /src/Cargo.lock "$work/"
cd "$work"
export LIBSQLITE3_FLAGS="SQLITE_DQS=0 -USQLITE_ENABLE_MEMORY_MANAGEMENT SQLITE_ENABLE_DBPAGE_VTAB -DHAVE_FDATASYNC=1"
CC=clang CARGO_TARGET_DIR="$work/target" cargo build --release --offline --quiet -j 4
"$work/target/release/rust-findings"
