#!/bin/sh
# A first look at kv, Rust and Blood in turns. Not a measurement: agents may be
# working beside it.
r=/work/target-bench/release/bench
b=/work/bench-kv
rm -rf /work/try-r /work/try-b
for s in "kv-fill" "start" "kv-get 1" "kv-get 8" "kv-get-big"; do
    set -- $s
    echo "$1 ${2:-}"
    $r $1 /work/try-r $2
    BLOOD_THREADS=64 timeout 60 $b $1 /work/try-b $2
done
