#!/bin/sh
# rt-resource-stub membrane: donor-shape PE resources transplanted into a
# waiting stub (BRU/ResHacker pattern, own code) + three-way symbiosis
# router: stub-local resources / Linux callback answers / headless-kernel
# role (stand-in) registry-object-security-win32k truth. Artifacts and
# kernel-role state in work dir only, never committed.
set -eu
cd "$(dirname "$0")"
WORK="${RT_RESOURCE_STUB_WORK:-$HOME/workspace/.rt-resource-stub}"
mkdir -p "$WORK"
export RT_RESOURCE_STUB_WORK="$WORK"
CC=x86_64-w64-mingw32-gcc
WINDRES=x86_64-w64-mingw32-windres
python3 make_icon.py "$WORK/icon.ico"
"$WINDRES" -I "$WORK" -I . donor.rc -O coff -o "$WORK/donor_res.o"
"$CC" -O2 -o "$WORK/donor.exe" donor.c "$WORK/donor_res.o"
"$CC" -O2 -Wall -Wextra -o "$WORK/stub_bare.exe" stub.c -lws2_32
python3 transplant.py transplant "$WORK/donor.exe" "$WORK/stub_bare.exe" "$WORK/stub.exe"
python3 client.py "$WORK/donor.exe" "$WORK/stub.exe" 27441 27442
