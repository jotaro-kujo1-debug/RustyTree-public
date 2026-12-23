#!/usr/bin/env bash
# USB pod-as-wineserver/kernel proof (membrane/container).
# Simulated WIN_USB root in mktemp unless RT_USB_ROOT names a real
# mounted stick. Seat authority + frame + persisted state run for
# real; guest boot is NOT claimed without pod/kernel-pod.img.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$PATH"
ROOT="${RT_USB_ROOT:-$(mktemp -d /tmp/WIN_USB.XXXXXX)}"
cargo test --manifest-path pod-weave/Cargo.toml 2>&1 | grep -E "test result"
cargo run -q --manifest-path pod-weave/Cargo.toml -- usb-wineserver "$ROOT"
test -f "$ROOT/rustytree-usb-kernel.toml"
test -f "$ROOT/state/wineserver-seat.txt"
test -f "$ROOT/frame/nt-pod-fb"
grep -q "rail=off" "$ROOT/rustytree-usb-kernel.toml"
grep -q "anti_cheat=blocked" "$ROOT/rustytree-usb-kernel.toml"
echo "USB-POD-WINESERVER-PROOF: PASS root=$ROOT"
