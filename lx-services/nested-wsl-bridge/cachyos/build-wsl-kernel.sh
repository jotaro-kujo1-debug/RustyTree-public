#!/usr/bin/env bash
# Build Microsoft WSL2 kernel + RustyTree fragment for CachyOS/Ubuntu
# WSL distros (kernel is global). Stage only: never writes .wslconfig,
# never touches guest/PC. established=false.
set -euo pipefail
BRANCH="${WSL_KERNEL_BRANCH:-linux-msft-wsl-6.6.y}"
SRC="${WSL_KERNEL_SRC:-$PWD/WSL2-Linux-Kernel}"
OUT="${WSL_KERNEL_OUT:-$PWD/out}"
FRAG="$(cd "$(dirname "$0")" && pwd)/rustytree-wsl.config"
REQUIRED="HYPERV HYPERV_VSOCKETS VSOCKETS VIRTIO VIRTIO_FS FUSE_FS NET_9P 9P_FS"
OPTIONAL="NTSYNC VIRTIO_VSOCKETS DXGKRNL"
if [ "${1:-}" = "--dry-run" ]; then
  echo "dry-run established=false branch=$BRANCH src=$SRC out=$OUT frag=$FRAG"
  echo "plan: clone microsoft/WSL2-Linux-Kernel -b $BRANCH depth1"
  echo "plan: base Microsoft/config-wsl merge $FRAG olddefconfig"
  echo "plan: verify required: $REQUIRED optional-warn: $OPTIONAL"
  echo "plan: make bzImage modules; stage bzImage+modules.vhdx shape to $OUT"
  echo "plan: no .wslconfig write, no wsl --shutdown, no guest touch"
  exit 0
fi
[ -d "$SRC/.git" ] || git clone --depth=1 -b "$BRANCH" \
  https://github.com/microsoft/WSL2-Linux-Kernel.git "$SRC"
cd "$SRC"
cp Microsoft/config-wsl .config
if [ -x scripts/kconfig/merge_config.sh ]; then
  scripts/kconfig/merge_config.sh -m .config "$FRAG"
else
  cat "$FRAG" >> .config
fi
make olddefconfig
for s in $REQUIRED; do
  grep -Eq "^CONFIG_${s}=(y|m)$" .config || { echo "MISSING required CONFIG_$s" >&2; exit 1; }
done
for s in $OPTIONAL; do
  grep -Eq "^CONFIG_${s}=(y|m)$" .config || echo "warn: CONFIG_$s absent on this branch (ok)"
done
make -j"$(nproc)" bzImage modules
mkdir -p "$OUT"
cp arch/x86/boot/bzImage "$OUT/bzImage-rustytree"
make INSTALL_MOD_PATH="$OUT/modules" modules_install
echo "staged $OUT/bzImage-rustytree established=false apply=wslconfig.template rollback=rollback-wslconfig.ps1"
