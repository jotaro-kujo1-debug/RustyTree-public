#!/bin/bash
# lx-doorbell prototype tests: YAML parse, loopback grep, mingw compile.
# Membrane: no QEMU boot, no guest load, no MSI delivered.
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
PASS=0; FAIL=0
ok()  { PASS=$((PASS+1)); echo "PASS $1"; }
bad() { FAIL=$((FAIL+1)); echo "FAIL $1"; }

python3 - "$HERE/compose.fragment.yaml" <<'PY' && ok "compose fragment YAML parses" || bad "compose fragment YAML parses"
import sys, yaml
d = yaml.safe_load(open(sys.argv[1]))
assert d["services"]["lx-ivshmem-server"]["restart"] == "no"
assert d["services"]["windows"]["environment"]["RT_POD_LX_DOORBELL"] == "0"
assert "ports" not in d["services"]["lx-ivshmem-server"]
PY

if grep -rn "0\.0\.0\.0" "$HERE" --include='*.yaml' --include='*.c' >/dev/null; then
  bad "no 0.0.0.0 bind"
else
  ok "no 0.0.0.0 bind"
fi

grep -q "ivshmem-doorbell,chardev=lxdb,vectors=2" "$HERE/compose.fragment.yaml" \
  && ok "qemu doorbell args documented vectors=2" \
  || bad "qemu doorbell args documented vectors=2"

OUT="$(mktemp -d)"
if x86_64-w64-mingw32-gcc -Wall -Wextra -I/usr/x86_64-w64-mingw32/include/ddk -c \
     "$HERE/guest/lxdoorbell_stub.c" -o "$OUT/lxdoorbell_stub.o" 2>"$OUT/cc.log"; then
  ok "guest stub mingw compile ($(stat -c %s "$OUT/lxdoorbell_stub.o") bytes object)"
else
  bad "guest stub mingw compile"; cat "$OUT/cc.log"
fi
rm -rf "$OUT"

if python3 "$HERE/host/test_ivshmem_client.py" >"$HERE/host/.test.log" 2>&1; then
  ok "ivshmem client socketpair/eventfd ($(tail -1 "$HERE/host/.test.log"))"
else
  bad "ivshmem client socketpair/eventfd"; cat "$HERE/host/.test.log"
fi
rm -f "$HERE/host/.test.log"

echo "lx-doorbell: PASS=$PASS FAIL=$FAIL"
[ "$FAIL" -eq 0 ]
