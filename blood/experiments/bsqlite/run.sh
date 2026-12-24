#!/bin/sh
# The port with no C in it: on bsqlite, the SQLite that Blood's authors wrote
# in Blood. Run it in the container.
#
#   run.sh test sqlite [more]   runs a package's tests, `check` and `lint` too
#   run.sh build <out>          builds the benchmark program
#   run.sh trial <out>          builds the program that crash.py kills
#   run.sh left <program>       shows what of C a program still has
#
# It puts everything together in /work/no-c and works there. Our own `sqlite`
# gives the group commit, the readers and the migrations, the folder beside this
# script the files that talk to the database. In the engines only what is
# in `changes` is different.
set -e
here=$(cd "$(dirname "$0")" && pwd)
to=${NO_C:-/work/no-c}
if [ "$1" = left ]; then
    ldd "$2"
    echo "functions of SQLite's C library: $(nm -D "$2" 2>/dev/null | grep -c 'sqlite3_' || true) outside, $(nm "$2" 2>/dev/null | grep -c ' [tT] sqlite3_' || true) inside"
    exit
fi

mkdir -p "$to"
# A package as it last passed its checks, so that work in progress next door
# breaks nothing here.
put() {
    from=/work/passed/$1
    [ -d "$from" ] || from=/src/blood/$1
    rm -rf "${to:?}/$1"
    mkdir "$to/$1"
    tar -C "$from" --exclude=.scratch --exclude=sqlite3.c -cf - . | tar -C "$to/$1" -xf -
}
packages="base sqlite store testing compress kv records metrics search bench"
for package in $packages; do put $package; done

# bsqlite says that it uses the clock, files and output, so everyone who has our
# `sqlite` must allow that. A C library is asked nothing.
for package in $packages; do
    sed -i 's/allow_ffi: true/allow_ffi: true, caps: [.Clock, .Fs, .Stdio]/g' "$to/$package/package.blood"
done

rm -rf "$to/sqlite/shim.c" "$to/sqlite/vendor"
cp "$here"/sqlite/*.blood "$to/sqlite/"
rm -rf "$to/trial"
cp -r "$here/trial" "$to/"
packages="$packages trial"
sed -i 's/allow_ffi: true/allow_ffi: true, caps: [.Clock, .Fs, .Stdio]/g' "$to/trial/package.blood"

# SQL that bsqlite refuses, said in another way. The answers are the same.
for change in "$here"/changes/*.patch; do patch -s -p1 -d "$to" < "$change"; done

rm -rf "$to/bsqlite"
mkdir "$to/bsqlite"
# Without its tests and its C interface.
tar -C /work/ref-blood/pkg/bsqlite --exclude='*_tests.blood' --exclude=./cabi --exclude=./compat --exclude=./oracle -cf - . | tar -C "$to/bsqlite" -xf -
sed -i '/test_deps:/d' "$to/bsqlite/package.blood"

members=
for package in $packages bsqlite; do members="$members\"$package\", "; done
printf 'Workspace { members: [%s], toolchain: "0.0.21" }\n' "${members%, }" > "$to/workspace.blood"

cd "$to"
case $1 in
    trial) exec blood build trial.main --release -o "$2" ;;
    build) exec blood build bench.main --release -o "$2" ;;
    *) exec blood "$@" ;;
esac
