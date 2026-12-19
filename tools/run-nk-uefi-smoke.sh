#!/usr/bin/env bash
# Run the upstream NK project's real x86_64 UEFI boot smoke test.
# NK owns image construction, OVMF invocation, per-test VARS copies and judging.
set -euo pipefail

nk_source="${NK_SOURCE:-../nk}"
if [[ ! -f "$nk_source/Makefile" || ! -f "$nk_source/tools/boot_test.py" ]]; then
  echo "NK source tree not found at: $nk_source" >&2
  echo "Set NK_SOURCE to a checkout of https://github.com/jgarzik/nk" >&2
  exit 2
fi

code=/usr/share/OVMF/OVMF_CODE_4M.fd
vars=/usr/share/OVMF/OVMF_VARS_4M.fd
for firmware in "$code" "$vars"; do
  if [[ ! -s "$firmware" ]]; then
    echo "Required x86_64 OVMF firmware missing: $firmware" >&2
    echo "On Ubuntu/Debian install it with: sudo apt-get install ovmf qemu-system-x86" >&2
    exit 2
  fi
done

if ! command -v qemu-system-x86_64 >/dev/null; then
  echo "qemu-system-x86_64 missing; install qemu-system-x86" >&2
  exit 2
fi

commit=unknown
if git -C "$nk_source" rev-parse --verify HEAD >/dev/null 2>&1; then
  commit=$(git -C "$nk_source" rev-parse HEAD)
fi
echo "NK source: $nk_source"
echo "NK commit: $commit"
echo "OVMF CODE: $code"
echo "OVMF VARS template: $vars"
echo "Delegating to upstream: make check"
echo "This builds NK, creates its ESP, boots through OVMF/QEMU, and judges the serial transcript."

# Preserve target/qemu logs even on a passing run for RustyTree integration evidence.
KEEP=1 make -C "$nk_source" check
