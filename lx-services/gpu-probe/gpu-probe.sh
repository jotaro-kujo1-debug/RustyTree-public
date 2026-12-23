#!/bin/bash
# Read-only GPU probe for Mikal's PC. Writes nothing, changes nothing.
# Usage: bash lx-services/gpu-probe/gpu-probe.sh
# Prints RT_GPU_* env lines + identity JSON. Paste output back.
set -u
exec python3 "$(dirname "$0")/probe.py" "$@"
