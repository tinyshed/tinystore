#!/bin/sh
# Everything a package must pass, the cheapest first: check.sh kv
set -e
for step in "check $1" "test $1" "lint $1" bandage; do
    sh /src/blood/tools/b "$1" $step
done
