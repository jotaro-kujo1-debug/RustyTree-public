#!/usr/bin/env bash
# NK driver pod proof: Executive + isolated driver + outside client.
# Kill the driver mid-IRP; pending IRP must complete with error,
# Executive/client survive, respawned driver answers the next request.
set -u
cd "$(dirname "$0")/.."
export PATH="$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$PATH"
RUN=$(mktemp -d /tmp/nk-driver-pod.XXXXXX)
BIN=nk-driver-pod/target/release/rustytree-nk-driver-pod
cargo build --release --manifest-path nk-driver-pod/Cargo.toml 2>&1 | tail -2
cargo test --release --manifest-path nk-driver-pod/Cargo.toml 2>&1 | grep -E "test result|policy" | head -3

"$BIN" executive "$RUN" RustyEcho >"$RUN/executive.log" 2>&1 &
EXEC_PID=$!
sleep 1
echo "== executive log =="; cat "$RUN/executive.log"
echo "executive_pid=$EXEC_PID driver_pid=$(cat "$RUN/driver.pid")"

"$BIN" client "$RUN" create
"$BIN" client "$RUN" write "tree-logo-no-wineglass"
"$BIN" client "$RUN" read
"$BIN" client "$RUN" ioctl

echo "== kill driver mid-IRP =="
"$BIN" client "$RUN" slow >"$RUN/slow.out" 2>&1 &
SLOW_PID=$!
sleep 0.5
kill -9 "$(cat "$RUN/driver.pid")"
wait $SLOW_PID
cat "$RUN/slow.out"
grep -q "status=0xc00000a3" "$RUN/slow.out" && echo "PENDING-IRP-ERROR-OK" || echo "PENDING-IRP-FAIL"

echo "== respawn + second request =="
"$BIN" client "$RUN" ioctl
echo "new_driver_pid=$(cat "$RUN/driver.pid")"
"$BIN" client "$RUN" write "after-respawn"
"$BIN" client "$RUN" read
tail -3 "$RUN/executive.log"

echo "== anti-cheat policy =="
"$BIN" executive "$RUN" BattlEye; echo "refused_exit=$?"

kill $EXEC_PID 2>/dev/null
pkill -f "driver $RUN" 2>/dev/null
echo "proof rundir=$RUN"
