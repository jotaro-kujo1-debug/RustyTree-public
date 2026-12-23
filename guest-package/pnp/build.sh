#!/usr/bin/env bash
# Build RustyTreeLXPnP.sys with mingw-w64. Compile check only:
# never loaded here, no guest claim. Output beside this script.
set -eu
cd "$(dirname "$0")"
x86_64-w64-mingw32-gcc -O2 -Wall -Wextra \
  -I/usr/x86_64-w64-mingw32/include/ddk \
  -nostdlib -fno-stack-protector -shared \
  -Wl,--subsystem,native -Wl,--entry,DriverEntry \
  -o RustyTreeLXPnP.sys rtpnp.c -lntoskrnl
echo "built RustyTreeLXPnP.sys $(stat -c%s RustyTreeLXPnP.sys) bytes (not loaded)"
