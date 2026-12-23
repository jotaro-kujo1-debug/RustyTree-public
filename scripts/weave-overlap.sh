#!/bin/bash
# Weave side-by-side overlap: no restart pivot.
# Ataraxy-Labs/weave v0.7.1 MIT OR Apache-2.0, tool only.
# Usage: weave-overlap.sh [weave-bin-dir]
set -uo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
BIN=${1:-$HOME/workspace/.cache-weave/weave/target/debug}
[ -x "$BIN/weave" ] || BIN=$HOME/workspace/.cache-weave/weave/target/release
export PATH="$BIN:$HOME/.cargo/bin:$PATH"
command -v weave >/dev/null || { echo "FAIL weave not built: $BIN"; exit 1; }
weave --version || weave --help | head -5
cd "$REPO"
# Local setup only: merge driver for this repo, no global change.
weave setup --local 2>&1 | tail -5 || weave setup 2>&1 | tail -5
git config --get merge.weave.driver || true
grep -n weave .gitattributes 2>/dev/null | head -5 || true
# Entity overlap inventory (side-by-side, donors current route)
python3 - <<'PY'
import os,re
roots={'nekont':'donors/code/nekont','nk':'donors/code/jgarzik-nk','shell':'scripts'}
sets={}
for name,root in roots.items():
    files=0; funcs=set()
    for dp,dn,fn in os.walk(root):
        dn[:]=[d for d in dn if d not in ('.git','target')]
        for f in fn:
            if f.rsplit('.',1)[-1] in ('c','h','rs','inc'):
                files+=1
                t=open(os.path.join(dp,f),errors='ignore').read()
                funcs|=set(re.findall(r'\b(Nt[A-Z]\w+|Rtl\w+|Ke\w+|Ex\w+|Ob\w+|Ps\w+|Io\w+|Mm\w+|Se\w+|Cm\w+)\s*\(',t))
    sets[name]=funcs; print(f"{name} files={files} nt-symbols={len(funcs)}")
print(f"overlap nekont-nk={len(sets['nekont']&sets['nk'])} nekont-shell={len(sets['nekont']&sets['shell'])} nk-shell={len(sets['nk']&sets['shell'])}")
PY
echo "WEAVE-OVERLAP: inventory done, weave only proven overlap, acceptance gate decides"
# Entity-merge proof (direct driver; hatch-git strips merge.weave
# config, so git merge alone falls back to line conflict here).
if [ "${1:-}" = proof ] || [ "${WEAVE_PROOF:-0}" = 1 ]; then
  d=$(mktemp -d); printf 'fn base() {}\n' >$d/base.rs
  printf 'fn base() {}\nfn nekont_side() {}\n' >$d/merged.rs
  printf 'fn base() {}\nfn nk_side() {}\n' >$d/theirs.rs
  weave-driver $d/base.rs $d/merged.rs $d/theirs.rs 7 lib.rs
  grep -q nekont_side $d/merged.rs && grep -q nk_side $d/merged.rs \
    && echo "WEAVE-PROOF: PASS both entities woven" || { echo "WEAVE-PROOF: FAIL"; exit 1; }
fi
