#!/bin/sh
# rt-publish membrane: RAS-pattern publishing catalog, host resolve +
# guest-agent validation + exact launch plan. Own code, no deps.
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
WORK="${RT_PUBLISH_WORK:-$HOME/workspace/.rt-publish}"
mkdir -p "$WORK"
CARGO_TARGET_DIR="$WORK/target" cargo run --quiet --release
