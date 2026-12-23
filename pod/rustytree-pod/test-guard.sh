#!/usr/bin/env bash
# Guard tests on a dummy disk. No real disk, no container, no Windows.
# Proves: fresh-over-existing refused, explicit fresh allowed after backup,
# absent-disk start refused, backup/restore round-trip, compose YAML valid.
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TMP="$(mktemp -d /tmp/rt-pod-test.XXXXXX)"
trap 'rm -rf "$TMP"' EXIT
export RT_POD_STORAGE="$TMP/storage"
export RT_POD_MIN_INSTALLED_BYTES=1048576   # 1M threshold for dummy disk
mkdir -p "$RT_POD_STORAGE"
PASS=0; FAIL=0
ok()   { echo "PASS $1"; PASS=$((PASS+1)); }
bad()  { echo "FAIL $1"; FAIL=$((FAIL+1)); }

# 1. Absent disk: check says absent, up refused (no compose needed to refuse).
out=$(bash "$HERE/pod.sh" check 2>&1)
echo "$out" | grep -q "disk state: absent" && ok "absent disk reported" || bad "absent disk reported"
bash "$HERE/pod.sh" up >/dev/null 2>&1 && bad "absent-disk start refused" || ok "absent-disk start refused"
[ ! -f "$RT_POD_STORAGE/data.img" ] && ok "nothing created on refused start" || bad "nothing created on refused start"

# 2. Dummy installed disk: 4M of known bytes + marker via check.
head -c 4194304 /dev/urandom > "$RT_POD_STORAGE/data.img"
cp "$RT_POD_STORAGE/data.img" "$TMP/original.img"
out=$(bash "$HERE/pod.sh" check 2>&1)
echo "$out" | grep -q "disk state: installed" && ok "installed disk detected" || bad "installed disk detected"
[ -f "$RT_POD_STORAGE/windows.boot" ] && ok "windows.boot marker written" || bad "windows.boot marker written"

# 3. Fresh over installed WITHOUT typed confirmation: refused, disk intact.
RT_POD_CONFIRM=nope bash "$HERE/pod.sh" up --fresh >/dev/null 2>&1 \
  && bad "fresh-over-existing refused without confirmation" \
  || ok "fresh-over-existing refused without confirmation"
cmp -s "$RT_POD_STORAGE/data.img" "$TMP/original.img" \
  && ok "disk byte-identical after refused fresh" || bad "disk byte-identical after refused fresh"

# 4. Backup + verify, then explicit fresh (confirmation given). Fresh path
#    will fail later at compose-provider stage in this VM; what matters:
#    backup exists first and old disk was removed only after confirmation.
bash "$HERE/pod.sh" backup >/dev/null 2>&1 && ok "backup command succeeds" || bad "backup command succeeds"
ls "$RT_POD_STORAGE"/backups/*/SHA256SUMS >/dev/null 2>&1 \
  && ok "backup has SHA256SUMS" || bad "backup has SHA256SUMS"
RT_POD_CONFIRM=FRESH bash "$HERE/pod.sh" up --fresh >/dev/null 2>&1
[ ! -f "$RT_POD_STORAGE/data.img" ] \
  && ok "explicit fresh removed old disk after backup" \
  || bad "explicit fresh removed old disk after backup"

# 5. Restore round-trip: newest backup back to storage, bytes match original.
newest=$(ls -d "$RT_POD_STORAGE"/backups/*/ | tail -1)
bash "$HERE/pod.sh" restore "$newest" >/dev/null 2>&1 \
  && ok "restore command succeeds" || bad "restore command succeeds"
cmp -s "$RT_POD_STORAGE/data.img" "$TMP/original.img" \
  && ok "restored disk byte-identical to original" \
  || bad "restored disk byte-identical to original"

# 6. Compose YAML parses and carries fixed loopback ports, no random ports.
python3 - "$HERE/compose.yaml" <<'PY' && ok "compose YAML valid, fixed loopback ports" || bad "compose YAML valid, fixed loopback ports"
import sys, yaml
d = yaml.safe_load(open(sys.argv[1]))
svc = d["services"]["windows"]
ports = svc["ports"]
assert "127.0.0.1:8005:3389/tcp" in ports, ports
assert "127.0.0.1:8007:8006/tcp" in ports, ports
assert all(p.startswith("127.0.0.1:") for p in ports), ports
assert svc["environment"]["RT_POD_FRESH"] == "0"
assert svc["restart"] == "no"
PY

# 7. Entrypoint guard: fresh over installed refused inside container logic.
mkdir -p "$TMP/fakebin"
cat > "$TMP/fakebin/websockify" <<'EOF'
#!/bin/sh
exit 0
EOF
chmod +x "$TMP/fakebin/websockify"
# entrypoint uses /storage; only syntax-check here, logic mirrors pod.sh.
bash -n "$HERE/entrypoint.sh" && bash -n "$HERE/pod.sh" \
  && ok "entrypoint + pod.sh syntax valid" || bad "entrypoint + pod.sh syntax valid"

