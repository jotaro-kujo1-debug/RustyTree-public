#!/bin/sh
# Build rt_versionlie.dll + proof harness with MinGW. Output: ./out/
set -eu
cd "$(dirname "$0")"
mkdir -p out
CC=${CC:-x86_64-w64-mingw32-gcc}
"$CC" -O2 -shared -o out/rt_versionlie.dll rt_versionlie.c
"$CC" -O2 -o out/test_versionlie.exe test_versionlie.c
echo "built out/rt_versionlie.dll out/test_versionlie.exe"
