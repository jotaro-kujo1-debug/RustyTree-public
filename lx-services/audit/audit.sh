#!/bin/bash
# Whole-stack audit, read-only. Run from repo root: bash lx-services/audit/audit.sh
set -u
cd "$(dirname "$0")/../.." || exit 1
echo "head: $(git log --oneline -1)"
echo "== service constants (seat, lx-direct/src/lib.rs) =="
grep -E '^pub const (SVC_|REV_)' lx-direct/src/lib.rs
echo "== prototype constants that may collide / be stale =="
grep -RInE '^(pub )?const SVC_|^SVC_[A-Z_]+ =' lx-services --include='*.rs' --include='*.py' | grep -v audit
echo "== 0.0.0.0 binds in live stack (lx-direct lx-services pod guest-package bridge) =="
grep -RInE 'bind\(.*0\.0\.0\.0|0\.0\.0\.0:' lx-direct lx-services pod guest-package bridge --include='*.rs' --include='*.py' --include='*.c' --include='*.yaml' | grep -vE 'assert|never|no 0|only|test' || echo "none"
echo "== loopback binds =="
grep -RInE '127\.0\.0\.1:[0-9]+|HTTPServer\(\("127' pod guest-package bridge --include='*.py' --include='*.yaml' --include='*.rs' | head -20
echo "== fail-closed markers =="
grep -RInE 'STATUS_NOT_IMPLEMENTED|STATUS_ACCESS_DENIED|fail.closed|default.deny' lx-direct/src lx-services --include='*.rs' --include='*.py' | wc -l
echo "== TODO/FIXME in live stack =="
grep -RInE 'TODO|FIXME' lx-direct lx-services pod guest-package bridge --include='*.rs' --include='*.py' --include='*.c' --include='*.sh' | grep -v audit || echo "none"
