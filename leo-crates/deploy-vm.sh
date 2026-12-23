#!/bin/bash
set -e

VM_IP="${VM_IP:-10.0.2.15}"
VM_USER="${VM_USER:-Administrator}"

echo "=== Deploying to Windows VM ==="

# Copy the Windows binaries
scp nt-adapter.exe "${VM_USER}@${VM_IP}:C:/wine-nt/"
scp capture.exe "${VM_USER}@${VM_IP}:C:/wine-nt/"

# Start nt-adapter as a background process (or register as a service)
ssh "${VM_USER}@${VM_IP}" "C:/wine-nt/nt-adapter.exe" &

echo "nt-adapter running on ${VM_IP}:9527"
echo ""
echo "To capture a window:"
echo "  ssh ${VM_USER}@${VM_IP} \"C:/wine-nt/capture.exe Notepad\""
