#!/usr/bin/env bash
# RustyTree host one-click launch — glue only, plain words.
# Order matters: host seat FIRST (it creates the ring file with a live
# header), then the pod GUI (pod.sh up extends the ring file to 1M for
# the ivshmem BAR, content preserved). Never restart the seat while the
# pod runs: truncating the ring under QEMU's mapping faults the guest.
# Loopback only. Nothing here binds 0.0.0.0.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
SEAT_DIR="${RT_SEAT_DIR:-$HOME/.local/share/rustytree/root/session}"
RING_FILE="$SEAT_DIR/lx-ring.bin"
RING_BYTES=69632
SEAT_BIN="${RT_LX_DIRECT_BIN:-$REPO/lx-direct/target/release/lx-direct}"
SEAT_PID_FILE="$SEAT_DIR/lx-seat.pid"
SEAT_LOG="$SEAT_DIR/lx-seat.log"
POD_GUI_LAUNCH="$REPO/pod/rustytree-pod/gui/launch.sh"
CONTAINER="rustytree-pod"

say() { printf '[host-launch] %s\n' "$*"; }
die() { say "REFUSED: $*"; exit 1; }

pod_running() {
  # Test hook only: RT_FAKE_POD_RUNNING=1 pretends the pod is up.
  [ "${RT_FAKE_POD_RUNNING:-0}" = "1" ] && return 0
  command -v podman >/dev/null 2>&1 || return 1
  [ "$(podman inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null)" = "true" ]
}

seat_pid() {
  [ -f "$SEAT_PID_FILE" ] || return 1
  local pid; pid="$(cat "$SEAT_PID_FILE" 2>/dev/null)"
  [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && { echo "$pid"; return 0; }
  return 1
}

ring_state() {
  if [ ! -f "$RING_FILE" ]; then echo "absent"; return; fi
  local size; size="$(stat -c %s "$RING_FILE")"
  if [ "$size" -lt "$RING_BYTES" ]; then echo "too small ($size bytes, need at least $RING_BYTES)"
  else echo "present ($size bytes, ring v2 first $RING_BYTES)"; fi
}

cmd_status() {
  if pid="$(seat_pid)"; then say "seat: running (pid $pid) — NK brain answering over the ring"
  else say "seat: not running"; fi
  say "ring file: $RING_FILE — $(ring_state)"
  if pod_running; then say "pod: running ($CONTAINER) — seat restart is refused while it runs"
  else say "pod: not running"; fi
  say "pod GUI: http://127.0.0.1:${RT_POD_GUI_PORT:-18765}/ (screen 8007, RDP 8005, loopback only)"
}

start_seat() {
  if pid="$(seat_pid)"; then
    say "seat already running (pid $pid); leaving it alone"
    return 0
  fi
  [ -x "$SEAT_BIN" ] || die "seat binary not built: $SEAT_BIN (build: cargo build --release --manifest-path lx-direct/Cargo.toml)"
  mkdir -p "$SEAT_DIR"
  nohup "$SEAT_BIN" seat "$RING_FILE" >"$SEAT_LOG" 2>&1 &
  echo $! > "$SEAT_PID_FILE"
  sleep 0.5
  if pid="$(seat_pid)"; then
    say "seat started first (pid $pid), ring: $(ring_state)"
  else
    die "seat did not stay up; log: $SEAT_LOG"
  fi
}

cmd_start() {
  # One click: seat first, ring check, then pod GUI. Pod itself starts
  # from the GUI Start button so the disk guard stays in the loop.
  start_seat
  case "$(ring_state)" in
    absent|too*) die "ring file not ready after seat start: $(ring_state)" ;;
  esac
  say "ring ready: $(ring_state)"
  [ -f "$POD_GUI_LAUNCH" ] || die "pod GUI launch script missing: $POD_GUI_LAUNCH"
  say "opening pod GUI (press Start there to boot Windows)"
  bash "$POD_GUI_LAUNCH"
}

cmd_seat_restart() {
  if pod_running; then
    die "pod is running; seat restart would truncate the ring under QEMU and fault the guest device. Stop the pod first."
  fi
  if pid="$(seat_pid)"; then
    kill "$pid" 2>/dev/null; sleep 0.3
    say "seat stopped (pid $pid)"
  fi
  rm -f "$SEAT_PID_FILE"
  start_seat
}

case "${1:-start}" in
  status) cmd_status ;;
  start) cmd_start ;;
  seat-restart) cmd_seat_restart ;;
  *) die "unknown action: $1 (use status, start, or seat-restart)" ;;
esac
