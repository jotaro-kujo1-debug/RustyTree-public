#!/bin/sh
# Run real DWM (or another GUI exe) on Linux through NekoNT ntlayer,
# presented natively on Wayland by ntview-wl. Side-by-side, UNPROVEN:
# kept wired so Mikal can be first to prove it on bare metal.
# Usage: ./run-dwm.sh [--dry-run] [exe-name] [-- extra-args...]
#        (default exe dwm.exe, from sysroot System32)
#        ./run-dwm.sh --menu-item <LABEL> [-- args...]
#        start-menu item through menu-launch.sh (launch-plan
#        validated, seat create-process default-deny; one path
#        shared with the dwm-top harness, see menu-launch.sh)
# Needs: donors/code/nekont built (./build.sh there: ntlayer + sysroot).
#
# AppCompat shim plan consumption (glue tags only; in-process shim
# hooking inside the exe is NOT done): if a launch-plan.json recorded
# by `nk-stack launch-plan <exe>` is found, nk-stack validates it and
# emits env tags (__COMPAT_LAYER + RT_SHIM_*: layers, version-lie,
# admin-spoof, elevate, ...) which are exported to ntlayer alongside
# the unchanged NT_* env. Lookup order:
#   $RT_LAUNCH_PLAN  (explicit file; set-but-missing = refuse)
#   $RT_STATE_DIR/launch-plan.json
#   /var/lib/nk-stack/launch-plan.json  (nk-stack default state dir)
# No plan file = empty plan, launch exactly as before. A plan for a
# different exe = empty plan. A malformed plan, or a plan present
# with no nk-stack helper to validate it ($NK_STACK_BIN, else
# ../nk-stack/target/{release,debug}/nk-stack, else PATH), refuses
# the launch (fail closed) rather than silently dropping the fixes
# Microsoft's database asked for.
# --dry-run prints env + argv and spawns nothing; it does not need
# ntlayer/sysroot/ntview-wl, but a present plan is still validated.
set -eu
cd "$(dirname "$0")"
if [ "${1:-}" = "--menu-item" ]; then
  shift
  exec ./menu-launch.sh "$@"
fi
DRY_RUN=0
if [ "${1:-}" = "--dry-run" ]; then
  DRY_RUN=1
  shift
fi
EXE=${1:-dwm.exe}
if [ $# -gt 0 ]; then shift; fi
if [ "${1:-}" = "--" ]; then shift; fi
NEKONT=$(cd ../../donors/code/nekont && pwd)

# --- shim plan: resolve, validate via nk-stack, export tags --------
PLAN=""
if [ -n "${RT_LAUNCH_PLAN:-}" ]; then
  [ -f "$RT_LAUNCH_PLAN" ] || { echo "run-dwm: RT_LAUNCH_PLAN=$RT_LAUNCH_PLAN not found - refusing (explicit plan missing)" >&2; exit 1; }
  PLAN=$RT_LAUNCH_PLAN
elif [ -n "${RT_STATE_DIR:-}" ] && [ -f "$RT_STATE_DIR/launch-plan.json" ]; then
  PLAN=$RT_STATE_DIR/launch-plan.json
elif [ -f /var/lib/nk-stack/launch-plan.json ]; then
  PLAN=/var/lib/nk-stack/launch-plan.json
fi
SHIM_ENV=""
if [ -n "$PLAN" ]; then
  NK_STACK=${NK_STACK_BIN:-}
  if [ -z "$NK_STACK" ]; then
    for cand in ../nk-stack/target/release/nk-stack ../nk-stack/target/debug/nk-stack; do
      if [ -x "$cand" ]; then NK_STACK=$cand; break; fi
    done
  fi
  if [ -z "$NK_STACK" ] && command -v nk-stack >/dev/null 2>&1; then
    NK_STACK=nk-stack
  fi
  [ -n "$NK_STACK" ] || { echo "run-dwm: launch plan $PLAN present but no nk-stack helper to validate it (build lx-services/nk-stack or set NK_STACK_BIN) - refusing rather than ignoring shim fixes" >&2; exit 1; }
  # Nonzero here (malformed plan) aborts under set -e: fail closed.
  SHIM_ENV=$("$NK_STACK" launch "$EXE" --plan "$PLAN" --print-env)
  if [ -n "$SHIM_ENV" ]; then
    eval "$SHIM_ENV"
    echo "run-dwm: shim plan $PLAN applied to $EXE:" >&2
    printf '%s\n' "$SHIM_ENV" | sed 's/^export /  /' >&2
  else
    echo "run-dwm: shim plan $PLAN does not apply to $EXE (empty plan)" >&2
  fi
fi

if [ "$DRY_RUN" = 1 ]; then
  echo "dry-run: nothing spawned"
  echo "env:"
  echo "  NT_PRESENT=1"
  echo "  NT_VIEWER=$PWD/bin"
  echo "  NT_WIN32K=1"
  echo "  NT_W32K_SESSION=1"
  echo "  NT_SESSION=1"
  if [ -n "$SHIM_ENV" ]; then
    printf '%s\n' "$SHIM_ENV" | sed "s/^export /  /; s/='/=/; s/'$//"
  fi
  printf 'argv: %s %s C:\\windows\\system32\\%s' "$NEKONT/ntlayer" "$NEKONT/sysroot" "$EXE"
  for a in "$@"; do printf ' %s' "$a"; done
  echo
  exit 0
fi

[ -x "$NEKONT/ntlayer" ] || { echo "run-dwm: no $NEKONT/ntlayer - build donor first (donors/code/nekont/build.sh)" >&2; exit 1; }
[ -d "$NEKONT/sysroot" ] || { echo "run-dwm: no $NEKONT/sysroot - build donor first" >&2; exit 1; }
[ -x bin/ntview-wl ] || ./build.sh
# ntk.inc NT_PRESENT spawns $NT_VIEWER/ntview-wl with the fb memfd inherited;
# NT_WIN32K hosts LiberNT win32k.sys in ntlayer; session arena shared.
# Shim tags (if any) were exported above; donor argv shape unchanged.
NT_PRESENT=1 NT_VIEWER="$PWD/bin" NT_WIN32K=1 NT_W32K_SESSION=1 NT_SESSION=1 \
  exec "$NEKONT/ntlayer" "$NEKONT/sysroot" "C:\\windows\\system32\\$EXE" "$@"
