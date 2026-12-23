#!/usr/bin/env bash
# Deep registry service tests: enum/delete/notify/chunking against
# the real vendored nk-registry Hive + REGF save bytes.
set -u
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
out=$(cargo test --offline 2>&1)
rc=$?
echo "$out" | grep -E "test result|running" 
pass=$(echo "$out" | grep -oE "[0-9]+ passed" | awk '{s+=$1} END {print s+0}')
fail=$(echo "$out" | grep -oE "[0-9]+ failed" | awk '{s+=$1} END {print s+0}')
echo "PASS=$pass FAIL=$fail"
[ "$rc" -eq 0 ] && [ "$fail" -eq 0 ]
