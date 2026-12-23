#!/bin/sh
# Builds every program that run.py compares, into /work/programs:
#
#   rust          the Rust as it ships, SQLite 3.53.2
#   rust-v3       the same with what Blood does by default: the newer
#                 processor's instructions and checked arithmetic
#   blood         the port, SQLite 3.55.0
#   blood-3532    the port on the Rust's SQLite: what is left is the language
#   bsqlite       the port on the SQLite written in Blood, where it works
set -e
out=/work/programs
mkdir -p $out
cd /src/blood/bench

sh build-rust.sh
cp /work/target-bench/release/bench $out/rust
cp /work/target-bench-v3/release/bench $out/rust-v3

sh build-blood.sh all $out/blood

# the same lane with the other library
rm -rf /work/on-3532
cp -r /work/lanes/all /work/on-3532
rm /work/on-3532/sqlite/vendor/libtssqlite.a
sh /src/blood/tools/vendor.sh crate /work/on-3532/sqlite/vendor
(cd /work/on-3532 && blood build bench.main --release -o $out/blood-3532 && strip $out/blood-3532)

sh on-bsqlite.sh build $out/bsqlite && strip $out/bsqlite || echo "bsqlite: not built"
ls -la $out
