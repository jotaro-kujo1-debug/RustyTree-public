#!/bin/sh
# dwm-top glue build: synthetic harness + real NekoNT Wayland presenter.
# Donor code is compiled as-is, never edited here. UNPROVEN on bare metal:
# Mikal is the bare-metal tester. Container build only proves it compiles.
set -eu
cd "$(dirname "$0")"
NEKONT=$(cd ../../donors/code/nekont && pwd)
mkdir -p bin/gen
gcc -O2 -Wall -o bin/dwm_top dwm_top.c -lpthread
# Generated protocol headers are untracked in donor; regenerate if absent
# (fresh clone / Actions runner). Donor code itself untouched.
WP=${WAYLAND_PROTOCOLS:-/usr/share/wayland-protocols}
gen() { [ -f "$NEKONT/$1-client.h" ] || wayland-scanner client-header "$WP/$2" "bin/gen/$1-client.h"; }
gen xdg-shell stable/xdg-shell/xdg-shell.xml
gen xdg-decoration unstable/xdg-decoration/xdg-decoration-unstable-v1.xml
gen xdg-activation-v1 staging/xdg-activation/xdg-activation-v1.xml
gen relative-pointer unstable/relative-pointer/relative-pointer-unstable-v1.xml
gen pointer-constraints unstable/pointer-constraints/pointer-constraints-unstable-v1.xml
gen linux-dmabuf-v1 unstable/linux-dmabuf/linux-dmabuf-unstable-v1.xml
gen viewporter stable/viewporter/viewporter.xml
gen presentation-time stable/presentation-time/presentation-time.xml
gcc -O2 -w -Wno-incompatible-pointer-types -Ibin/gen -I"$NEKONT" -o bin/ntview-wl \
  "$NEKONT/ntview-wl.c" "$NEKONT"/*-code.c -lwayland-client -lpthread
ls -la bin/
./bin/dwm_top
