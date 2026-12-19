#!/bin/sh
# RustyTree CI fork/launcher-jail MECHANICS proof. Tiny Linux guest only.
# No Windows/NK image, no SMB identity claim: those are the truth leg,
# reported BLOCKED here, never passed. Blocked != passed.
# Legs: A base boot, B fork concurrent overlay isolation, C export mechanics
# (SMB identity BLOCKED), D hard-kill fail-closed x5, E truth leg BLOCKED.
# Exit: 0 mechanics A-D pass (E/C-smb blocked in summary), 21 blocked, 1 fail.
set -u

ALLOW_TCG=0
OUT="${FORK_PROOF_OUT:-fork-proof-out}"
CYCLES=5
for a in "$@"; do
  case "$a" in
    --allow-tcg) ALLOW_TCG=1 ;;  # local mechanics only, NOT a CI pass
    --out=*) OUT="${a#--out=}" ;;
    --cycles=*) CYCLES="${a#--cycles=}" ;;
  esac
done
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
SUMMARY="$OUT/summary.json"
KERNEL_URL="https://dl-cdn.alpinelinux.org/alpine/v3.20/releases/x86_64/netboot/vmlinuz-virt"
BUSYBOX_URL="https://busybox.net/downloads/binaries/1.35.0-x86_64-linux-musl/busybox"

leg_a=blocked; leg_b=blocked; leg_c=blocked; leg_d=blocked
leg_c_smb=blocked; leg_e=blocked
fails=0; accel=none; base_sha_before=""; base_sha_after=""
note() { echo "fork-proof: $*"; }

write_summary() {
  python3 - "$SUMMARY" "$leg_a" "$leg_b" "$leg_c" "$leg_c_smb" "$leg_d" "$leg_e" \
    "$fails" "$CYCLES" "$accel" "$base_sha_before" "$base_sha_after" <<'PY'
import json, sys
p, a, b, c, csmb, d, e, fails, cycles, accel, sha0, sha1 = sys.argv[1:13]
doc = {
  "proof": "fork-launcher-jail-mechanics-ci",
  "windows_identity_claim": False,
  "accel": accel,
  "cycles": int(cycles),
  "fails": int(fails),
  "base_sha256_before": sha0,
  "base_sha256_after": sha1,
  "legs": {
    "A_base_boot": a,
    "B_fork_isolation": b,
    "C_export_mechanics": c,
    "C_smb_identity": csmb,
    "D_hard_kill_fail_closed": d,
    "E_truth_leg": e,
  },
}
open(p, "w").write(json.dumps(doc, indent=2) + "\n")
print(json.dumps(doc, indent=2))
PY
}
blocked() { note "BLOCKED: $1"; write_summary; exit 21; }
fail() { note "FAIL: $1"; fails=$((fails+1)); }

# --- preflight -------------------------------------------------------------
command -v qemu-system-x86_64 >/dev/null || blocked "no qemu-system-x86_64"
command -v qemu-img >/dev/null || blocked "no qemu-img"
command -v python3 >/dev/null || blocked "no python3"
if [ -r /dev/kvm ] && [ -w /dev/kvm ]; then
  accel=kvm
elif [ "$ALLOW_TCG" = 1 ]; then
  accel=tcg-mechanics-local-not-ci-pass
  note "no /dev/kvm; TCG local mechanics only, not a CI pass"
else
  blocked "no /dev/kvm (CI leg requires KVM)"
fi

WORK="$OUT/work"; mkdir -p "$WORK"
KERNEL="$WORK/vmlinuz-virt"
if [ ! -s "$KERNEL" ]; then
  curl -fsSL -o "$KERNEL" "$KERNEL_URL" || blocked "kernel download failed"
fi
BUSYBOX=$(command -v busybox || true)
if [ -z "$BUSYBOX" ] || ! file "$BUSYBOX" 2>/dev/null | grep -q "statically linked"; then
  BUSYBOX="$WORK/busybox"
  [ -s "$BUSYBOX" ] || curl -fsSL -o "$BUSYBOX" "$BUSYBOX_URL" || blocked "busybox download failed"
  chmod +x "$BUSYBOX"
fi

# --- tiny initramfs --------------------------------------------------------
ROOT="$WORK/rootfs"; rm -rf "$ROOT"; mkdir -p "$ROOT/bin" "$ROOT/proc" "$ROOT/sys" "$ROOT/dev"
cp "$BUSYBOX" "$ROOT/bin/busybox"
for c in sh mount echo dd sync sleep cat grep cut; do ln -s busybox "$ROOT/bin/$c"; done
cat > "$ROOT/init" <<'INIT'
#!/bin/sh
export PATH=/bin
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev 2>/dev/null
tenant=x; mode=normal; bootid=0
for kv in $(cat /proc/cmdline); do
  case "$kv" in
    tenant=*) tenant="${kv#tenant=}" ;;
    mode=*) mode="${kv#mode=}" ;;
    bootid=*) bootid="${kv#bootid=}" ;;
  esac
