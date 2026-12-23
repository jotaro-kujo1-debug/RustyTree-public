#!/bin/bash
# Link WRK cm registry-callback notify closure: real cmhook.o
# (CmRegisterCallback/CmUnRegisterCallback/CmpCallCallBacks/
# CmpInitCallback) on the proven value set/query closure
# (cmapi/cmsubs2/cmvalue/hivesync + cmapi2/cmtredel/cmparse/
# cmparse2/cmindex/cmname/hive*.o). Create/open invocation is
# the real cmparse.c call site; set/delete-value/delete-key
# invocation is own Nt-layer wrappers in cm-callback-shims.c
# mirroring the donor ntapi.c sequence (ntapi.c not linked),
# plus own Ex callback-block primitives and own
# CmRegisterCallbackEx altitude dispatcher (WRK v1.2 has no
# Ex/altitude model).
# Own shims: cm-parse-key-shims.c -DRT_CM_CREATE_REAL
# -DRT_CM_CALLBACK_REAL (stub CmpCallCallBacks compiled out),
# cm-create-shims.c -DRT_CM_FREEKEY_REAL,
# cm-enum-delete-shims.c -DRT_CM_VALUE_REAL,
# cm-query-flush-shims.c, cm-value-shims.c,
# cm-callback-shims.c, wrk-stubs.c.
# Donor local/read-only, never committed. The hive argument
# is COPIED into OUT and only the copy is written (create
# phase flushes it, verify phase reopens it in a fresh
# process); the source hive is never modified.
# Membrane only: container Wine proof is not PC proof, not NK
# guest proof, driver not ready, not fully built.
# Run: build-cm-callback.sh [hive]  (default: wim SYSTEM)
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
WRK="${WRK:-$HOME/workspace/donors/wrk/WRK-v1.2}"
OUT="${OUT:-$HOME/workspace/.wrk-obj-callback}"; mkdir -p "$OUT" "$OUT/wrkinc" "$OUT/verifier"
touch "$OUT/verifier/vfzwapi.h" "$OUT/verifier/vftriage.h"
# Same KeQuerySystemTime shadow as the create lane (macro reads
# the kernel shared-data page, unmapped under Wine).
cat > "$OUT/wrkinc/ntos.h" <<'EOF'
#include_next "ntos.h"
void rt_ke_query_system_time(void*);
#undef KeQuerySystemTime
#define KeQuerySystemTime(CurrentCount) rt_ke_query_system_time(CurrentCount)
EOF
OUT="$OUT" "$HERE/build-config.sh"
INC="-I $OUT -I $OUT/wrkinc -I $WRK/base/ntos/config -I $WRK/base/ntos/inc -I $WRK/public/sdk/inc -I $WRK/public/sdk/inc/crt -I $WRK/public/ddk/inc -I $WRK/public/internal -I $WRK/public/internal/base/inc -I $WRK/public/halkit/inc"
for src in cm-callback-test cm-callback-shims cm-value-shims cm-query-flush-shims; do
  clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
    -Wno-implicit-int -Wno-incompatible-pointer-types \
    -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
    $INC "$HERE/$src.c" -o "$OUT/$src.o"
done
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
  -Wno-implicit-int -Wno-incompatible-pointer-types \
  -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
  -DRT_CM_VALUE_REAL \
  $INC "$HERE/cm-enum-delete-shims.c" -o "$OUT/cm-enum-delete-shims-value.o"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
  -Wno-implicit-int -Wno-incompatible-pointer-types \
  -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
  -DRT_CM_CREATE_REAL -DRT_CM_CALLBACK_REAL \
  $INC "$HERE/cm-parse-key-shims.c" -o "$OUT/cm-parse-key-shims-callback.o"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
  -Wno-implicit-int -Wno-incompatible-pointer-types \
  -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
  -DRT_CM_FREEKEY_REAL \
  $INC "$HERE/cm-create-shims.c" -o "$OUT/cm-create-shims-freekey.o"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions "$HERE/wrk-stubs.c" -o "$OUT/wrk-stubs.o"
HIVE="$OUT/hivebin.o $OUT/hivecell.o $OUT/hivechek.o $OUT/hivefree.o $OUT/hivehint.o $OUT/hiveinit.o $OUT/hiveload.o $OUT/hivemap.o $OUT/hivesum.o $OUT/hivesync.o"
CM="$OUT/cmhook.o $OUT/cmparse.o $OUT/cmparse2.o $OUT/cmindex.o $OUT/cmvalue.o $OUT/cmname.o $OUT/cmapi.o $OUT/cmapi2.o $OUT/cmtredel.o $OUT/cmsubs2.o"
lld-link /map:"$OUT/cm-callback-test.map" /subsystem:console /entry:main /out:"$OUT/cm-callback-test.exe" \
  "$OUT/cm-callback-test.o" "$OUT/cm-callback-shims.o" "$OUT/cm-value-shims.o" \
  "$OUT/cm-query-flush-shims.o" \
  "$OUT/cm-enum-delete-shims-value.o" \
  "$OUT/cm-create-shims-freekey.o" \
  "$OUT/cm-parse-key-shims-callback.o" "$OUT/wrk-stubs.o" \
  $CM $HIVE /libpath:/usr/x86_64-w64-mingw32/lib libkernel32.a
ls -la "$OUT/cm-callback-test.exe"
echo "cm-callback closure: LINKED (0 undefined)"
if [ "${1:-}" = "--no-run" ]; then exit 0; fi
HIVE_FILE="${1:-$HOME/workspace/wim-system32-full/System32/config/SYSTEM}"
WINE="${WINE:-$HOME/workspace/wine12-work/build/loader/wine}"
export WINEPREFIX="${WINEPREFIX:-$HOME/workspace/wine-verify-prefix}"
export WINEDEBUG=-all WINEDLLOVERRIDES='winedbg.exe=d;mscoree=d;mshtml=d'
COPY="$OUT/rt-callback.hive"
cp "$HIVE_FILE" "$COPY"
chmod u+w "$COPY"
WIN_HIVE="Z:$(echo "$COPY" | sed 's|/|\\\\|g')"
echo "--- create phase (callback register/notify/veto + flush to copy) ---"
timeout 60 "$WINE" "$OUT/cm-callback-test.exe" "$WIN_HIVE" create
echo "create exit=$?"
echo "--- verify phase (fresh process, reopen flushed copy) ---"
timeout 60 "$WINE" "$OUT/cm-callback-test.exe" "$WIN_HIVE" verify
echo "verify exit=$?"
