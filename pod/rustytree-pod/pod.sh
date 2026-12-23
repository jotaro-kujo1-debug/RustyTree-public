#!/usr/bin/env bash
# RustyTree Pod host control — authored here, plain output, no retry loops.
# Storage guard: a fresh install over an existing disk is refused unless
# --fresh is given AND the user types FRESH, and a backup runs first.
# Scripts here never truncate, resize, or recreate data.img.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Storage: env wins; else an existing $HOME/POD/data.img (the user's
# copied WinBoat image folder) is used in place, never copied/moved;
# else the default storage dir. Detection only, guard rules unchanged.
if [ -n "${RT_POD_STORAGE:-}" ]; then
  STORAGE="$RT_POD_STORAGE"
elif [ -f "$HOME/POD/data.img" ]; then
  STORAGE="$HOME/POD"
else
  STORAGE="$HOME/.local/share/rustytree-pod/storage"
fi
# One-root profile: the ONE real copy guest folders junction to.
PROFILE="${RT_PROFILE_DIR:-$HOME/.local/share/rustytree/root/users/mikal}"
# One-root session dir: seat socket + host-as-LXSS ring file live here.
SEAT_DIR="${RT_SEAT_DIR:-$HOME/.local/share/rustytree/root/session}"
# lx-direct ring v2 is 69632 bytes (4096 header + 4x64x256 slots);
# ivshmem BAR backing must be a power of two, so file is 1M, ring at 0.
LX_RING_FILE="$SEAT_DIR/lx-ring.bin"
LX_RING_BYTES=69632
IVSHMEM_BYTES=1048576
IMG="$STORAGE/data.img"
BOOT_MARKER="$STORAGE/windows.boot"
MIN_INSTALLED_BYTES="${RT_POD_MIN_INSTALLED_BYTES:-1073741824}" # 1G; test override only
CONTAINER="rustytree-pod"
# Doorbell gate mirrors compose/entrypoint: default OFF, fail-closed
# to ivshmem-plain + polling when the ivshmem-server socket is absent.
LX_DOORBELL="${RT_POD_LX_DOORBELL:-0}"
LX_IVSHMEM_SOCK_HOST="$SEAT_DIR/lx-ivshmem.sock"

say() { printf '[pod] %s\n' "$*"; }
die() { say "REFUSED: $*"; exit 1; }

# state: absent | empty | installed
disk_state() {
  if [ ! -f "$IMG" ]; then echo absent; return; fi
  local size; size=$(stat -c %s "$IMG")
  if [ -f "$BOOT_MARKER" ] || [ "$size" -ge "$MIN_INSTALLED_BYTES" ]; then
    echo installed
  else
    echo empty
  fi
}

# Create/extend the ring backing file. Extend-only, content preserved:
# the host seat creates it at 69632 with a live header; growing to 1M for
# the ivshmem BAR must not wipe it. Never shrink, never truncate.
# ORDER MATTERS: start the host seat FIRST (it truncates/creates at ring
# size), then pod.sh up extends. Do not restart the seat while the pod
# runs; truncating under QEMU's mapping would fault the guest device.
ensure_ring() {
  mkdir -p "$SEAT_DIR"
  if [ ! -f "$LX_RING_FILE" ]; then
    truncate -s "$IVSHMEM_BYTES" "$LX_RING_FILE" || die "cannot create ring file $LX_RING_FILE"
    say "lx ring file created: $LX_RING_FILE ($IVSHMEM_BYTES bytes; start host seat before pod for a live header)"
  else
    local size; size=$(stat -c %s "$LX_RING_FILE")
    if [ "$size" -lt "$IVSHMEM_BYTES" ]; then
      truncate -s "$IVSHMEM_BYTES" "$LX_RING_FILE" || die "cannot extend ring file $LX_RING_FILE"
      say "lx ring file extended: $size -> $IVSHMEM_BYTES bytes (content preserved)"
    else
      say "lx ring file present: $LX_RING_FILE ($size bytes)"
    fi
  fi
}

container_running() {
  command -v podman >/dev/null 2>&1 || return 1
  [ "$(podman inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null)" = "true" ]
}

