#!/bin/bash
# Compile-check WRK v1.2 config\ TUs (donor stays local, read-only:
# ~/workspace/donors/wrk, never committed). Own glue only.
# Proven 2026-12-22: 50/52 config TUs compile; hivesum.o linked into
# hive-checksum-test.exe verified real SYSTEM.hive checksum MATCH.
set -u
WRK="${WRK:-$HOME/workspace/donors/wrk/WRK-v1.2}"
OUT="${OUT:-$HOME/workspace/.wrk-obj}"; mkdir -p "$OUT" "$OUT/wrkinc" "$OUT/verifier"
touch "$OUT/verifier/vfzwapi.h" "$OUT/verifier/vftriage.h"
SHIM="$(cd "$(dirname "$0")" && pwd)/wrk-shim-clang.h"
cd "$WRK"
INC="-I $OUT -I $OUT -I $OUT/wrkinc -I base/ntos/config -I base/ntos/inc -I public/sdk/inc -I public/sdk/inc/crt -I public/ddk/inc -I public/internal -I public/internal/base/inc -I public/halkit/inc"
ok=0; fail=0
for f in base/ntos/config/*.c; do
  n=$(basename "$f" .c)
  if clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
      -Wno-implicit-int -Wno-error=incompatible-pointer-types -Wno-incompatible-pointer-types \
      -include "$SHIM" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 $INC "$f" -o "$OUT/$n.o" 2>"$OUT/$n.err"; then
    ok=$((ok+1)); else fail=$((fail+1)); echo "FAIL $n"; fi
done
echo "config TUs compiled: OK=$ok FAIL=$fail"
