#!/bin/sh
# Shows a bug of the Rust, not of the port: `top` and aggregates count events
# twice while segments merge, see notes/rust.md. In the container:
#
#   sh /src/blood/records/exchange/double-count/run.sh
set -e
work=/work/lanes/records-double-count
mkdir -p "$work/src"
cp /src/blood/records/exchange/double-count/Cargo.toml "$work/"
cp /src/blood/records/exchange/double-count/src/main.rs "$work/src/"
cp /src/Cargo.lock "$work/"
cd "$work"
export LIBSQLITE3_FLAGS="SQLITE_DQS=0 -USQLITE_ENABLE_MEMORY_MANAGEMENT SQLITE_ENABLE_DBPAGE_VTAB -DHAVE_FDATASYNC=1"
CC=clang CARGO_TARGET_DIR="$work/target" cargo build --release --offline -j 4 2>&1 | { grep -v Compiling || true; }
echo "== 4 MiB and more to read: several snapshots"
"$work/target/release/double-count" 40
echo "== under 4 MiB: one snapshot"
"$work/target/release/double-count" 4
rm -rf /tmp/double-count-[0-3]