# Seat-first check: host seat should start BEFORE the pod (it creates
# the ring header; pod only extends). Evidence, any one counts: live
# pid file, seat socket, or non-zero ring header. Absent seat is not
# fatal (guest stub fails closed, polling) but is said plainly.
seat_state() {
  local pidfile="$SEAT_DIR/lx-seat.pid"
  if [ -f "$pidfile" ]; then
    local pid; pid=$(cat "$pidfile" 2>/dev/null)
    case "$pid" in ''|*[!0-9]*) ;; *) kill -0 "$pid" 2>/dev/null && { echo "running (pid $pid)"; return; } ;; esac
  fi
  [ -S "$SEAT_DIR/seat.sock" ] && { echo "running (seat.sock present)"; return; }
  if [ -f "$LX_RING_FILE" ] && [ "$(head -c 64 "$LX_RING_FILE" 2>/dev/null | tr -d '\0' | wc -c)" -gt 0 ]; then
    echo "ring header live (seat was here; pid unproven)"; return
  fi
  echo "not detected"
}

cmd_check() {
  say "storage: $STORAGE"
  say "profile (one-root, guest junctions point here): $PROFILE $([ -d "$PROFILE" ] && echo '(exists)' || echo '(not created yet; pod.sh up creates it)')"
  local state; state=$(disk_state)
  if [ -f "$IMG" ]; then
    say "data.img: $(stat -c %s "$IMG") bytes, modified $(stat -c %y "$IMG" | cut -d. -f1)"
  else
    say "data.img: absent"
  fi
  say "windows.boot marker: $([ -f "$BOOT_MARKER" ] && echo present || echo absent)"
  say "disk state: $state"
  say "ports (fixed, loopback): RDP 127.0.0.1:8005  noVNC 127.0.0.1:8007"
  if [ -f "$LX_RING_FILE" ]; then
    say "lx ring (host-as-LXSS ivshmem backing): $LX_RING_FILE ($(stat -c %s "$LX_RING_FILE") bytes, ring v2 first $LX_RING_BYTES)"
  else
    say "lx ring (host-as-LXSS ivshmem backing): $LX_RING_FILE (absent; pod.sh up creates it)"
  fi
  say "host seat (start BEFORE pod, do not restart while pod runs): $(seat_state)"
  if [ "$LX_DOORBELL" = 1 ]; then
    if [ -S "$LX_IVSHMEM_SOCK_HOST" ]; then
      say "lx doorbell: ON, server socket present ($LX_IVSHMEM_SOCK_HOST)"
    else
      say "lx doorbell: ON requested but server socket absent; entrypoint falls back to plain + polling (fail-closed)"
    fi
  else
    say "lx doorbell: OFF (default; ivshmem-plain + polling)"
  fi
  case "$state" in
    installed)
      # Record the marker once an installed disk is seen.
      [ -f "$BOOT_MARKER" ] || { touch "$BOOT_MARKER"; say "windows.boot marker written"; }
      say "guard verdict: normal boot allowed; fresh install refused without --fresh + typed FRESH + backup"
      ;;
    absent)
      say "guard verdict: start refused until explicit fresh install (pod.sh up --fresh)"
      ;;
    empty)
      say "guard verdict: data.img exists but looks empty/tiny; refusing to guess. Inspect it yourself."
      ;;
  esac
  echo "$state"
}

cmd_backup() {
  container_running && die "container is running; backup needs the disk quiet. pod.sh down first."
  [ -f "$IMG" ] || die "no data.img in $STORAGE; nothing to back up."
  local stamp dest
  stamp=$(date +%Y%m%d-%H%M%S)
  dest="$STORAGE/backups/$stamp"
  mkdir -p "$dest"
  say "backing up to $dest"
  cp --reflink=auto --sparse=always "$IMG" "$dest/data.img" || die "copy failed"
  for f in "$STORAGE"/windows.*; do
    [ -e "$f" ] && cp "$f" "$dest/"
  done
  (cd "$dest" && sha256sum data.img windows.* 2>/dev/null > SHA256SUMS)
  (cd "$dest" && sha256sum -c SHA256SUMS >/dev/null) || die "backup verify failed"
  say "backup verified: $dest"
  echo "$dest"
}

