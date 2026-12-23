#!/bin/sh
# Writes unicode_tables.blood and the test data again, from the same crates the
# Rust engine uses. Run it in the container:
#
#   sh /src/blood/search/generate/run.sh tables > text/unicode_tables.blood
#   sh /src/blood/search/generate/run.sh words 300 > text/testdata/words.txt
set -e
here=/src/blood/search/generate
to=/work/lanes/search-generate
mkdir -p "$to/src"
cp "$here/Cargo.toml" "$to/"
cp "$here"/src/*.rs "$to/src/"
# the same versions as the engine's
cp /src/Cargo.lock "$to/Cargo.lock"
# The crate keeps its word classes to itself, so we take its table as a file.
cp /usr/local/cargo/registry/src/*/unicode-segmentation-1.12.0/src/tables.rs "$to/src/segmentation_tables.rs"
cp /src/crates/tinystore/src/search/analyzer.rs "$to/src/analyzer.rs"
cd "$to"
CARGO_TARGET_DIR="$to/target" cargo build --release --offline --quiet -j 4 >&2
exec "$to/target/release/search-generate" "$@"
