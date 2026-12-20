#!/bin/bash
# Source download: full repo snapshot (no Microsoft binaries) + shell
# install/run scripts. Build happens on user machine via rustytree-shell.sh.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd); cd "$ROOT"
VER=${1:-$(date +%Y%m%d)}; NAME="rustytree-shell-$VER"; OUT="dist/$NAME"
rm -rf "$OUT" "dist/$NAME.tar.gz"; mkdir -p "$OUT"
git archive HEAD | tar -x -C "$OUT"
cp README.md "$OUT/README.md"
cp scripts/rustytree-shell.sh scripts/package-shell.sh "$OUT/scripts/"
chmod +x "$OUT/scripts/rustytree-shell.sh" "$OUT/scripts/package-shell.sh"
tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
sha256sum "dist/$NAME.tar.gz" | tee "dist/$NAME.tar.gz.sha256"
ls -lh "dist/$NAME.tar.gz"*
