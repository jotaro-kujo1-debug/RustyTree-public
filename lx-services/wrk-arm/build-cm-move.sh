#!/bin/bash
# Link WRK cm move/compress closure: real CmMoveKey +
# CmCompressKey (cmapi.o, already linked by the
# value/query lanes, never exercised) on the proven
# setinfo closure link set, own NtCompactKeys/
# NtCompressKey-shaped wrappers + own cmsubs.c helpers
# (CmpRebuildKcbCache/CmpCleanUpKCBCacheTable/
# CmpSearchKeyControlBlockTree, RT_CM_MOVE_REAL) in
# cm-move-shims.c. Relevance, plain words: registry
# truth is core to one root/session/shell/profile --
# UE-V profile hive and fence profile need real NT
# registry semantics answered by our arm, not stubs;
# move/compress are remaining cm verbs. Donor
# local/read-only, never committed. SYSTEM and DEFAULT
# hives are COPIED into OUT and only copies written
# (create phase compacts/moves keys in SYSTEM copy,
# bloats+deletes+compresses mounted DEFAULT copy,
# negatives, flush/unload; verify phase reopens +
# remounts in a fresh process); source hives never
# modified. Membrane only: container Wine proof is not
# PC proof, not NK guest proof, driver not ready,
# RustyTree not fully built.
# Run: build-cm-move.sh [system-hive] [user-hive]
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
WRK="${WRK:-$HOME/workspace/donors/wrk/WRK-v1.2}"
OUT="${OUT:-$HOME/workspace/.wrk-obj-move}"; mkdir -p "$OUT" "$OUT/wrkinc" "$OUT/verifier"
touch "$OUT/verifier/vfzwapi.h" "$OUT/verifier/vftriage.h"
cat > "$OUT/wrkinc/ntos.h" <<'EOF'
#include_next "ntos.h"
void rt_ke_query_system_time(void*);
#undef KeQuerySystemTime
#define KeQuerySystemTime(CurrentCount) rt_ke_query_system_time(CurrentCount)
EOF
OUT="$OUT" "$HERE/build-config.sh"
INC="-I $OUT -I $OUT/wrkinc -I $WRK/base/ntos/config -I $WRK/base/ntos/inc -I $WRK/public/sdk/inc -I $WRK/public/sdk/inc/crt -I $WRK/public/ddk/inc -I $WRK/public/internal -I $WRK/public/internal/base/inc -I $WRK/public/halkit/inc"
for src in cm-move-test cm-move-shims cm-setinfo-shims cm-merged-shims cm-savres-shims cm-load-shims cm-security-shims cm-notify-shims cm-rename-shims cm-callback-shims cm-value-shims cm-query-flush-shims; do
  clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
    -Wno-implicit-int -Wno-incompatible-pointer-types \
    -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
    -DRT_CM_SECURITY_REAL -DRT_CM_LOAD_REAL -DRT_CM_SAVRES_REAL \
    $INC "$HERE/$src.c" -o "$OUT/$src.o"
done
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
  -Wno-implicit-int -Wno-incompatible-pointer-types \
  -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
  -DRT_CM_MOVE_REAL -DRT_CM_VALUE_REAL -DRT_CM_RENAME_REAL -DRT_CM_NOTIFY_REAL -DRT_CM_SECURITY_REAL -DRT_CM_LOAD_REAL -DRT_CM_SAVRES_REAL \
  $INC "$HERE/cm-enum-delete-shims.c" -o "$OUT/cm-enum-delete-shims-value.o"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
  -Wno-implicit-int -Wno-incompatible-pointer-types \
  -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
  -DRT_CM_CREATE_REAL -DRT_CM_CALLBACK_REAL -DRT_CM_SECURITY_REAL -DRT_CM_LOAD_REAL \
  $INC "$HERE/cm-parse-key-shims.c" -o "$OUT/cm-parse-key-shims-callback.o"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
  -Wno-implicit-int -Wno-incompatible-pointer-types \
  -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
  -DRT_CM_FREEKEY_REAL -DRT_CM_NOTIFY_REAL -DRT_CM_SECURITY_REAL -DRT_CM_LOAD_REAL \
  $INC "$HERE/cm-create-shims.c" -o "$OUT/cm-create-shims-freekey.o"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -DRT_CM_MOVE_REAL -DRT_CM_SECURITY_REAL -DRT_CM_LOAD_REAL "$HERE/wrk-stubs.c" -o "$OUT/wrk-stubs.o"
