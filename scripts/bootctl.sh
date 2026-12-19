#!/bin/sh
# Orchestrator: validate -> dirty preflight -> iSCSI target (host_bind
# loopback, guest_portal 10.0.2.2) -> QEMU+QMP -> wait guest ready
# marker via SMB -> mount cifsacl as restricted nkprobe. Fail closed.
# Usage: bootctl.sh [topology.toml]
# Env: ESP_IMG, SMB_CRED_FILE (username=nkprobe/password=... runtime
#      file, mode 600, never in repo), SMB_PASS fallback env only.
set -eu
cd "$(dirname "$0")/.."
cfg=${1:-topology.toml}
python3 scripts/validate-topology.py "$cfg" router-allowlist.toml
get() { python3 -c "import tomllib; t=tomllib.load(open('$cfg','rb')); print(t['$1']['$2'])"; }
backing=$(get lun backing_disk); iqn=$(get lun target_iqn)
host_bind=$(get lun host_bind); guest_portal=$(get lun guest_portal)
mount=$(get share host_mount); serial=$(get guest serial_log)
mount_user=$(get share mount_user); marker=$(get guest ready_marker)
case "$mount_user" in [Aa]dministrator) echo "REFUSED mount as Administrator" >&2; exit 2;; esac
if awk -v i="$backing" '$1==i{f=1} END{exit !f}' /proc/mounts; then
  echo "REFUSED host has backing mounted" >&2; exit 2; fi
[ -f "$backing" ] || { echo "BLOCKED backing image missing: $backing" >&2; exit 3; }
[ -n "${ESP_IMG:-}" ] && [ -f "$ESP_IMG" ] || { echo "BLOCKED ESP_IMG unset/missing" >&2; exit 3; }
./scripts/dirty-preflight.sh "$backing"
cred=${SMB_CRED_FILE:-/run/rustytree/smb.cred}
[ -f "$cred" ] || { echo "BLOCKED SMB_CRED_FILE missing ($cred); nkprobe creds runtime-only" >&2; exit 3; }
grep -qi "^username=$mount_user" "$cred" || { echo "REFUSED cred file user != $mount_user" >&2; exit 2; }
./scripts/iscsi-target.sh "$backing" "$iqn" "$host_bind"
echo "guest attaches LUN via msiscsi portal $guest_portal iqn $iqn"
mkdir -p "$(dirname "$serial")" /run/rustytree 2>/dev/null || mkdir -p "$(dirname "$serial")"
./scripts/iscsi-guard.sh "$backing" "$host_bind" -- \
  ./scripts/qemu-launch.sh "$backing" "$ESP_IMG" "$serial" "$(get guest memory_mb)" "$(get guest cpus)" &
echo $! > /tmp/rustytree-guest.pid
# Ready = SMB up AND guest-written marker (session/token/dirty:false),
# not smbclient -L alone. Marker fetched as nkprobe via hostfwd 1445.
i=0; ready=0; while [ $i -lt 90 ]; do
  if smbclient //127.0.0.1/Users -p 1445 -A "$cred" -m SMB3 \
       -c "get $marker /tmp/$marker" >/dev/null 2>&1 \
     && grep -q '"dirty":false' "/tmp/$marker" 2>/dev/null; then ready=1; break; fi
  kill -0 "$(cat /tmp/rustytree-guest.pid)" 2>/dev/null || { echo "REFUSED guest exited before ready marker (LanmanServer under NK? see guest-provision.ps1)" >&2; exit 2; }
  i=$((i+1)); sleep 2
done
[ $ready -eq 1 ] || { echo "BLOCKED ready marker not seen in 180s; share NOT mounted (fail closed)" >&2; exit 3; }
cat "/tmp/$marker"
./scripts/smb-guard.sh /tmp/rustytree-guest.pid "$backing"
mkdir -p "$mount"
mount -t cifs //127.0.0.1/Users "$mount" -o "vers=3.1.1,port=1445,credentials=$cred,cifsacl,nounix,uid=$(id -u),gid=$(id -g)"
echo "topology up: guest $(cat /tmp/rustytree-guest.pid) share $mount as $mount_user"
command -v getcifsacl >/dev/null && getcifsacl "$mount" || echo "getcifsacl absent; use smbcacls to verify SID/DACL"
