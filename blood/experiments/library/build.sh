#!/bin/sh
# Builds the port's kv as a library: build.sh [target], in the container.
set -e
from=/src/blood
lane=/work/lanes/library
rm -rf $lane && mkdir -p $lane
for package in base sqlite store testing kv; do
    mkdir $lane/$package
    tar -C $from/$package --exclude=sqlite3.c -cf - . | tar -C $lane/$package -xf -
done
# A linear type can't be shared between threads, and calls come from any thread.
sed -i 's/^pub linear struct Kv /pub struct Kv /' $lane/kv/engine.blood
cp -r $from/experiments/library/cabi $lane/
printf 'Workspace { members: ["base", "sqlite", "store", "testing", "kv", "cabi"], toolchain: "0.0.21" }\n' > $lane/workspace.blood
cd $lane
mkdir -p /work/library
blood check cabi
blood build cabi --release --emit cdylib --emit-header /work/library/tinystore_kv.h -o /work/library/libtinystore_kv.so
ls -la /work/library
