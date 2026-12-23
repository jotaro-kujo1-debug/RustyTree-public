#!/usr/bin/env bash
set -euo pipefail

export WINEPREFIX="${WINEPREFIX:-/wineprefix}"
export WINEARCH="${WINEARCH:-win64}"

# Map the wineserver socket directory onto the USB-backed volume so all
# containers joining this pod share the exact same wineserver instance.
PREFIX_DEV=$(stat -c '%d' "${WINEPREFIX}")
PREFIX_INO=$(stat -c '%i' "${WINEPREFIX}")
HEX_DEV=$(printf '%x' "${PREFIX_DEV}")
HEX_INO=$(printf '%x' "${PREFIX_INO}")

# Modern Wine uses /tmp/.wine-<uid>/server-<dev>-<ino>/socket
WINE_TMP_DIR="/tmp/.wine-$(id -u)"
SERVER_DIR="${WINE_TMP_DIR}/server-${HEX_DEV}-${HEX_INO}"
USB_SOCK_DIR="/usb-runtime/server-${HEX_DEV}-${HEX_INO}"

mkdir -p "${WINE_TMP_DIR}" "${USB_SOCK_DIR}"
chmod 700 "${WINE_TMP_DIR}" "${USB_SOCK_DIR}"

rm -rf "${SERVER_DIR}"
ln -s "${USB_SOCK_DIR}" "${SERVER_DIR}"

# Start persistent wineserver in foreground (-f) with no timeout (-p0)
exec /usr/bin/wineserver -f -p0
