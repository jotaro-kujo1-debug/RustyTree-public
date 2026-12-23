#!/bin/sh
# Obtain virtiofsd without sudo: apt-get download + dpkg-deb -x extract.
# Membrane/host-provisioning only; not guest-proven.
# Proven 2026-12-22 in container (Ubuntu 24.04.5, x86_64):
#   virtiofsd_1.10.0-1ubuntu0.1_amd64.deb (1,047,586 bytes) from
#   noble-updates/universe; extracted binary runs, deps already present
#   (libseccomp.so.2, libcap-ng.so.0); --version prints "virtiofsd 1.10.0".
set -eu
NK_TOOLS="${NK_TOOLS:-$HOME/workspace/nk-tools}"
mkdir -p "$NK_TOOLS/debs" "$NK_TOOLS/rootfs"
cd "$NK_TOOLS/debs"
apt-get download virtiofsd
for deb in virtiofsd_*_amd64.deb; do
    dpkg-deb -x "$deb" "$NK_TOOLS/rootfs"
done
BIN="$NK_TOOLS/rootfs/usr/libexec/virtiofsd"
"$BIN" --version
echo "virtiofsd binary: $BIN"
echo "Point nk-stack.toml [virtiofs] binary at that path (config, not PATH)."