cmd_restore() {
  local src="${1:-}"
  [ -n "$src" ] || die "usage: pod.sh restore <backup-dir>"
  [ -d "$src" ] || src="$STORAGE/backups/$src"
  [ -f "$src/data.img" ] || die "no data.img in $src"
  container_running && die "container is running; restore needs the disk quiet. pod.sh down first."
  if [ -f "$src/SHA256SUMS" ]; then
    (cd "$src" && sha256sum -c SHA256SUMS >/dev/null) || die "backup checksum mismatch; not restoring"
    say "backup checksums verified"
  fi
  if [ -f "$IMG" ]; then
    say "current disk exists; taking pre-restore backup first"
    cmd_backup >/dev/null || die "pre-restore backup failed; not restoring"
  fi
  cp --reflink=auto --sparse=always "$src/data.img" "$IMG" || die "restore copy failed"
  for f in "$src"/windows.*; do
    [ -e "$f" ] && cp "$f" "$STORAGE/"
  done
  say "restored from $src"
  cmd_check >/dev/null
  say "disk state after restore: $(disk_state)"
}

compose_cmd() {
  if podman compose version >/dev/null 2>&1; then echo "podman compose";
  elif command -v podman-compose >/dev/null 2>&1; then echo "podman-compose";
  else echo ""; fi
}

cmd_up() {
  local fresh=0
  [ "${1:-}" = "--fresh" ] && fresh=1
  local state; state=$(disk_state)
  say "storage: $STORAGE (state: $state)"
  if [ "$state" = installed ] && [ "$fresh" = 1 ]; then
    say "fresh install over an INSTALLED disk requested."
    local confirm="${RT_POD_CONFIRM:-}"
    if [ -z "$confirm" ]; then
      printf '[pod] Type FRESH to confirm destroying the current install (backup runs first): '
      read -r confirm
    fi
    [ "$confirm" = "FRESH" ] || die "confirmation not given; nothing changed."
    cmd_backup >/dev/null || die "backup failed; fresh install aborted."
    say "backup done. Removing old disk set for fresh install."
    rm -f "$IMG" "$BOOT_MARKER" "$STORAGE/windows.vars"
    state=absent
  fi
  if [ "$state" = absent ] && [ "$fresh" = 0 ]; then
    die "no disk and fresh mode off. Nothing created. Explicit fresh: pod.sh up --fresh"
  fi
  if [ "$state" = empty ]; then
    die "data.img exists but looks empty/tiny; refusing to guess."
  fi
  local cc; cc=$(compose_cmd)
  [ -n "$cc" ] || die "no compose provider found (podman compose / podman-compose). Install one; pod not started."
  mkdir -p "$STORAGE" "$SEAT_DIR" "$PROFILE"
  say "profile (one-root): $PROFILE"
  ensure_ring
  say "host seat: $(seat_state) — start seat BEFORE pod (lx-direct seat $LX_RING_FILE), do not restart while pod runs"
  [ "$(seat_state)" = "not detected" ] && say "seat not detected: guest stub will fail closed until seat runs; boot continues, polling shape"
  if [ "$LX_DOORBELL" = 1 ] && [ ! -S "$LX_IVSHMEM_SOCK_HOST" ]; then
    say "doorbell requested, server socket absent: entrypoint falls back to plain + polling (fail-closed, not half-configured)"
  fi
  say "starting container (fresh=$fresh). RDP 127.0.0.1:8005  noVNC http://127.0.0.1:8007/"
  RT_POD_BAR="${RT_POD_BAR:-$(cat "$STORAGE/bar.txt" 2>/dev/null || echo bottom)}" RT_POD_FRESH="$fresh" RT_POD_STORAGE="$STORAGE" RT_PROFILE_DIR="$PROFILE" RT_SEAT_DIR="$SEAT_DIR" RT_POD_LX_DOORBELL="$LX_DOORBELL" $cc -f "$HERE/compose.yaml" up -d --build
}

cmd_down() {
  local cc; cc=$(compose_cmd)
  if [ -n "$cc" ]; then $cc -f "$HERE/compose.yaml" down; else podman stop "$CONTAINER"; fi
  say "stopped. Disk untouched: $IMG"
}

cmd_status() {
  cmd_check
  if command -v podman >/dev/null 2>&1; then
    podman ps -a --filter "name=$CONTAINER" --format '{{.Names}} {{.Status}} {{.Ports}}'
  fi
}

cmd_logs() { podman logs --tail 50 "$CONTAINER"; }

case "${1:-check}" in
  check)   cmd_check ;;
  backup)  cmd_backup ;;
  restore) shift; cmd_restore "${1:-}" ;;
  up)      shift; cmd_up "${1:-}" ;;
  down)    cmd_down ;;
  status)  cmd_status ;;
  logs)    cmd_logs ;;
  ring)    ensure_ring ;;
  *) echo "usage: pod.sh check|up [--fresh]|down|status|logs|backup|restore <dir>|ring"; exit 2 ;;
esac
