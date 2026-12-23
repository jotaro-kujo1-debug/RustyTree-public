#!/bin/sh
# lx-flip membrane build: Linux test runs + mingw driver/agent/
# probe cross-compile. Driver links to /tmp/rt_lxcore.sys, agent
# and probe exes to /tmp only; none loaded/run in a guest,
# binaries never committed. PC proof = Mikal go-ahead.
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
"$CC" -std=c11 -Wall -Wextra -Werror -O2 \
    -o /tmp/test_lxprobe test_lxprobe.c rt_lxprobe.c rt_lxflip.c
/tmp/test_lxprobe
python3 check_inf.py
python3 check_ps1.py
if command -v "$MINGW" >/dev/null 2>&1; then
    "$MINGW" -std=c11 -Wall -Wextra -Werror -O2 -I/usr/share/mingw-w64/include/ddk \
        -c rt_lxcore_drv.c -o /tmp/rt_lxcore_drv.o
    "$MINGW" -std=c11 -Wall -Wextra -O2 -DRT_LXFLIP_KERNEL \
        -c rt_lxflip.c -o /tmp/rt_lxflip_mingw.o
    "$MINGW" -std=c11 -Wall -Wextra -O2 -DRT_LXFLIP_KERNEL \
        -c rt_lxring.c -o /tmp/rt_lxring_mingw.o
    "$MINGW" -std=c11 -Wall -Wextra -Werror -O2 -DRT_LXFLIP_KERNEL \
        -c rt_lxbar.c -o /tmp/rt_lxbar_mingw.o
    echo "mingw driver object compile ok"
    # Link rt_lxcore.sys: native subsystem, DriverEntry entry, no
    # CRT, kernel imports only (ntoskrnl/hal import libs from mingw;
    # ___chkstk_ms static from libgcc). /tmp only, never committed,
    # never loaded; catalog/signing/PnP are later gate steps.
    "$MINGW" -nostdlib -shared -o /tmp/rt_lxcore.sys \
        /tmp/rt_lxcore_drv.o /tmp/rt_lxflip_mingw.o \
        /tmp/rt_lxring_mingw.o /tmp/rt_lxbar_mingw.o \
        -Wl,--subsystem,native -Wl,--entry,DriverEntry \
        -Wl,--exclude-all-symbols -Wl,--enable-reloc-section \
        -Wl,--dynamicbase -Wl,--nxcompat -Wl,--high-entropy-va \
        -Wl,--major-os-version,6 -Wl,--minor-os-version,1 \
        -Wl,--major-subsystem-version,6 -Wl,--minor-subsystem-version,1 \
        -lntoskrnl -lhal -lgcc
    python3 check_sys.py /tmp/rt_lxcore.sys
    echo "mingw rt_lxcore.sys link ok (/tmp only, unsigned, not loaded)"
    # Guest probe exe for gate step (4): opens \\.\lxcore, issues
    # query-instance/dispatch IOCTLs, exact RT_LXPROBE_* lines and
    # exit codes. Compiled before staging so stage_pkg can package
    # it. /tmp only, never run in a guest, never committed.
    "$MINGW" -std=c11 -Wall -Wextra -Werror -O2 \
        -o /tmp/rt_lxprobe.exe rt_lxprobe.c rt_lxflip.c
    echo "mingw guest probe exe compile ok (/tmp only, not run/committed)"
    # Guest agent exe for gate step (4): mailbox register/
    # get-pending/complete/unregister speaker, bounded
    # --max-requests/--max-idle-polls, exact exit line/codes.
    # Compiled before staging so stage_pkg can package it.
    # /tmp only, never run in a guest, never committed.
    "$MINGW" -std=c11 -Wall -Wextra -Werror -O2 \
        -o /tmp/rt_lxagent.exe rt_lxagent.c rt_lxflip.c
    echo "mingw guest agent exe compile ok (/tmp only, not run/committed)"
    # Test-signed catalog over INF+SYS (gate step 2): own-code
    # MakeCat equivalent + ephemeral test cert + osslsigncode
    # signing, all /tmp only, never committed, driver never
    # loaded. TESTSIGNING guest + PnP start are later steps.
    if command -v osslsigncode >/dev/null 2>&1 \
        && command -v openssl >/dev/null 2>&1 \
        && python3 -c 'import cryptography' >/dev/null 2>&1; then
        python3 make_cat.py
        python3 check_cat.py
        osslsigncode verify -CAfile /tmp/rt_testsign.crt \
            -in /tmp/rt_lxcore.cat >/tmp/rt_cat_verify.txt 2>&1
        osslsigncode verify -CAfile /tmp/rt_testsign.crt \
            -catalog /tmp/rt_lxcore.cat -in /tmp/rt_lxcore.sys \
            >/tmp/rt_cat_member.txt 2>&1
        grep -q "File is signed in catalog" /tmp/rt_cat_member.txt
        echo "test-signed catalog ok (/tmp only, osslsigncode catalog verify ok, not loaded)"
        # Staged driver package for gate step (3): /tmp staging
        # dir (INF/SYS/CAT/public CER/install+verify+rollback
        # ps1/MANIFEST sha256), checked fail-closed. Guest
        # install NOT run; driver NOT ready to test yet.
        python3 stage_pkg.py
        python3 check_pkg.py
        echo "staged rt_lxcore package ok (/tmp/rt_lxcore-pkg, guest install not run, not loaded)"
    else
        echo "SKIP catalog generation: osslsigncode/openssl/cryptography absent"
    fi
else
    echo "SKIP mingw driver/agent compile: toolchain absent"
fi
