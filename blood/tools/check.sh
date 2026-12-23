#!/bin/sh
# Everything a package must pass, the cheapest first: check.sh kv
set -e
lane=$1
cd /src/blood
sh tools/b "$lane" check "$lane"
sh tools/b "$lane" test "$lane"
sh tools/b "$lane" lint "$lane"
/work/bandage "$lane"
