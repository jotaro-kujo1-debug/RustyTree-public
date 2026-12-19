#!/bin/sh
# Legs A/B/C for the locked iSCSI topology (ISCSI-PIVOT.md,
# authority/src/topology.rs). Run on a KVM host or Actions runner.
#
#   A live LUN boot: NK guest reaches Administrator/session marker over
#     loopback iSCSI, exclusive guard lock, 5 reconnect cycles.
#   B SMB deny-write: profile/save round-trip exact via guest SMB,
#     protected path write denied by guest NTFS/SMB, read ok, SD via
#     smbcacls recorded, 5 cycles.
#   C hard-kill dirty: SIGKILL guest mid-run, share fails closed, host
#     never mounts, next boot replays and save is intact, 5 cycles.
#
# Missing prerequisites => leg tagged BLOCKED with reason, exit 3.
# Never a silent skip, never a faked pass. fails=0 only on live pass.
#
# Env:
#   IMAGE        root disk image served as LUN (required live)
#   IQN          default iqn.2026-12.tree.rustytree:win10-root
#   PORTAL       default 127.0.0.1:3260 (loopback only, guard-enforced)
#   OUT          output dir, default proof-out-iscsi
#   CYCLES       default 5
#   BOOT_TIMEOUT seconds to wait for serial marker, default 600
#   SERIAL_MARKER regex proving Administrator session, default 'dwm.*session1|session=1'
#   SMB_SHARE    e.g. //127.0.0.1/RustyTreeProfile (via hostfwd 1445)
#   SMB_AUTH     smbclient -A auth file, username=nkprobe REQUIRED
#                (Administrator refused: deny probe would be meaningless)
#   SMB_DENY_FILE protected file in share: write must be denied, read ok
set -u
cd "$(dirname "$0")/.." || exit 2
IMAGE=${IMAGE:-}
IQN=${IQN:-iqn.2026-12.tree.rustytree:win10-root}
PORTAL=${PORTAL:-127.0.0.1:3260}
OUT=${OUT:-proof-out-iscsi}
CYCLES=${CYCLES:-5}
BOOT_TIMEOUT=${BOOT_TIMEOUT:-600}
SERIAL_MARKER=${SERIAL_MARKER:-dwm.*session1|session=1}
SMB_SHARE=${SMB_SHARE:-//127.0.0.1/RustyTreeProfile}
SMB_DENY_FILE=${SMB_DENY_FILE:-protected-save.dat}
mkdir -p "$OUT"
SUMMARY="$OUT/SUMMARY.txt"; : > "$SUMMARY"
log() { echo "$*" | tee -a "$SUMMARY"; }

# --- topology record (pinned per run) ---
QEMU_ARGS="qemu-system-x86_64 -machine q35,accel=kvm -cpu host -smp 2 -m 3072 -drive file=iscsi://127.0.0.1/$IQN/0,format=raw,if=none,id=lun,cache=none,initiator-name=iqn.2026-12.tree.rustytree:host -device ich9-ahci,id=ahci -device ide-hd,drive=lun,bus=ahci.0 -netdev user,id=net0,hostfwd=tcp:127.0.0.1:1445-:445 -device e1000e,netdev=net0 -display none -no-reboot"
{
  echo "commit=$(git rev-parse HEAD 2>/dev/null || echo unknown)"
  echo "host_bind=$PORTAL guest_portal=10.0.2.2:3260 mount_user=nkprobe hive_policy=wine_prefix_sync iqn=$IQN image=${IMAGE:-unset} disk=ich9-ahci/ide-hd(inbox storahci) nic=e1000e(inbox) kernel=NkDropInWin10 share=SMB hostfwd=127.0.0.1:1445"
  echo "qemu_args=$QEMU_ARGS -serial file:$OUT/serial.log"
  uname -r; ls -l /dev/kvm /dev/ntsync 2>&1
  qemu-system-x86_64 --version 2>&1 | head -1
} | tee "$OUT/topology.txt"

# --- preflight: fail fast, blocked explicit ---
blocked=""
[ -e /dev/kvm ] || blocked="$blocked no-/dev/kvm"
command -v qemu-system-x86_64 >/dev/null || blocked="$blocked no-qemu"
ls /usr/lib/*/qemu/block-iscsi.so >/dev/null 2>&1 || \
  qemu-system-x86_64 -drive driver=iscsi,help >/dev/null 2>&1 || \
  blocked="$blocked no-qemu-block-iscsi"
if command -v targetcli >/dev/null; then TARGET=targetcli
elif command -v tgtadm >/dev/null; then TARGET=tgt
else TARGET=none; blocked="$blocked no-iscsi-target(targetcli/tgt)"; fi
[ -n "$IMAGE" ] && [ -f "$IMAGE" ] || blocked="$blocked no-IMAGE"
command -v smbclient >/dev/null || blocked="$blocked no-smbclient(legB)"
if [ -z "${SMB_AUTH:-}" ] || [ ! -f "${SMB_AUTH:-/nonexistent}" ]; then
  blocked="$blocked no-SMB_AUTH(nkprobe-creds-required)"
elif grep -qi '^username=administrator' "$SMB_AUTH"; then
  blocked="$blocked SMB_AUTH-is-Administrator(deny-meaningless)"
elif ! grep -qi '^username=nkprobe' "$SMB_AUTH"; then
  blocked="$blocked SMB_AUTH-not-nkprobe"
fi
log "preflight target=$TARGET blocked=${blocked:-none}"
if [ -n "$blocked" ]; then
  log "legA=BLOCKED$blocked"
  log "legB=BLOCKED$blocked"
  log "legC=BLOCKED$blocked"
  log "iscsi_legs=BLOCKED fails=blocked-not-counted"
  exit 3
fi

# --- iSCSI target setup (loopback portal only) ---
teardown_target() {
  if [ "$TARGET" = targetcli ]; then
    sudo targetcli /iscsi delete "$IQN" >/dev/null 2>&1 || true
    sudo targetcli /backstores/fileio delete win10-root >/dev/null 2>&1 || true
  else
    sudo tgtadm --lld iscsi --op delete --mode target --tid 1 >/dev/null 2>&1 || true
  fi
}
trap teardown_target EXIT INT TERM
teardown_target
if [ "$TARGET" = targetcli ]; then
  sudo targetcli /backstores/fileio create win10-root "$IMAGE" >>"$OUT/target.log" 2>&1
  sudo targetcli /iscsi create "$IQN" >>"$OUT/target.log" 2>&1
  sudo targetcli "/iscsi/$IQN/tpg1/portals" create 127.0.0.1 3260 >>"$OUT/target.log" 2>&1
  sudo targetcli "/iscsi/$IQN/tpg1/luns" create /backstores/fileio/win10-root >>"$OUT/target.log" 2>&1
  sudo targetcli "/iscsi/$IQN/tpg1/acls" create iqn.2026-12.tree.rustytree:host >>"$OUT/target.log" 2>&1
  sudo targetcli "/iscsi/$IQN/tpg1" set attribute authentication=0 demo_mode_write_protect=0 generate_node_acls=0 cache_dynamic_acls=0 >>"$OUT/target.log" 2>&1
else
  sudo tgtadm --lld iscsi --op new --mode target --tid 1 -T "$IQN" >>"$OUT/target.log" 2>&1
  sudo tgtadm --lld iscsi --op new --mode logicalunit --tid 1 --lun 1 -b "$IMAGE" >>"$OUT/target.log" 2>&1
  sudo tgtadm --lld iscsi --op bind --mode target --tid 1 -I 127.0.0.1 >>"$OUT/target.log" 2>&1
fi
log "target=up portal=127.0.0.1:3260 iqn=$IQN"

QPID=""
boot_guest() { # $1 = serial log
  # shellcheck disable=SC2086
  scripts/iscsi-guard.sh "$IMAGE" "$PORTAL" -- $QEMU_ARGS -serial "file:$1" \
    >"$OUT/qemu.out" 2>&1 &
  QPID=$!
}
wait_marker() { # $1 = serial log
  i=0
  while [ $i -lt "$BOOT_TIMEOUT" ]; do
    grep -Eq "$SERIAL_MARKER" "$1" 2>/dev/null && return 0
    kill -0 "$QPID" 2>/dev/null || return 1
    sleep 2; i=$((i+2))
  done
  return 1
}
stop_guest() { kill "$QPID" 2>/dev/null || true; wait "$QPID" 2>/dev/null || true; }
smb() { # smbclient as restricted nkprobe, loopback hostfwd port
  smbclient "$SMB_SHARE" -p 1445 -A "$SMB_AUTH" "$@"
}
wait_ready() { # guest ready marker dirty:false, not SMB-up alone
  i=0; while [ $i -lt 60 ]; do
    smb -c "get rustytree-ready.json $OUT/ready.json" >/dev/null 2>&1 && \
      grep -q '"dirty":false' "$OUT/ready.json" 2>/dev/null && return 0
    sleep 2; i=$((i+1))
  done; return 1
}

fails=0

# --- Leg A: live LUN boot, exclusive, 5 reconnect cycles ---
a_fails=0; i=1
while [ $i -le "$CYCLES" ]; do
  boot_guest "$OUT/serial-a$i.log"
  if wait_marker "$OUT/serial-a$i.log"; then
    # Exclusive: second launcher must be refused by guard lock.
    if scripts/iscsi-guard.sh "$IMAGE" "$PORTAL" -- true >>"$OUT/guard-a$i.log" 2>&1; then
      log "legA cycle$i FAIL second-launcher-allowed"; a_fails=$((a_fails+1))
    else log "legA cycle$i ok marker+exclusive"; fi
  else log "legA cycle$i FAIL no-marker"; a_fails=$((a_fails+1)); fi
  stop_guest; i=$((i+1))
done
log "legA cycles=$CYCLES fails=$a_fails"; fails=$((fails+a_fails))

# --- Leg B: SMB deny-write parity, 5 cycles (guest stays up) ---
b_fails=0
boot_guest "$OUT/serial-b.log"
if wait_marker "$OUT/serial-b.log" && wait_ready; then
  head -c 256 /dev/urandom > "$OUT/save-local.dat"
  i=1
  while [ $i -le "$CYCLES" ]; do
    smb -c "put $OUT/save-local.dat save.dat" >>"$OUT/smb-b$i.log" 2>&1
    smb -c "get save.dat $OUT/save-back.dat" >>"$OUT/smb-b$i.log" 2>&1
    cmp -s "$OUT/save-local.dat" "$OUT/save-back.dat" || { log "legB cycle$i FAIL roundtrip"; b_fails=$((b_fails+1)); }
    # Authoritative deny: write to protected path must be denied by
    # guest NTFS/SMB; read must succeed. No permissive fallback.
    if smb -c "put $OUT/save-local.dat $SMB_DENY_FILE" >>"$OUT/smb-b$i.log" 2>&1; then
      log "legB cycle$i FAIL deny-write-allowed"; b_fails=$((b_fails+1))
    fi
    grep -qi "ACCESS_DENIED\|NT_STATUS_ACCESS_DENIED" "$OUT/smb-b$i.log" || \
      { log "legB cycle$i FAIL deny-not-access-denied-status"; b_fails=$((b_fails+1)); }
    smb -c "get $SMB_DENY_FILE $OUT/deny-back.dat" >>"$OUT/smb-b$i.log" 2>&1 || \
      { log "legB cycle$i FAIL deny-read-refused"; b_fails=$((b_fails+1)); }
    command -v smbcacls >/dev/null && \
      smbcacls "$SMB_SHARE" "$SMB_DENY_FILE" -p 1445 ${SMB_AUTH:+-A "$SMB_AUTH"} \
        >"$OUT/sd-b$i.txt" 2>&1 || echo "smbcacls=absent" >"$OUT/sd-b$i.txt"
    log "legB cycle$i done"; i=$((i+1))
  done
else log "legB FAIL guest-no-marker"; b_fails=$((b_fails+1)); fi
stop_guest
log "legB cycles=$CYCLES fails=$b_fails"; fails=$((fails+b_fails))

# --- Leg C: hard-kill dirty, fail closed, replay, 5 cycles ---
c_fails=0; i=1
while [ $i -le "$CYCLES" ]; do
  boot_guest "$OUT/serial-c$i.log"
  if ! wait_marker "$OUT/serial-c$i.log"; then
    log "legC cycle$i FAIL pre-kill-no-marker"; c_fails=$((c_fails+1)); stop_guest; i=$((i+1)); continue
  fi
  # Write pattern + flush through share, then hard-kill mid-run.
  head -c 4096 /dev/urandom > "$OUT/pattern.dat"
  smb -c "put $OUT/pattern.dat pattern.dat" >>"$OUT/smb-c$i.log" 2>&1
  sync
  kill -9 "$QPID" 2>/dev/null; wait "$QPID" 2>/dev/null || true
  umount -f /mnt/rustytree-win 2>/dev/null || umount -l /mnt/rustytree-win 2>/dev/null || true
  # Host rw must refuse while guest down/dirty (guard, never mount).
  echo "$QPID" > "$OUT/dead.pid"
  if scripts/smb-guard.sh "$OUT/dead.pid" "$IMAGE" >>"$OUT/smb-c$i.log" 2>&1; then
    log "legC cycle$i FAIL smb-guard-allowed-dead-guest"; c_fails=$((c_fails+1))
  fi
  # Fail closed: share must refuse while guest down/dirty; host mount
  # is never attempted by this harness (policy, topology contract).
  if smb -c "get save.dat $OUT/save-dirty.dat" >>"$OUT/smb-c$i.log" 2>&1; then
    log "legC cycle$i FAIL share-open-while-dirty"; c_fails=$((c_fails+1))
  else log "legC cycle$i fail-closed-ok"; fi
  # Next boot: guest replays $LogFile/CLFS, save intact.
  boot_guest "$OUT/serial-c$i-replay.log"
  if wait_marker "$OUT/serial-c$i-replay.log"; then
    smb -c "get save.dat $OUT/save-replay.dat" >>"$OUT/smb-c$i.log" 2>&1
    cmp -s "$OUT/save-local.dat" "$OUT/save-replay.dat" || \
      { log "legC cycle$i FAIL save-not-intact-after-replay"; c_fails=$((c_fails+1)); }
    log "legC cycle$i replay-ok"
  else log "legC cycle$i FAIL replay-no-marker"; c_fails=$((c_fails+1)); fi
  stop_guest; i=$((i+1))
done
log "legC cycles=$CYCLES fails=$c_fails"; fails=$((fails+c_fails))

log "iscsi_legs cycles=$CYCLES fails=$fails"
python3 scripts/manifest.py "$OUT/manifest.json" "$CYCLES" "$fails" \
  live_lun_boot=fails:$a_fails smb_deny_write=fails:$b_fails hard_kill_dirty=fails:$c_fails || true
[ "$fails" -eq 0 ]
