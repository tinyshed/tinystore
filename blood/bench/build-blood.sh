#!/bin/sh
# Builds the Blood side: build-blood.sh <lane> <out>
set -e
sh /src/blood/tools/b "$1" build bench.main --release -o "$2"
strip "$2"
ls -la "$2"
