#!/bin/sh
# Own build: actual TWIN intp32 pieces pinned unmodified (fetched,
# never committed) + own thunk harness + own mingw guest DLLs.
set -eu
cd "$(dirname "$0")"
PIN=0a4a683962af577b19c70c6f1362bf7b6895d1af
D="${TWIN_DIR:-/tmp/twin-donor}"
if [ ! -f "$D/intp32/interp_main.c" ]; then
  rm -rf "$D"; git clone -q https://github.com/nepx/twin.git "$D"
  git -C "$D" checkout -q "$PIN"
fi
echo "twin_head=$(git -C "$D" rev-parse HEAD)"
OBJS=""
for f in interp_main interp_modrm interp_32_32 interp_16_32 interp_32_16 emu-utils external fp87 dis8086; do
  cc -c -w -Dsparc -fno-stack-protector -I. -I"$D/intp32" -I"$D/include" -I"$D/windows" \
     -o "/tmp/wabi-thunk-$f.o" "$D/intp32/$f.c"
  OBJS="$OBJS /tmp/wabi-thunk-$f.o"
done
cc -w -Dsparc -fno-stack-protector -I. -I"$D/intp32" -I"$D/include" -I"$D/windows" \
   -o /tmp/wabi-thunk-harness thunk_harness.c $OBJS -lm
# own genuine-shape guest DLLs, PE32+, never committed
x86_64-w64-mingw32-gcc -shared -DRT_DLL_KIND=1 -o /tmp/rt_user.dll guest_dll.c
x86_64-w64-mingw32-gcc -shared -DRT_DLL_KIND=2 -o /tmp/rt_kernel.dll guest_dll.c
x86_64-w64-mingw32-gcc -shared -DRT_DLL_KIND=3 -o /tmp/rt_gdi.dll guest_dll.c
file /tmp/rt_user.dll /tmp/rt_kernel.dll /tmp/rt_gdi.dll
/tmp/wabi-thunk-harness /tmp > /tmp/wabi-thunk.out; cat /tmp/wabi-thunk.out
# native compare: same arithmetic native x86_64
cat > /tmp/wabi-thunk-native.c <<'EOF'
#include <stdio.h>
int main(void){unsigned r=(19+23+1000)+(6*7+2000)+((52^15)+3000);
printf("native=%u\n",r);return 0;}
EOF
cc -O2 -Wall -o /tmp/wabi-thunk-native /tmp/wabi-thunk-native.c
/tmp/wabi-thunk-native > /tmp/wabi-thunk-native.out; cat /tmp/wabi-thunk-native.out
R=$(sed -n 's/^result=//p' /tmp/wabi-thunk.out)
N=$(sed -n 's/^native=//p' /tmp/wabi-thunk-native.out)
echo "compare thunk=$R native-x86_64=$N"
[ "$R" = "$N" ] && [ "$R" = 6143 ]
