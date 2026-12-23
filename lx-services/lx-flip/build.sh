#!/bin/sh
# lx-flip membrane build: Linux test run + mingw driver cross-compile.
# Driver is compile-only here; never loaded. PC proof = Mikal go-ahead.
set -eu
cd "$(dirname "$0")"
CC=${CC:-gcc}
MINGW=${MINGW:-x86_64-w64-mingw32-gcc}
"$CC" -std=c11 -Wall -Wextra -Werror -O2 -pthread \
    -o /tmp/test_lxflip test_lxflip.c rt_lxflip.c rt_lxring.c
/tmp/test_lxflip
if command -v "$MINGW" >/dev/null 2>&1; then
    "$MINGW" -std=c11 -Wall -Wextra -O2 -I/usr/share/mingw-w64/include/ddk \
        -c rt_lxcore_drv.c -o /tmp/rt_lxcore_drv.o
    "$MINGW" -std=c11 -Wall -Wextra -O2 -DRT_LXFLIP_KERNEL \
        -c rt_lxflip.c -o /tmp/rt_lxflip_mingw.o
    "$MINGW" -std=c11 -Wall -Wextra -O2 -DRT_LXFLIP_KERNEL \
        -c rt_lxring.c -o /tmp/rt_lxring_mingw.o
    echo "mingw driver skeleton compile ok (object only, not linked/loaded)"
else
    echo "SKIP mingw driver compile: toolchain absent"
fi
