#!/bin/bash
# Link full WRK CmpParseKey closure: cmparse.o + cmindex.o +
# cmvalue.o + cmname.o on hive*.o, own KCB-cache/Ob/Se shims
# (cm-parse-key-shims.c) + wrk-stubs.c. Donor local/read-only,
# never committed. Membrane only: container Wine proof is not
# PC proof, not NK guest proof.
# Run: build-cm-parse-key.sh [hive]  (default: wim SYSTEM fixture)
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
WRK="${WRK:-$HOME/workspace/donors/wrk/WRK-v1.2}"
OUT="${OUT:-$HOME/workspace/.wrk-obj}"; mkdir -p "$OUT" "$OUT/wrkinc" "$OUT/verifier"
touch "$OUT/verifier/vfzwapi.h" "$OUT/verifier/vftriage.h"
"$HERE/build-config.sh"
INC="-I $OUT -I $OUT/wrkinc -I $WRK/base/ntos/config -I $WRK/base/ntos/inc -I $WRK/public/sdk/inc -I $WRK/public/sdk/inc/crt -I $WRK/public/ddk/inc -I $WRK/public/internal -I $WRK/public/internal/base/inc -I $WRK/public/halkit/inc"
for src in cm-parse-key-test cm-parse-key-shims; do
  clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
    -Wno-implicit-int -Wno-incompatible-pointer-types \
    -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
    $INC "$HERE/$src.c" -o "$OUT/$src.o"
done
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions "$HERE/wrk-stubs.c" -o "$OUT/wrk-stubs.o"
HIVE="$OUT/hivebin.o $OUT/hivecell.o $OUT/hivechek.o $OUT/hivefree.o $OUT/hivehint.o $OUT/hiveinit.o $OUT/hiveload.o $OUT/hivemap.o $OUT/hivesum.o $OUT/hivesync.o"
CM="$OUT/cmparse.o $OUT/cmindex.o $OUT/cmvalue.o $OUT/cmname.o"
lld-link /subsystem:console /entry:main /out:"$OUT/cm-parse-key-test.exe" \
  "$OUT/cm-parse-key-test.o" "$OUT/cm-parse-key-shims.o" "$OUT/wrk-stubs.o" \
  $CM $HIVE /libpath:/usr/x86_64-w64-mingw32/lib libkernel32.a
ls -la "$OUT/cm-parse-key-test.exe"
echo "cm-parse-key closure: LINKED (0 undefined)"
if [ "${1:-}" = "--no-run" ]; then exit 0; fi
HIVE_FILE="${1:-$HOME/workspace/wim-system32-full/System32/config/SYSTEM}"
WINE="${WINE:-$HOME/workspace/wine12-work/build/loader/wine}"
export WINEPREFIX="${WINEPREFIX:-$HOME/workspace/wine-verify-prefix}"
export WINEDEBUG=-all WINEDLLOVERRIDES='winedbg.exe=d;mscoree=d;mshtml=d'
WIN_HIVE="Z:$(echo "$HIVE_FILE" | sed 's|/|\\|g')"
timeout 60 "$WINE" "$OUT/cm-parse-key-test.exe" "$WIN_HIVE"
echo "exit=$?"
