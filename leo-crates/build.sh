#!/bin/bash
set -e

echo "=== Building all crates ==="

# Linux host crates
echo "[1/3] transport (Linux)..."
cargo build --release --manifest-path transport/Cargo.toml

echo "[2/3] display (Linux)..."
cargo build --release --manifest-path display/Cargo.toml

# Windows crates (cross-compile or build on the VM)
echo "[3/3] nt-adapter + capture (Windows)..."
if command -v x86_64-w64-mingw32-gcc &>/dev/null; then
    echo "      Using mingw cross-compiler"
    RUSTFLAGS="-C linker=x86_64-w64-mingw32-gcc" \
        cargo build --release --target x86_64-pc-windows-gnu \
        --manifest-path nt-adapter/Cargo.toml
    RUSTFLAGS="-C linker=x86_64-w64-mingw32-gcc" \
        cargo build --release --target x86_64-pc-windows-gnu \
        --manifest-path capture/Cargo.toml
    cp target/x86_64-pc-windows-gnu/release/nt-adapter.exe ./
    cp target/x86_64-pc-windows-gnu/release/capture.exe ./
elif command -v cl.exe &>/dev/null; then
    echo "      Using MSVC (run on Windows)"
    cargo build --release --manifest-path nt-adapter/Cargo.toml
    cargo build --release --manifest-path capture/Cargo.toml
    cp target/release/nt-adapter.exe ./
    cp target/release/capture.exe ./
else
    echo "      No Windows cross-compiler found."
    echo "      Install: sudo apt install gcc-mingw-w64-x86-64"
    echo "      Or build on the VM directly: cargo build --release"
fi

echo ""
echo "=== Done ==="
echo "Linux:  ./target/release/transport, ./target/release/display"
echo "Windows: ./nt-adapter.exe, ./capture.exe"
echo ""
echo "Usage:"
echo "  ./run.sh notepad.exe"
