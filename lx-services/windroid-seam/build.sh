#!/bin/sh
# Build + run the x86_64 inverted-seccomp seam membrane test.
set -eu
cd "$(dirname "$0")"
OUT="${TMPDIR:-/tmp}/test_wdtrap"
cc -O2 -Wall -Wextra -Werror -o "$OUT" rt_wdtrap.c test_wdtrap.c
"$OUT"