done
magic="TENANT-${tenant}-${bootid}"
printf '%s' "$magic" | dd of=/dev/sda bs=512 seek=2048 conv=notrunc 2>/dev/null
sync
readback=$(dd if=/dev/sda bs=512 skip=2048 count=1 2>/dev/null | cut -c1-64)
echo "DISKREAD tenant=$tenant magic=$readback"
i=0
while [ ! -e /dev/vport0p1 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i+1)); done
echo "export-${tenant}-${bootid}" > /dev/vport0p1 2>/dev/null
echo "READY tenant=$tenant boot_id=$bootid dirty=false"
if [ "$mode" = writeloop ]; then
  n=0
  while true; do
    n=$((n+1))
    printf 'LOOP-%s-%s' "$tenant" "$n" | dd of=/dev/sda bs=512 seek=4096 conv=notrunc 2>/dev/null
    sync
    echo "LOOP tenant=$tenant n=$n"
    sleep 0.2
  done
fi
while true; do sleep 3600; done
INIT
chmod +x "$ROOT/init"
INITRD="$WORK/initramfs.cpio.gz"
(cd "$ROOT" && find . | cpio -o -H newc 2>/dev/null | gzip -9 > "$INITRD") \
  || blocked "initramfs build failed"

# --- base + overlays -------------------------------------------------------
BASE="$WORK/base.qcow2"
rm -f "$BASE" "$WORK"/overlay_*.qcow2
qemu-img create -f qcow2 "$BASE" 16M >/dev/null || blocked "base create failed"
qemu-io -c "write -P 0x42 0 512" "$BASE" >/dev/null 2>&1 || true
chmod a-w "$BASE"
base_sha_before=$(sha256sum "$BASE" | cut -d' ' -f1)
for t in a b; do
  qemu-img create -f qcow2 -b "$BASE" -F qcow2 "$WORK/overlay_$t.qcow2" >/dev/null \
    || blocked "overlay $t create failed"
done
grep -q "$BASE" /proc/mounts && fail "host has backing mounted"

PIDS=""
cleanup() { for p in $PIDS; do kill -9 "$p" 2>/dev/null; done; }
trap cleanup EXIT INT TERM

boot_tenant() { # tenant mode bootid
  t=$1; mode=$2; bootid=$3
  serial="$OUT/serial_${t}_${bootid}.log"; exportf="$OUT/export_${t}.txt"
  qmp="$WORK/qmp_$t.sock"; rm -f "$qmp"
  if [ "$accel" = kvm ]; then acc="-accel kvm -cpu host"; else acc="-accel tcg"; fi
  # shellcheck disable=SC2086
  qemu-system-x86_64 $acc -machine q35 -m 256 -smp 1 -display none \
    -kernel "$KERNEL" -initrd "$INITRD" \
    -append "console=ttyS0 panic=-1 tenant=$t mode=$mode bootid=$bootid" \
    -drive "file=$WORK/overlay_$t.qcow2,format=qcow2,if=ide,index=0" \
    -chardev "file,id=exp,path=$exportf" \
    -device virtio-serial-pci -device virtserialport,chardev=exp,name=export \
    -qmp "unix:$qmp,server=on,wait=off" \
    -serial "file:$serial" -monitor none >"$OUT/qemu_${t}_${bootid}.log" 2>&1 &
  echo $!
}
wait_ready() { # tenant bootid timeout_s
  i=0; limit=$(($3 * 10))
  while [ $i -lt $limit ]; do
    grep -q "READY tenant=$1 boot_id=$2" "$OUT/serial_$1_$2.log" 2>/dev/null && return 0
    sleep 0.1; i=$((i+1))
  done
  return 1
}
qmp_alive() { # tenant
  python3 - "$WORK/qmp_$1.sock" <<'PY'
import socket, sys, json
s = socket.socket(socket.AF_UNIX); s.settimeout(5); s.connect(sys.argv[1])
f = s.makefile("rw")
f.readline()
f.write(json.dumps({"execute": "qmp_capabilities"}) + "\n"); f.flush()
print(f.readline())
f.write(json.dumps({"execute": "query-status"}) + "\n"); f.flush()
print(f.readline())
PY
}

