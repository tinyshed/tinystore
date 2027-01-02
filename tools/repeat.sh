#!/bin/sh
# Runs a command as many times as asked, every time though one failed, and
# fails when any did: how a suite is shown to be flaky or not, in CI's run that
# repeats, and once in every other.
#
#     sh tools/repeat.sh 10 bun test --parallel
set -u

times=$1
shift
if [ "$times" -eq 1 ]; then
	exec "$@"
fi
failed=0
run=1
while [ "$run" -le "$times" ]; do
	began=$(date +%s)
	if "$@"; then ended=passed; else ended=FAILED failed=$((failed + 1)); fi
	echo "== run $run of $times: $ended in $(($(date +%s) - began)) s"
	run=$((run + 1))
done
echo "== $failed of $times runs failed"
[ "$failed" -eq 0 ]
