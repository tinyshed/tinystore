#!/usr/bin/env bash
# Runs the probe's variants one after another, six parents each, and sums each one's counts.
cd E:/tinystore-build/probe || exit 1
sum() {
	local tag="$1"
	grep -h "done after" "$tag"-*.log | sed -E 's/.*writes ([0-9]+) full ([0-9]+) short ([0-9]+) zeros ([0-9]+).*wait max ([^ ]+) .*/\1 \2 \3 \4 \5/' |
		awk -v tag="$tag" '{w+=$1; f+=$2; s+=$3; z+=$4; m = m " " $5} END {printf "%-28s writes %8d short %4d zeros %4d  wait max per parent:%s\n", tag, w, s, z, m}'
	grep -h "STALLED\|bad chunks, " "$tag"-*.log | grep -v " 0 bad chunks" | head -3
	grep -h "of answer at" "$tag"-*.log | head -2
}
run() {
	local tag="$1"; shift
	bash six.sh 6 "$tag" 3000 "$@" > /dev/null 2>&1
	sum "$tag"
}
run std-last116k 3000069 262144 std spin
run nt-sleep 3000069 262144 nt sleep
PROBE_SMALL=1 run nt-small 3000069 262144 nt spin
PROBE_THREADS=spawn run nt-threads 3000069 262144 nt spin
run last30000 2913584 262144 nt spin
run last65536 2949120 262144 nt spin
run last70000 2953584 262144 nt spin
run last200000 3083584 262144 nt spin
run all256k 3145728 262144 nt spin
run room64k-last30000 2913584 65536 nt spin
run room100000 3000069 100000 nt spin