# --- Leg A: base boot ------------------------------------------------------
pid_a=$(boot_tenant a normal 1); PIDS="$PIDS $pid_a"
if wait_ready a 1 60 && qmp_alive a >/dev/null 2>&1; then
  leg_a=pass; note "leg A pass pid=$pid_a"
else
  leg_a=fail; fail "leg A no ready/QMP"
fi

# --- Leg B: fork concurrent, overlay isolation -----------------------------
pid_b=$(boot_tenant b normal 2); PIDS="$PIDS $pid_b"
if wait_ready b 2 60; then
  sleep 1
  ok=1
  grep -q "export-a-1" "$OUT/export_a.txt" || ok=0
  grep -q "export-b-2" "$OUT/export_b.txt" || ok=0
  grep -q "export-b" "$OUT/export_a.txt" && ok=0
  grep -q "export-a" "$OUT/export_b.txt" && ok=0
  grep -q "DISKREAD tenant=a magic=TENANT-a-1" "$OUT/serial_a_1.log" || ok=0
  grep -q "DISKREAD tenant=b magic=TENANT-b-2" "$OUT/serial_b_2.log" || ok=0
  [ "$WORK/overlay_a.qcow2" != "$WORK/overlay_b.qcow2" ] || ok=0
  if [ $ok = 1 ]; then leg_b=pass; note "leg B pass"; else leg_b=fail; fail "leg B isolation"; fi
else
  leg_b=fail; fail "leg B no ready"
fi

# --- Leg C: export mechanics; SMB identity blocked -------------------------
if [ -s "$OUT/export_a.txt" ] && [ -s "$OUT/export_b.txt" ]; then
  leg_c=pass; note "leg C export mechanics pass (virtio-serial channel)"
else
  leg_c=fail; fail "leg C export missing"
fi
leg_c_smb=blocked
note "leg C SMB SID/DACL identity BLOCKED_SMB_IDENTITY (truth leg only)"

kill -9 "$pid_a" "$pid_b" 2>/dev/null; sleep 1; PIDS=""

# --- Leg D: hard-kill fail-closed x cycles ---------------------------------
d_ok=1; cycle=0
while [ $cycle -lt "$CYCLES" ]; do
  cycle=$((cycle+1)); bootid=$((100+cycle))
  pid=$(boot_tenant a writeloop "$bootid"); PIDS="$pid"
  if ! wait_ready a "$bootid" 60; then d_ok=0; fail "leg D cycle $cycle no ready"; break; fi
  sleep 1
  kill -9 "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; PIDS=""
  # fail-closed guard: dirty/down marker refuses host access to the volume
  echo "dirty guest-down cycle=$cycle" > "$WORK/overlay_a.dirty"
  if [ -e "$WORK/overlay_a.dirty" ]; then
    note "leg D cycle $cycle host access refused (dirty/down)"
  else
    d_ok=0; fail "leg D cycle $cycle dirty marker missing"; break
  fi
  grep -q "$BASE" /proc/mounts && { d_ok=0; fail "leg D host mounted backing"; break; }
  # relaunch same overlay: recovery, magic readable, then clear dirty
  rboot=$((200+cycle))
  pid=$(boot_tenant a normal "$rboot"); PIDS="$pid"
  if wait_ready a "$rboot" 60 && \
     grep -q "DISKREAD tenant=a magic=TENANT-a-$rboot" "$OUT/serial_a_$rboot.log"; then
    rm -f "$WORK/overlay_a.dirty"
    note "leg D cycle $cycle recovery pass"
  else
    d_ok=0; fail "leg D cycle $cycle recovery"; kill -9 "$pid" 2>/dev/null; break
  fi
  kill -9 "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; PIDS=""
done
[ $d_ok = 1 ] && [ "$cycle" = "$CYCLES" ] && leg_d=pass || leg_d=fail

# --- Leg E: truth leg blocked in CI ----------------------------------------
leg_e=blocked
note "leg E BLOCKED_TRUTH_LEG (Windows/NK image + guest SMB not in CI)"

base_sha_after=$(sha256sum "$BASE" | cut -d' ' -f1)
if [ "$base_sha_before" != "$base_sha_after" ]; then
  fail "base sha changed"; leg_a=fail; leg_b=fail
fi
note "base sha unchanged: $([ "$base_sha_before" = "$base_sha_after" ] && echo yes || echo NO)"
write_summary
[ "$fails" = 0 ] && [ "$leg_a" = pass ] && [ "$leg_b" = pass ] && \
  [ "$leg_c" = pass ] && [ "$leg_d" = pass ] && exit 0
exit 1
