#!/bin/sh
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
WORK="${SHELL_MERGE_WORK:-$HOME/workspace/.shell-merge}"
mkdir -p "$WORK"
CARGO_TARGET_DIR="$WORK/target" cargo run --quiet --release
