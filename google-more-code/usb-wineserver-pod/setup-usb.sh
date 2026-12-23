#!/usr/bin/env bash
set -euo pipefail

USB_MOUNT="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)}"

mkdir -p \
  "${USB_MOUNT}/bin" \
  "${USB_MOUNT}/container" \
  "${USB_MOUNT}/pod" \
  "${USB_MOUNT}/wineprefix" \
  "${USB_MOUNT}/apps" \
  "${USB_MOUNT}/runtime"

chmod 1777 "${USB_MOUNT}/runtime"

# Build the container image locally on the host using the USB's Containerfile
podman build -t localhost/usb-wine-kernel:latest -f "${USB_MOUNT}/container/Containerfile" "${USB_MOUNT}/container"

# Initialize the Wine prefix directly onto the USB drive if drive_c doesn't exist yet
if [ ! -d "${USB_MOUNT}/wineprefix/drive_c" ]; then
  podman run --rm \
    --userns=keep-id \
    -v "${USB_MOUNT}/wineprefix:/wineprefix:Z" \
    -e WINEPREFIX=/wineprefix \
    -e WINEARCH=win64 \
    -e WINEDEBUG=-all \
    localhost/usb-wine-kernel:latest \
    wineboot --init
fi

echo "USB Wine environment initialized at: ${USB_MOUNT}"
