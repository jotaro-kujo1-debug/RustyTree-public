#!/usr/bin/env bash
# Build stub-profile WSL2 kernel: Microsoft base + rustytree frag +
# stub frag (keep/cut). Stage only: never writes .wslconfig, never
# touches guest/PC. established=false.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
BRANCH="${WSL_KERNEL_BRANCH:-linux-msft-wsl-6.18.y}" # matches guest stock 6.18.58.1
SRC="${WSL_KERNEL_SRC:-$PWD/WSL2-Linux-Kernel}"
OUT="${WSL_KERNEL_OUT:-$PWD/out}"
FRAG1="$HERE/../rustytree-wsl.config"
FRAG2="$HERE/stub-kernel.config"
REQUIRED="HYPERV HYPERV_GUEST HYPERV_UTILS HYPERV_BALLOON HYPERV_STORAGE HYPERV_NET VSOCKETS HYPERV_VSOCKETS VIRTIO VIRTIO_FS FUSE_FS NET_9P 9P_FS DXGKRNL BINFMT_MISC EXT4_FS UNIX"
CUT="SOUND SND DRM USB_SUPPORT BLUETOOTH WLAN MEDIA_SUPPORT INPUT ATA BLK_DEV_NVME SCSI XFS_FS BTRFS_FS F2FS_FS NFS_FS CIFS TUN BRIDGE VLAN_8021Q KVM VIRTUALIZATION WIREGUARD"
OPTIONAL="NTSYNC"
if [ "${1:-}" = "--dry-run" ]; then
  echo "dry-run established=false branch=$BRANCH src=$SRC out=$OUT"
  echo "plan: clone microsoft/WSL2-Linux-Kernel -b $BRANCH depth1"
  echo "plan: base Microsoft/config-wsl merge $FRAG1 then $FRAG2 olddefconfig"
  echo "plan: verify required-y: $REQUIRED"
  echo "plan: verify cut-absent: $CUT optional-warn: $OPTIONAL"
  echo "plan: make bzImage; stage bzImage-stub to $OUT (built-in only, no modules vhdx)"
  echo "plan: no .wslconfig write, no wsl --shutdown, no guest touch"
  exit 0
fi
[ -d "$SRC/.git" ] || git clone --depth=1 -b "$BRANCH" \
  https://github.com/microsoft/WSL2-Linux-Kernel.git "$SRC"
cd "$SRC"
cp Microsoft/config-wsl .config
for frag in "$FRAG1" "$FRAG2"; do
  if [ -x scripts/kconfig/merge_config.sh ]; then
    scripts/kconfig/merge_config.sh -m .config "$frag"
  else
    cat "$frag" >> .config
  fi
done
make olddefconfig
viol=0
for s in $REQUIRED; do
  grep -Eq "^CONFIG_${s}=y$" .config || { echo "MISSING required-y CONFIG_$s"; viol=1; }
done
for s in $CUT; do
  grep -Eq "^CONFIG_${s}=(y|m)$" .config && { echo "CUT-VIOLATION force-selected CONFIG_$s=$(grep -E "^CONFIG_${s}=" .config | cut -d= -f2)"; viol=1; }
done
[ "$viol" = 0 ] || { echo "config-resolve FAILED established=false"; exit 1; }
echo "config-resolve OK keep-present cut-absent"
for s in $OPTIONAL; do
  grep -Eq "^CONFIG_${s}=(y|m)$" .config || echo "warn: CONFIG_$s absent on this branch (ok)"
done
echo "config-report branch=$BRANCH sha256=$(sha256sum .config | cut -d' ' -f1)"
grep -cE '^CONFIG_[A-Z0-9_]+=y$' .config | xargs echo "built-in-y count:"
if [ "${1:-}" = "--config-only" ]; then echo "config-only done established=false no bzImage"; exit 0; fi
make -j"$(nproc)" bzImage
mkdir -p "$OUT"
cp arch/x86/boot/bzImage "$OUT/bzImage-stub"
echo "staged $OUT/bzImage-stub established=false apply=../wslconfig.template rollback=../rollback-wslconfig.ps1"
