#!/bin/sh
# lx-flip membrane build: Linux test runs + mingw driver/agent
# cross-compile. Driver object-only, agent exe to /tmp only;
# neither loaded/run in a guest, binaries never committed.
# PC proof = Mikal go-ahead.
set -eu
cd "$(dirname "$0")"
CC=${CC:-gcc}
MINGW=${MINGW:-x86_64-w64-mingw32-gcc}
"$CC" -std=c11 -Wall -Wextra -Werror -O2 -pthread \
    -o /tmp/test_lxflip test_lxflip.c rt_lxflip.c rt_lxring.c
/tmp/test_lxflip
"$CC" -std=c11 -Wall -Wextra -Werror -O2 \
    -o /tmp/test_lxagent test_lxagent.c rt_lxagent.c rt_lxflip.c
/tmp/test_lxagent
"$CC" -std=c11 -Wall -Wextra -Werror -O2 \
    -o /tmp/test_lxbar test_lxbar.c rt_lxbar.c rt_lxflip.c rt_lxring.c
/tmp/test_lxbar
python3 check_inf.py
if command -v "$MINGW" >/dev/null 2>&1; then
    "$MINGW" -std=c11 -Wall -Wextra -Werror -O2 -I/usr/share/mingw-w64/include/ddk \
        -c rt_lxcore_drv.c -o /tmp/rt_lxcore_drv.o
    "$MINGW" -std=c11 -Wall -Wextra -O2 -DRT_LXFLIP_KERNEL \
        -c rt_lxflip.c -o /tmp/rt_lxflip_mingw.o
    "$MINGW" -std=c11 -Wall -Wextra -O2 -DRT_LXFLIP_KERNEL \
        -c rt_lxring.c -o /tmp/rt_lxring_mingw.o
    "$MINGW" -std=c11 -Wall -Wextra -Werror -O2 -DRT_LXFLIP_KERNEL \
        -c rt_lxbar.c -o /tmp/rt_lxbar_mingw.o
    echo "mingw driver skeleton compile ok (object only, not linked/loaded)"
    "$MINGW" -std=c11 -Wall -Wextra -Werror -O2 \
        -o /tmp/rt_lxagent.exe rt_lxagent.c rt_lxflip.c
    echo "mingw guest agent exe compile ok (/tmp only, not run/committed)"
else
    echo "SKIP mingw driver/agent compile: toolchain absent"
fi
