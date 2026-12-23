#!/bin/sh
set -eu
PIN=0a4a683962af577b19c70c6f1362bf7b6895d1af
D="${TWIN_DIR:-/tmp/twin-donor}"
if [ ! -f "$D/intp32/interp_main.c" ]; then
  rm -rf "$D"; git clone -q https://github.com/nepx/twin.git "$D"
  git -C "$D" checkout -q "$PIN"
fi
echo "twin_head=$(git -C "$D" rev-parse HEAD 2>/dev/null || echo pinned-tree)"
# Parts only: TWIN intp32 interpreter pieces, upstream unmodified.
# -Dsparc selects upstream SPARC target layout (C flag macros, no
# i386 asm) so pieces build/run on x86_64 host; sequence is imm8-only
# so 64-bit DWORD fetch width cannot pollute registers. Own shim
# platform.h supplies generated header container lacks.
OBJS=""
for f in interp_main interp_modrm interp_32_32 interp_16_32 interp_32_16 emu-utils external fp87 dis8086; do
  cc -c -w -Dsparc -fno-stack-protector -I.      -I"$D/intp32" -I"$D/include" -I"$D/windows"      -o "/tmp/wabi-twin-$f.o" "$D/intp32/$f.c"
  OBJS="$OBJS /tmp/wabi-twin-$f.o"
done
cc -w -Dsparc -fno-stack-protector -I.    -I"$D/intp32" -I"$D/include" -I"$D/windows"    -o /tmp/wabi-twin-harness harness.c $OBJS -lm
/tmp/wabi-twin-harness > /tmp/wabi-twin.out; cat /tmp/wabi-twin.out
cc -O2 -Wall -o /tmp/wabi-twin-native native_check.c
/tmp/wabi-twin-native > /tmp/wabi-twin-native.out; cat /tmp/wabi-twin-native.out
R=$(sed -n 's/^result=//p' /tmp/wabi-twin.out)
N=$(sed -n 's/^native=//p' /tmp/wabi-twin-native.out)
echo "compare interp=$R native-x86_64=$N"
[ "$R" = "$N" ] && [ "$R" = 126 ]