HIVE="$OUT/hivebin.o $OUT/hivecell.o $OUT/hivechek.o $OUT/hivefree.o $OUT/hivehint.o $OUT/hiveinit.o $OUT/hiveload.o $OUT/hivemap.o $OUT/hivesum.o $OUT/hivesync.o"
CM="$OUT/cmsavres.o $OUT/cmtrecpy.o $OUT/cmse.o $OUT/cmsecache.o $OUT/cmnotify.o $OUT/cmhook.o $OUT/cmparse.o $OUT/cmparse2.o $OUT/cmindex.o $OUT/cmvalue.o $OUT/cmname.o $OUT/cmapi.o $OUT/cmapi2.o $OUT/cmtredel.o $OUT/cmsubs2.o"
lld-link /map:"$OUT/cm-move-test.map" /subsystem:console /entry:main /out:"$OUT/cm-move-test.exe" \
  "$OUT/cm-move-test.o" "$OUT/cm-move-shims.o" "$OUT/cm-merged-shims.o" "$OUT/cm-savres-shims.o" "$OUT/cm-load-shims.o" "$OUT/cm-security-shims.o" "$OUT/cm-notify-shims.o" "$OUT/cm-rename-shims.o" "$OUT/cm-callback-shims.o" "$OUT/cm-value-shims.o" \
  "$OUT/cm-query-flush-shims.o" \
  "$OUT/cm-enum-delete-shims-value.o" \
  "$OUT/cm-create-shims-freekey.o" \
  "$OUT/cm-parse-key-shims-callback.o" "$OUT/wrk-stubs.o" \
  $CM $HIVE /libpath:${MINGW_LIB:-/usr/x86_64-w64-mingw32/lib} libkernel32.a
ls -la "$OUT/cm-move-test.exe"
echo "cm-move closure: LINKED (0 undefined)"
if [ "${1:-}" = "--no-run" ]; then exit 0; fi
SYSTEM_FILE="${1:-$HOME/workspace/wim-system32-full/System32/config/SYSTEM}"
USER_FILE="${2:-$HOME/workspace/wim-system32-full/System32/config/DEFAULT}"
WINE="${WINE:-$HOME/workspace/wine12-work/build/loader/wine}"
export WINEPREFIX="${WINEPREFIX:-$HOME/workspace/wine-verify-prefix}"
export WINEDEBUG=-all WINEDLLOVERRIDES='winedbg.exe=d;mscoree=d;mshtml=d'
SYS_COPY="$OUT/rt-move-system.hive"
USER_COPY="$OUT/rt-move-user.hive"
cp "$SYSTEM_FILE" "$SYS_COPY"; chmod u+w "$SYS_COPY"
cp "$USER_FILE" "$USER_COPY"; chmod u+w "$USER_COPY"
winpath() { echo "Z:$(echo "$1" | sed 's|/|\\\\|g')"; }
echo "--- create phase (compact/move + compress exact, negatives) ---"
timeout 60 "$WINE" "$OUT/cm-move-test.exe" "$(winpath "$SYS_COPY")" "$(winpath "$USER_COPY")" create
echo "create exit=$?"
echo "--- verify phase (fresh process, reopen flushed copy) ---"
timeout 60 "$WINE" "$OUT/cm-move-test.exe" "$(winpath "$SYS_COPY")" "$(winpath "$USER_COPY")" verify
echo "verify exit=$?"
