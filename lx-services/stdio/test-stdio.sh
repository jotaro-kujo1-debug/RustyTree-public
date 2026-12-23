#!/usr/bin/env bash
# Stdio relay tests: real child output relayed byte-identical,
# exit code, stdin round trip, backpressure both directions,
# fail-closed matrix, wait-reap-after-drain.
set -u
cd "$(dirname "$0")"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
out="$("$CARGO" test --offline 2>&1)"
rc=$?
echo "$out" | grep -E '^test tests::|test result' || true
pass="$(echo "$out" | grep -oE '[0-9]+ passed' | head -1 | grep -oE '[0-9]+')"
fail="$(echo "$out" | grep -oE '[0-9]+ failed' | head -1 | grep -oE '[0-9]+')"
echo "PASS=${pass:-0} FAIL=${fail:-?}"
exit $rc
