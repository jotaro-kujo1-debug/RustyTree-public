#!/bin/bash
set -e

VM_IP="${VM_IP:-10.0.2.15}"
WINEPREFIX="${WINEPREFIX:-/tmp/test-wine}"
SOCK="/tmp/.wine-$(whoami)-wine-server"
SOCK_ALT="/tmp/.wine-nt-transport"

echo "=== wine-nt-adapter pipeline ==="
echo "VM: $VM_IP"
echo "WINEPREFIX: $WINEPREFIX"
echo ""

# --- 1. Ensure wineprefix exists ---
if [ ! -d "$WINEPREFIX" ]; then
    echo "[1/5] Initializing wineprefix..."
    WINEPREFIX="$WINEPREFIX" wineboot --init 2>/dev/null
fi

# --- 2. Start transport relay (Unix socket → TCP to VM) ---
echo "[2/5] Starting transport relay..."
if pgrep -f "transport" > /dev/null 2>&1; then
    pkill -f "transport" 2>/dev/null || true
    sleep 0.5
fi

# Remove stale socket
rm -f "$SOCK_ALT"

# Run transport in background
cargo run --release --manifest-path transport/Cargo.toml &
TRANSPORT_PID=$!
sleep 1

# Symlink: Wine looks for /tmp/.wine-$USER-wine-server, point it at our transport
ln -sf "$SOCK_ALT" "$SOCK"
echo "      $SOCK -> $SOCK_ALT"

# --- 3. Start display (X11 window drawer) ---
echo "[3/5] Starting display..."
if pgrep -f "display" > /dev/null 2>&1; then
    pkill -f "display" 2>/dev/null || true
    sleep 0.5
fi

cargo run --release --manifest-path display/Cargo.toml &
DISPLAY_PID=$!
sleep 1

# --- 4. Verify nt-adapter is running on the VM ---
echo "[4/5] Checking nt-adapter on VM..."
if ! nc -z -w 2 "$VM_IP" 9527 2>/dev/null; then
    echo "      WARNING: nt-adapter not reachable at $VM_IP:9527"
    echo "      Make sure nt-adapter.exe is running in the Windows VM."
    echo "      (scp nt-adapter.exe to the VM and run it, or use WSL2 relay)"
fi

# --- 5. Run the target app ---
echo "[5/5] Launching: $*"
echo ""

# Kill wineserver if it's already running (it would bind the socket first)
wineserver -k 2>/dev/null || true
sleep 0.5

# Run wine - ntdll will connect to our transport socket
WINEPREFIX="$WINEPREFIX" wine "$@"

# --- Cleanup ---
echo ""
echo "=== shutting down ==="
kill $DISPLAY_PID 2>/dev/null || true
kill $TRANSPORT_PID 2>/dev/null || true
rm -f "$SOCK"
echo "done."
