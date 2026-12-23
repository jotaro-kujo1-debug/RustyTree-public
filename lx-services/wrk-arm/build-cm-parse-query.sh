#!/bin/bash
# Link WRK cm parse/query arm: cmindex.o+cmvalue.o+cmname.o on hive*.o,
# own stubs only. Donor local/read-only, never committed. Membrane.
# Also probes full CmpParseKey (cmparse.o) closure WITHOUT the
# cm-parse-key shims: expected to fail. Full closure with shims
# is build-cm-parse-key.sh (linked, Wine PASS).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
WRK="${WRK:-$HOME/workspace/donors/wrk/WRK-v1.2}"
OUT="${OUT:-$HOME/workspace/.wrk-obj}"; mkdir -p "$OUT" "$OUT/wrkinc" "$OUT/verifier"
touch "$OUT/verifier/vfzwapi.h" "$OUT/verifier/vftriage.h"
"$HERE/build-config.sh"
INC="-I $OUT -I $OUT/wrkinc -I $WRK/base/ntos/config -I $WRK/base/ntos/inc -I $WRK/public/sdk/inc -I $WRK/public/sdk/inc/crt -I $WRK/public/ddk/inc -I $WRK/public/internal -I $WRK/public/internal/base/inc -I $WRK/public/halkit/inc"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
  -Wno-implicit-int -Wno-incompatible-pointer-types \
  -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
  $INC "$HERE/cm-parse-query-test.c" -o "$OUT/cm-parse-query-test.o"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions "$HERE/wrk-stubs.c" -o "$OUT/wrk-stubs.o"
HIVE="$OUT/hivebin.o $OUT/hivecell.o $OUT/hivechek.o $OUT/hivefree.o $OUT/hivehint.o $OUT/hiveinit.o $OUT/hiveload.o $OUT/hivemap.o $OUT/hivesum.o $OUT/hivesync.o"
CM="$OUT/cmindex.o $OUT/cmvalue.o $OUT/cmname.o"
lld-link /subsystem:console /entry:main /out:"$OUT/cm-parse-query-test.exe" \
  "$OUT/cm-parse-query-test.o" "$OUT/wrk-stubs.o" $CM $HIVE \
  /libpath:/usr/x86_64-w64-mingw32/lib libkernel32.a
ls -la "$OUT/cm-parse-query-test.exe"
echo "--- probe: full CmpParseKey (cmparse.o) closure, expected fail ---"
if lld-link /subsystem:console /entry:main /out:"$OUT/cmparse-probe.exe" \
    "$OUT/cm-parse-query-test.o" "$OUT/wrk-stubs.o" $CM "$OUT/cmparse.o" $HIVE \
    /libpath:/usr/x86_64-w64-mingw32/lib libkernel32.a 2>"$OUT/cmparse-probe.err"; then
  echo "cmparse probe: LINKED (unexpected)"
else
  echo "cmparse probe: link failed, undefined symbols:"
  grep -o 'undefined symbol: [^ ]*' "$OUT/cmparse-probe.err" | sort -u | tee "$OUT/cmparse-undefined.txt" | wc -l
  cat "$OUT/cmparse-undefined.txt"
fi
