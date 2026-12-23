#!/bin/bash
# Link WRK cm create/set-value closure: cmparse.o + cmparse2.o
# (CmpDoCreate/CmpDoCreateChild) + cmindex.o + cmvalue.o +
# cmname.o on hive*.o, own KCB/Ob/Se shims
# (cm-parse-key-shims.c -DRT_CM_CREATE_REAL + cm-create-shims.c)
# + wrk-stubs.c. Donor local/read-only, never committed.
# Membrane only: container Wine proof is not PC proof, not NK
# guest proof, driver not ready, not fully built.
# Run: build-cm-create-value.sh [hive]  (default: wim SYSTEM)
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
WRK="${WRK:-$HOME/workspace/donors/wrk/WRK-v1.2}"
OUT="${OUT:-$HOME/workspace/.wrk-obj-create}"; mkdir -p "$OUT" "$OUT/wrkinc" "$OUT/verifier"
touch "$OUT/verifier/vfzwapi.h" "$OUT/verifier/vftriage.h"
# Shadow ntos.h in this lane's OUT only: KeQuerySystemTime is a
# macro (amd64.h, via ntos.h) reading the kernel shared-data
# page, unmapped under Wine; redirect it to
# rt_ke_query_system_time (cm-create-shims.c).
cat > "$OUT/wrkinc/ntos.h" <<'EOF'
#include_next "ntos.h"
void rt_ke_query_system_time(void*);
#undef KeQuerySystemTime
#define KeQuerySystemTime(CurrentCount) rt_ke_query_system_time(CurrentCount)
EOF
OUT="$OUT" "$HERE/build-config.sh"
INC="-I $OUT -I $OUT/wrkinc -I $WRK/base/ntos/config -I $WRK/base/ntos/inc -I $WRK/public/sdk/inc -I $WRK/public/sdk/inc/crt -I $WRK/public/ddk/inc -I $WRK/public/internal -I $WRK/public/internal/base/inc -I $WRK/public/halkit/inc"
for src in cm-create-value-test cm-create-shims; do
  clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
    -Wno-implicit-int -Wno-incompatible-pointer-types \
    -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
    $INC "$HERE/$src.c" -o "$OUT/$src.o"
done
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
  -Wno-implicit-int -Wno-incompatible-pointer-types \
  -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
  -DRT_CM_CREATE_REAL \
  $INC "$HERE/cm-parse-key-shims.c" -o "$OUT/cm-parse-key-shims-create.o"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions "$HERE/wrk-stubs.c" -o "$OUT/wrk-stubs.o"
HIVE="$OUT/hivebin.o $OUT/hivecell.o $OUT/hivechek.o $OUT/hivefree.o $OUT/hivehint.o $OUT/hiveinit.o $OUT/hiveload.o $OUT/hivemap.o $OUT/hivesum.o $OUT/hivesync.o"
CM="$OUT/cmparse.o $OUT/cmparse2.o $OUT/cmindex.o $OUT/cmvalue.o $OUT/cmname.o"
lld-link /map:"$OUT/cm-create-value-test.map" /subsystem:console /entry:main /out:"$OUT/cm-create-value-test.exe" \
  "$OUT/cm-create-value-test.o" "$OUT/cm-create-shims.o" \
  "$OUT/cm-parse-key-shims-create.o" "$OUT/wrk-stubs.o" \
  $CM $HIVE /libpath:/usr/x86_64-w64-mingw32/lib libkernel32.a
ls -la "$OUT/cm-create-value-test.exe"
echo "cm-create-value closure: LINKED (0 undefined)"
if [ "${1:-}" = "--no-run" ]; then exit 0; fi
HIVE_FILE="${1:-$HOME/workspace/wim-system32-full/System32/config/SYSTEM}"
WINE="${WINE:-$HOME/workspace/wine12-work/build/loader/wine}"
export WINEPREFIX="${WINEPREFIX:-$HOME/workspace/wine-verify-prefix}"
export WINEDEBUG=-all WINEDLLOVERRIDES='winedbg.exe=d;mscoree=d;mshtml=d'
WIN_HIVE="Z:$(echo "$HIVE_FILE" | sed 's|/|\\\\|g')"
timeout 60 "$WINE" "$OUT/cm-create-value-test.exe" "$WIN_HIVE"
echo "exit=$?"
