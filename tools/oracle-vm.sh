#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "usage: tools/oracle-vm.sh vsock <cid> [port]"
    echo "       tools/oracle-vm.sh tcp <host:port>"
}

if [[ $# -lt 2 ]]; then
    usage >&2
    exit 2
fi

transport=$1
target=$2
port=${3:-1024}

case "$transport" in
    vsock)
        cargo run -p orakernel --bin oracle-test -- --transport vsock "$target" "$port"
        ;;
    tcp)
        cargo run -p orakernel --bin oracle-test -- --transport tcp "$target"
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