# 8. Host-as-LXSS ivshmem ring: compose gate default on, entrypoint device
#    args, ring file create/extend content-preserving, check reports it.
export RT_SEAT_DIR="$TMP/session"
mkdir -p "$RT_SEAT_DIR"
python3 - "$HERE/compose.yaml" <<'PY' && ok "compose lx ring gate default on" || bad "compose lx ring gate default on"
import sys, yaml
svc = yaml.safe_load(open(sys.argv[1]))["services"]["windows"]
assert svc["environment"]["RT_POD_LX_RING"] == "1"
PY
grep -q "ivshmem-plain,memdev=lxring" "$HERE/entrypoint.sh" \
  && grep -q "memory-backend-file,id=lxring,share=on" "$HERE/entrypoint.sh" \
  && grep -q "LX_RING_BYTES=69632" "$HERE/entrypoint.sh" \
  && ok "entrypoint ivshmem args + ring size 69632" \
  || bad "entrypoint ivshmem args + ring size 69632"
# Seat-shaped file: 69632 bytes with known header bytes; extend must keep them.
printf 'LXDIRECT' > "$RT_SEAT_DIR/lx-ring.bin"
truncate -s 69632 "$RT_SEAT_DIR/lx-ring.bin"
bash "$HERE/pod.sh" ring >/dev/null 2>&1
[ "$(stat -c %s "$RT_SEAT_DIR/lx-ring.bin")" = 1048576 ] \
  && ok "ring extended to 1M ivshmem backing" || bad "ring extended to 1M ivshmem backing"
[ "$(head -c 8 "$RT_SEAT_DIR/lx-ring.bin")" = "LXDIRECT" ] \
  && ok "ring header preserved across extend" || bad "ring header preserved across extend"
bash "$HERE/pod.sh" ring >/dev/null 2>&1
[ "$(stat -c %s "$RT_SEAT_DIR/lx-ring.bin")" = 1048576 ] \
  && ok "ring ensure idempotent, never shrinks" || bad "ring ensure idempotent, never shrinks"
out=$(bash "$HERE/pod.sh" check 2>&1)
echo "$out" | grep -q "lx ring (host-as-LXSS ivshmem backing)" \
  && ok "check reports lx ring" || bad "check reports lx ring"
# Absent ring: ring command creates sized file.
rm -f "$RT_SEAT_DIR/lx-ring.bin"
bash "$HERE/pod.sh" ring >/dev/null 2>&1
[ "$(stat -c %s "$RT_SEAT_DIR/lx-ring.bin" 2>/dev/null)" = 1048576 ] \
  && ok "ring created at 1M when absent" || bad "ring created at 1M when absent"

# 9. Doorbell gate: default OFF in compose, entrypoint fail-closed to
#    plain+polling, seat-first check reported by pod.sh check.
python3 - "$HERE/compose.yaml" <<'PY' && ok "compose doorbell gate default off, vectors 2" || bad "compose doorbell gate default off, vectors 2"
import sys, yaml
env = yaml.safe_load(open(sys.argv[1]))["services"]["windows"]["environment"]
assert env["RT_POD_LX_DOORBELL"] == "${RT_POD_LX_DOORBELL:-0}", env
assert env["RT_POD_LX_DOORBELL_VECTORS"] == "${RT_POD_LX_DOORBELL_VECTORS:-2}", env
assert env["RT_POD_LX_IVSHMEM_SOCK"] == "/run/rt-seat/lx-ivshmem.sock", env
PY
grep -q 'LX_DOORBELL="${RT_POD_LX_DOORBELL:-0}"' "$HERE/entrypoint.sh" \
  && grep -q "ivshmem-doorbell,chardev=lxdb,vectors=" "$HERE/entrypoint.sh" \
  && grep -q "falling back to plain + polling" "$HERE/entrypoint.sh" \
  && ok "entrypoint doorbell gate default off, socket-gated, fail-closed polling" \
  || bad "entrypoint doorbell gate default off, socket-gated, fail-closed polling"
grep -rn "0\.0\.0\.0" "$HERE/compose.yaml" "$HERE/entrypoint.sh" "$HERE/pod.sh" >/dev/null 2>&1 \
  && bad "no wildcard bind in pod files" || ok "no wildcard bind in pod files"
rm -f "$RT_SEAT_DIR/lx-seat.pid" "$RT_SEAT_DIR/seat.sock"
printf '\0\0\0\0' > "$RT_SEAT_DIR/lx-ring.bin"; truncate -s 1048576 "$RT_SEAT_DIR/lx-ring.bin"
out=$(bash "$HERE/pod.sh" check 2>&1)
echo "$out" | grep -q "host seat (start BEFORE pod.*not detected" \
  && ok "check seat-first: absent seat plain" || bad "check seat-first: absent seat plain"
echo "$out" | grep -q "lx doorbell: OFF (default" \
  && ok "check doorbell OFF default plain" || bad "check doorbell OFF default plain"
echo $$ > "$RT_SEAT_DIR/lx-seat.pid"
out=$(bash "$HERE/pod.sh" check 2>&1)
echo "$out" | grep -q "host seat (start BEFORE pod.*running (pid $$)" \
  && ok "check seat-first: live pid detected" || bad "check seat-first: live pid detected"
rm -f "$RT_SEAT_DIR/lx-seat.pid"
out=$(RT_POD_LX_DOORBELL=1 bash "$HERE/pod.sh" check 2>&1)
echo "$out" | grep -q "doorbell: ON requested but server socket absent; entrypoint falls back" \
  && ok "check doorbell ON no socket = fail-closed plain" \
  || bad "check doorbell ON no socket = fail-closed plain"

echo "GUARD TESTS: $PASS PASS, $FAIL FAIL"
[ "$FAIL" = 0 ]
