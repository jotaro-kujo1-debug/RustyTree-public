#!/bin/bash
# Link WRK hive*.o set + own stubs, HvLoadHive real hive, query root.
# Donor local/read-only, never committed. Membrane proof.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
WRK="${WRK:-$HOME/workspace/donors/wrk/WRK-v1.2}"
OUT="${OUT:-$HOME/workspace/.wrk-obj}"; mkdir -p "$OUT" "$OUT/wrkinc" "$OUT/verifier"
touch "$OUT/verifier/vfzwapi.h" "$OUT/verifier/vftriage.h"
"$HERE/build-config.sh"
INC="-I $OUT -I $OUT -I $OUT/wrkinc -I $WRK/base/ntos/config -I $WRK/base/ntos/inc -I $WRK/public/sdk/inc -I $WRK/public/sdk/inc/crt -I $WRK/public/ddk/inc -I $WRK/public/internal -I $WRK/public/internal/base/inc -I $WRK/public/halkit/inc"
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions -fms-compatibility \
  -Wno-implicit-int -Wno-incompatible-pointer-types \
  -include "$HERE/wrk-shim-clang.h" -D_M_AMD64 -D_AMD64_ -DWIN64 -D_WIN64 \
  $INC "$HERE/hive-load-test.c" -o "$OUT/hive-load-test.o"
# link hive set only; unresolved externals get own stubs in harness
clang --target=x86_64-pc-windows-msvc -c -w -fms-extensions "$HERE/wrk-stubs.c" -o "$OUT/wrk-stubs.o"
lld-link /subsystem:console /entry:main /out:"$OUT/hive-load-test.exe" \
  "$OUT/hive-load-test.o" "$OUT/wrk-stubs.o" "$OUT"/hivebin.o "$OUT"/hivecell.o \
  "$OUT"/hivechek.o "$OUT"/hivefree.o "$OUT"/hivehint.o "$OUT"/hiveinit.o \
  "$OUT"/hiveload.o "$OUT"/hivemap.o "$OUT"/hivesum.o "$OUT"/hivesync.o \
  /libpath:/usr/x86_64-w64-mingw32/lib libkernel32.a
ls -la "$OUT/hive-load-test.exe"
