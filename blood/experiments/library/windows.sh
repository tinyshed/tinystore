#!/bin/sh
# Builds the port's kv as a DLL on Linux, with Windows' own headers and
# libraries lent read-only: /winsdk (Windows Kits\10) and /msvc
# (VC\Tools\MSVC\<version>).
set -e
sdk=$(ls /winsdk/Include | sort -V | tail -1)
export INCLUDE="/msvc/include;/winsdk/Include/$sdk/ucrt;/winsdk/Include/$sdk/um;/winsdk/Include/$sdk/shared"
export LIB="/msvc/lib/x64;/winsdk/Lib/$sdk/ucrt/x64;/winsdk/Lib/$sdk/um/x64"
target=x86_64-pc-windows-msvc
from=/src/blood
out=/work/library/windows
mkdir -p $out/vendor
if [ ! -f $out/vendor/sqlite3.obj ]; then
    flags="-DSQLITE_CORE -DSQLITE_DEFAULT_FOREIGN_KEYS=1 -DSQLITE_ENABLE_API_ARMOR -DSQLITE_ENABLE_COLUMN_METADATA
     -DSQLITE_ENABLE_DBSTAT_VTAB -DSQLITE_ENABLE_FTS5 -DSQLITE_ENABLE_JSON1 -DSQLITE_THREADSAFE=1 -DSQLITE_USE_URI
     -DSQLITE_DQS=0 -USQLITE_ENABLE_MEMORY_MANAGEMENT -DSQLITE_ENABLE_DBPAGE_VTAB"
    clang --target=$target -O3 $flags -c $from/sqlite/vendor/sqlite3.c -o $out/vendor/sqlite3.obj
fi
clang --target=$target -O3 -I $from/sqlite/vendor -c $from/sqlite/shim.c -o $out/vendor/shim.obj
llvm-ar rcs $out/vendor/tssqlite.lib $out/vendor/sqlite3.obj $out/vendor/shim.obj ||
    lld-link /lib /out:$out/vendor/tssqlite.lib $out/vendor/sqlite3.obj $out/vendor/shim.obj
lane=/work/lanes/library-windows
rm -rf $lane && cp -r /work/lanes/library $lane
cp $out/vendor/tssqlite.lib $lane/sqlite/vendor/
cd $lane
blood build cabi --release --emit cdylib --target windows-x64 -o $out/tinystore_kv.dll
ls -la $out
mkdir -p $from/bench/.scratch/windows && cp $out/tinystore_kv.dll $from/bench/.scratch/windows/
