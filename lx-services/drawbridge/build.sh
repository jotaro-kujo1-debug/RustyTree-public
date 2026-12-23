#!/bin/sh
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
WORK="${DRAWBRIDGE_WORK:-$HOME/workspace/.drawbridge}"
mkdir -p "$WORK"
CARGO_TARGET_DIR="$WORK/target" cargo run --quiet --release
