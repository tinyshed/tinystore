#!/bin/sh
# Everything a package must pass, the cheapest first: check.sh kv
#
# A package that passes is what the packages above it get from then on.
set -e
for step in "check $1" "test $1" "lint $1" bandage; do
    sh /src/blood/tools/b "$1" $step
done
new=/work/passed/$1.new
rm -rf "$new"
mkdir -p "$new"
tar -C "/work/lanes/$1/$1" -cf - . | tar -C "$new" -xf -
rm -rf "/work/passed/$1"
mv "$new" "/work/passed/$1"
