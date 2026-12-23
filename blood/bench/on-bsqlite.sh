#!/bin/sh
# The same port on bsqlite, the SQLite that Blood's authors wrote in Blood, to
# see what still works and how fast it is. An experiment: nothing else uses it.
#
#   on-bsqlite.sh test sqlite     runs a package's tests on it
#   on-bsqlite.sh build <out>     builds the benchmark program on it
#
# Its C interface, the same as SQLite's, comes from the compiler's repository:
#   cd /work/ref-blood && sh pkg/bsqlite/compat/build.sh --prefix /work/bsqlite
set -e
[ -f /work/bsqlite/lib/libsqlite3.so ] || { echo "build bsqlite first, see above" >&2; exit 2; }
sh /src/blood/tools/b all --version > /dev/null
to=/work/on-bsqlite
mkdir -p $to
for part in /work/lanes/all/*; do
    rm -rf "$to/$(basename "$part")"
    cp -r "$part" "$to/"
done
cd $to/sqlite
# It has locks of its own and takes no others.
sed -i "/^\/\* SQLite's locks, replaced/,/^\/\* Opens a file/{/^\/\* Opens a file/!d}; /pthread_once/d" shim.c
clang -O3 -fPIC -I /work/bsqlite/include -c shim.c -o vendor/shim.o
rm vendor/libtssqlite.a
ar rcs vendor/libtssqlite.a vendor/shim.o
sed -i 's|libs: \["tssqlite"\]|libs: ["tssqlite", "sqlite3"]|' package.blood
cp /work/bsqlite/lib/libsqlite3.so.0 vendor/libsqlite3.so
# What it does not have: a connection that refuses to write, a file that gives
# free pages back, and freed rows overwritten with zeros.
sed -i 's/.Reader => connection.batch("pragma query_only = on")?/.Reader => {}/; /pragma auto_vacuum/d; /pragma secure_delete/d' connection.blood
# Nor a subquery that looks at the row around it. In kv that is only the test
# whether a big clear hid a key, so here a clear of over 10,000 keys hides none.
sed -i '/^priv const HIDDEN: str = /,/x.02.))"$/c priv const HIDDEN: str = "0"' ../kv/cells.blood
sed -i 's/select max(coalesce(max(id), 0), 0) + 1 from/select coalesce(max(id), 0) + 1 from/' ../metrics/sql_blocks.blood
cd $to
export LD_LIBRARY_PATH=/work/bsqlite/lib
case $1 in
    test) blood test "$2" ;;
    build) blood build bench.main --release -o "$2" ;;
esac
