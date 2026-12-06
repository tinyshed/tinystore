#!/usr/bin/env bash
# Runs suites of the Bun SDK under Node again and again and counts the runs that failed,
# keeping a failed run's output: node-flake.sh <runs> <beside> <files...>, where <beside>
# is how many copies run at once, for load.
cd /d/dev/projects/tinystore/sdk/js || exit 1
export TINYSTORE_ADDON="D:/dev/projects/tinystore/target/release/tinystore.node"
export TINYSTORE_BIN="D:/dev/projects/tinystore/target/release/tinystore.exe"
out="$(dirname "$0")/node-flake"
mkdir -p "$out"
runs=${1:-30}
beside=${2:-1}
shift 2
files=("$@")

one() {
	local name="$1"
	local began=$SECONDS
	node --test --test-timeout=60000 --import ./test/node/register.ts "${files[@]}" > "$out/$name.log" 2>&1
	local status=$?
	local took=$((SECONDS - began))
	if [ $status -ne 0 ]; then
		echo "$name: FAILED in $took s"
	else
		rm -f "$out/$name.log"
		echo "$name: ok in $took s"
	fi
}

for i in $(seq 1 "$runs"); do
	for copy in $(seq 1 "$beside"); do
		one "run-$i-$copy" &
	done
	wait
done
echo "kept logs of failed runs: $(ls "$out" 2>/dev/null | wc -l)"
