#!/bin/sh
# Cargo target runner, cargo-unkernel pattern adapted: cargo test
# --target x86_64-pc-windows-gnu executes the test binary inside the
# other environment (Wine 12 translator prefix) instead of host.
# Same tests, target env vs host env; no bespoke tester.
# Env: RT_WINE (wine binary), RT_WINEPREFIX (translator prefix).
# Prefix needs builtin mpr/bcryptprimitives/userenv/ws2_32/conhost
# (partial Wine build) + mingw libwinpthread-1.dll in system32.
set -eu
WINE=${RT_WINE:-$HOME/workspace/wine12-work/build-rc2/loader/wine}
PREFIX=${RT_WINEPREFIX:-$HOME/workspace/wine12-work/prefix-rc2}
[ -x "$WINE" ] || WINE=wine
export WINEPREFIX="$PREFIX" WINEDEBUG=${WINEDEBUG:--all}
exec "$WINE" "$@"
