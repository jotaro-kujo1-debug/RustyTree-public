#!/bin/sh
# Build rt_launch.exe + proof target with MinGW. Output: ./out/
# Also builds rt_versionlie.dll beside rt_launch (its default
# lookup) from ../version-lie source. Binaries gitignored.
set -eu
cd "$(dirname "$0")"
mkdir -p out
CC=${CC:-x86_64-w64-mingw32-gcc}
"$CC" -O2 -Wall -o out/rt_launch.exe rt_launch.c
"$CC" -O2 -Wall -o out/test_target.exe test_target.c
"$CC" -O2 -Wall -o out/test_spawn_parent.exe test_spawn_parent.c
"$CC" -O2 -shared -o out/rt_versionlie.dll ../version-lie/rt_versionlie.c
echo "built out/rt_launch.exe out/test_target.exe out/rt_versionlie.dll"
