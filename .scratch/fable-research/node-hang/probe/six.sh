#!/usr/bin/env bash
# six.sh <n> <tag> <rounds> [answer room nt|std spin|sleep]: n Node parents of the probe at once
n="$1"; tag="$2"; rounds="$3"; shift 3
cd E:/tinystore-build/probe || exit 1
for p in $(seq 1 "$n"); do
  (node parent.mjs "$rounds" "${1:-3000069}" "${2:-262144}" "${3:-nt}" "${4:-spin}" "$tag-$p" > "$tag-$p.log" 2>&1) &
done
wait
grep -h -v " start\| end: " "$tag"-*.log
