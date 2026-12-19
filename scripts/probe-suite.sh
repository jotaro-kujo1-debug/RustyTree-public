#!/bin/sh
# Three legs in order, machine-readable JSON lines, explicit BLOCKED.
# Exit: 0 all pass, 3 any blocked, 1 any fail. 5-cycle baseline per leg.
set -u
cd "$(dirname "$0")/.."
out=${1:-probe-results.json}; : > "$out"
commit=$(git rev-parse --short HEAD 2>/dev/null || echo unknown)
rc=0
leg() {
  name=$1; shift; start=$(date +%s)
  if "$@" > "/tmp/probe-$name.log" 2>&1; then status=pass
  elif [ $? -eq 3 ]; then status=blocked; [ $rc -eq 0 ] && rc=3
  else status=fail; rc=1; fi
  printf '{"leg":"%s","status":"%s","seconds":%d,"commit":"%s","cycles":5}\n' \
    "$name" "$status" "$(( $(date +%s) - start ))" "$commit" >> "$out"
  echo "$name: $status (log /tmp/probe-$name.log)"
}
python3 scripts/validate-topology.py topology.toml router-allowlist.toml || exit 1
leg live_lun_boot ./scripts/iscsi-legs.sh lun
leg smb_deny_write ./scripts/iscsi-legs.sh smb
leg hard_kill_dirty ./scripts/iscsi-legs.sh dirty
python3 scripts/manifest.py manifest.json 5 "$(grep -c '"status":"fail"' "$out" || true)" \
  live_lun_boot=see-$out smb_deny_write=see-$out hard_kill_dirty=see-$out || true
cat "$out"; exit $rc
