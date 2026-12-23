#!/usr/bin/env bash
# Bench smoke test: small n, every service row present, BENCH PASS.
# Full numbers: bash lx-services/bench/run.sh (n=20000 default).
set -u
cd "$(dirname "$0")"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
out="$("$CARGO" run --offline --release --quiet -- 2000 2>&1)"
rc=$?
echo "$out"
pass=0; fail=0
check() { if echo "$out" | grep -q "$1"; then pass=$((pass+1)); else fail=$((fail+1)); echo "FAIL missing: $1"; fi; }
[ $rc -eq 0 ] && pass=$((pass+1)) || { fail=$((fail+1)); echo "FAIL exit=$rc"; }
check "BENCH PASS"
for svc in reg-query-hot reg-query-miss reg-set event-wait-signaled \
  event-signal-idempotent gpu-query-adapter gpu-get-capsets \
  window-post+get window-get-empty file-read-200B file-write-228B \
  unknown-service reverse-nt-version baseline-dispatch-inprocess \
  baseline-unix-socket-echo-16B; do
  check "BENCH $svc p50_ns="
done
echo "PASS=$pass FAIL=$fail"
[ $fail -eq 0 ]
