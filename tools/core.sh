#!/bin/sh
# Builds `tinystore` and the core three times, for Bun and Go, for Node and for
# Python, into the directory given: a release's target, which TRIPLE names, and
# what CI runs every SDK's suite over.
#
#     sh tools/core.sh <directory>
#
#     bin/tinystore        the command line
#     lib/<library>        the C ABI, for bun:ffi and Go
#     lib/tinystore.node   Node's addon
#     python/_core.*       Python's tinystore._core
#
# Every build names the same two packages, since Cargo joins the features of
# the packages it is given: with the command line left out of one, the library
# would be compiled again with fewer, where it is compiled once and linked three
# times. CI counts that it is once.
set -eu

out=$1
built=${CARGO_TARGET_DIR:-target}/release
if [ -n "${TRIPLE:-}" ]; then
	built="${CARGO_TARGET_DIR:-target}/$TRIPLE/release"
fi
# macOS's sh, bash 3.2, misreads a quoted pattern inside "$(...)", so none is there
host=$(rustc -vV | grep '^host:' | cut -d ' ' -f 2)
case "${TRIPLE:-$host}" in
*-windows-*) exe=tinystore.exe library=tinystore_ffi.dll module=_core.pyd ;;
*-apple-*) exe=tinystore library=libtinystore_ffi.dylib module=_core.abi3.so ;;
*) exe=tinystore library=libtinystore_ffi.so module=_core.abi3.so ;;
esac
rm -rf "$out"
mkdir -p "$out/bin" "$out/lib" "$out/python"

build() {
	cargo build --release --locked ${TRIPLE:+--target "$TRIPLE"} -p tinystore-ffi -p tinystore-cli "$@"
}

build
cp "$built/$exe" "$out/bin/$exe"
cp "$built/$library" "$out/lib/$library"

# each form of the library is written under one name: copied out before the next
build --features tinystore-ffi/node
cp "$built/$library" "$out/lib/tinystore.node"

# it links no libpython, whose symbols the interpreter that loads it has
export PYO3_BUILD_EXTENSION_MODULE=1
build --features tinystore-ffi/python
cp "$built/$library" "$out/python/$module"
