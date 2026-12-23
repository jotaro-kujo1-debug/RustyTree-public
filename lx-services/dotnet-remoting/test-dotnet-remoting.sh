#!/usr/bin/env bash
# Container membrane test: host proxy -> fake guest over Unix socket.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
cargo test -- --nocapture
