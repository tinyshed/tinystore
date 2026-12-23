#!/bin/sh
# Builds the Rust side twice: as it ships, and with what Blood does by default,
# the newer processor's instructions and checked arithmetic.
set -e
cd /src/blood/bench/rust
export CC=clang CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
CARGO_TARGET_DIR=/work/target-bench cargo build --release 2>&1 | tail -40
[ "$1" = quick ] || CARGO_TARGET_DIR=/work/target-bench-v3 RUSTFLAGS="-C target-cpu=x86-64-v3 -C overflow-checks=yes" cargo build --release 2>&1 | tail -3
