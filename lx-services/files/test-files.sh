#!/usr/bin/env bash
# lx-files proof: cargo tests against a temp one-root profile.
# Real bytes round trip chunked over the 240-byte ring payload cap,
# traversal/symlink/hive denial, handle discipline. Membrane.
set -u
cd "$(dirname "$0")"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
out="$("$CARGO" test --offline 2>&1)"
rc=$?
echo "$out" | grep -E '^test |test result' || true
passed="$(echo "$out" | grep -oE '[0-9]+ passed' | head -1 | grep -oE '[0-9]+')"
failed="$(echo "$out" | grep -oE '[0-9]+ failed' | head -1 | grep -oE '[0-9]+')"
echo "PASS=${passed:-0} FAIL=${failed:-?}"
exit $rc
