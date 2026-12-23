#!/usr/bin/env bash
# Full bench run. Usage: bash lx-services/bench/run.sh [n]
set -eu
cd "$(dirname "$0")"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
exec "$CARGO" run --offline --release --quiet -- "${1:-20000}"
