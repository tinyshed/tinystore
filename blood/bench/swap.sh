#!/bin/sh
# Has the Rust and the Blood write into one file in turns and read all of it
# after each turn: swap.sh kv. Both must print the same.
set -e
engine=$1
rust=/work/target-bench/release/bench
blood=/work/bench-swap
sh /src/blood/bench/build-blood.sh "${2:-bench-$engine}" $blood
work=$(mktemp -d /work/swap.XXXXXX)
trap 'rm -rf "$work"' EXIT

turn() { # directory, who writes
    program=$rust
    [ "$2" = blood ] && program=$blood
    "$program" "swap-$engine-write" "$work/$1"
    $rust "swap-$engine-dump" "$work/$1" > "$work/$1.rust"
    $blood "swap-$engine-dump" "$work/$1" > "$work/$1.blood"
    if diff "$work/$1.rust" "$work/$1.blood" > "$work/diff"; then
        echo "ok: $1, after $2 wrote: $(wc -l < "$work/$1.rust") lines, the same"
    else
        echo "DIFFERENT: $1, < rust, > blood"
        head -40 "$work/diff"
        failed=1
    fi
}
turn rust-first rust
turn rust-first blood
turn blood-first blood
turn blood-first rust
exit ${failed:-0}
