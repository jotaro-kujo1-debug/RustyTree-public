#!/bin/sh
# dwm-top glue build: synthetic harness + real NekoNT Wayland presenter.
# Donor code is compiled as-is, never edited here. UNPROVEN on bare metal:
# Mikal is the bare-metal tester. Container build only proves it compiles.
set -eu
cd "$(dirname "$0")"
NEKONT=$(cd ../../donors/code/nekont && pwd)
mkdir -p bin
gcc -O2 -Wall -o bin/dwm_top dwm_top.c -lpthread
gcc -O2 -w -Wno-incompatible-pointer-types -o bin/ntview-wl \
  "$NEKONT/ntview-wl.c" "$NEKONT"/*-code.c -lwayland-client -lpthread
ls -la bin/
./bin/dwm_top
