#!/bin/sh
# rt-slice membrane: slice a real own-code PE into fragments, headless
# guest-role process serves them over loopback, host-role client
# demand-fetches touched fragments only. Artifacts in work dir, never repo.
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
WORK="${RT_SLICE_WORK:-$HOME/workspace/.rt-slice}"
mkdir -p "$WORK/cache"
rm -f "$WORK/cache"/frag_*.bin "$WORK/cache/guest.port"

echo "== build real PE (own code) =="
x86_64-w64-mingw32-gcc -O2 -s -Wall -Werror -o "$WORK/slice_app.exe" slice_app.c
file "$WORK/slice_app.exe" | grep -q "PE32+" || { echo "slice_app not PE32+ FAIL"; exit 1; }
echo "slice_app.exe PE32+ bytes=$(stat -c%s "$WORK/slice_app.exe")"

echo "== slice + serve + demand-fetch =="
CARGO_TARGET_DIR="$WORK/target" cargo run --quiet --release -- "$WORK/slice_app.exe" "$WORK/cache"
