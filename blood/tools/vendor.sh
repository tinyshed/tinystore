#!/bin/sh
# Builds SQLite and the shim beside the port as one static library, so that no
# run of the tests compiles nine megabytes of C again. Run in the container.
#
#   vendor.sh          the newest SQLite, which the port runs on
#   vendor.sh crate    the one Cargo.lock pins for the Rust: the control run,
#                      which tells what the language gave from what SQLite did
#
# A second word is the folder to write to, this checkout's own otherwise.
set -eu
cd "$(dirname "$0")/../.."
to=${2:-blood/sqlite/vendor}
mkdir -p $to
if [ "${1:-new}" = crate ]; then
    cargo fetch --locked
    version=$(grep -A1 'name = "libsqlite3-sys"' Cargo.lock | sed -n 's/version = "\(.*\)"/\1/p')
    from=$(ls -d "$CARGO_HOME"/registry/src/*/libsqlite3-sys-"$version"/sqlite3)
else
    from=/work/sqlite-amalgamation-3550000
    if [ ! -d $from ]; then
        curl -fsSL https://sqlite.org/2026/sqlite-amalgamation-3550000.zip -o /tmp/sqlite.zip
        python3 - <<'P'
import hashlib, zipfile
data = open("/tmp/sqlite.zip", "rb").read()
want = "d1ae05ff834bde94ce8d795034d3727ea12fae09711b96703539ba580b824214"
assert hashlib.sha3_256(data).hexdigest() == want, "the archive is not the one sqlite.org names"
zipfile.ZipFile("/tmp/sqlite.zip").extractall("/work")
P
    fi
fi
cp "$from/sqlite3.c" "$from/sqlite3.h" $to/
# libsqlite3-sys' own flags, then the workspace's of .cargo/config.toml
flags="-DSQLITE_CORE -DSQLITE_DEFAULT_FOREIGN_KEYS=1 -DSQLITE_ENABLE_API_ARMOR -DSQLITE_ENABLE_COLUMN_METADATA
 -DSQLITE_ENABLE_DBSTAT_VTAB -DSQLITE_ENABLE_FTS3 -DSQLITE_ENABLE_FTS3_PARENTHESIS -DSQLITE_ENABLE_FTS5
 -DSQLITE_ENABLE_JSON1 -DSQLITE_ENABLE_LOAD_EXTENSION=1 -DSQLITE_ENABLE_RTREE -DSQLITE_ENABLE_STAT4
 -DSQLITE_SOUNDEX -DSQLITE_THREADSAFE=1 -DSQLITE_USE_URI -DHAVE_USLEEP=1 -DHAVE_ISNAN
 -D_POSIX_THREAD_SAFE_FUNCTIONS -DHAVE_LOCALTIME_R
 -DSQLITE_DQS=0 -USQLITE_ENABLE_MEMORY_MANAGEMENT -DSQLITE_ENABLE_DBPAGE_VTAB -DHAVE_FDATASYNC=1"
clang -O3 -fPIC $flags -c $to/sqlite3.c -o /tmp/sqlite3.o &
sqlite=$!
clang -O3 -fPIC -I $to -c blood/sqlite/shim.c -o /tmp/shim.o
wait $sqlite
rm -f $to/libtssqlite.a
ar rcs $to/libtssqlite.a /tmp/sqlite3.o /tmp/shim.o
grep -m1 'define SQLITE_VERSION ' $to/sqlite3.h
