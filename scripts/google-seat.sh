#!/usr/bin/env bash
# Run the rt-google-glue seat: 11 compile-clean Google crates + existing
# creature NK crates (third_party/) woven in one dispatch seat, then the
# same seat over a Unix socket answered to external client processes.
# Membrane proof only (container); not heart-backed.
set -euo pipefail
cd "$(dirname "$0")/../rt-google-glue"
export PATH="$HOME/.cargo/bin:$PATH"
PE="${1:-$HOME/workspace/.nekont-build/sysroot/c/Windows/system32/notepad.exe}"
cargo build --release
BIN=./target/release/rt-google-glue
if [ -f "$PE" ]; then
  "$BIN" "$PE"
else
  "$BIN"
fi

SOCK="$(mktemp -u /tmp/rt-google-seat.XXXXXX.sock)"
"$BIN" serve "$SOCK" &
SERVER_PID=$!
trap 'kill $SERVER_PID 2>/dev/null || true; rm -f "$SOCK"' EXIT
for _ in $(seq 1 50); do [ -S "$SOCK" ] && break; sleep 0.1; done
"$BIN" client "$SOCK" apiset api-ms-win-core-file-l1-1-0.dll
"$BIN" client "$SOCK" object '\GLOBAL??\RustyTree0'
"$BIN" client "$SOCK" registry 'Machine\Software\RustyTree:Build'
"$BIN" client "$SOCK" alpc socket-ping
"$BIN" client "$SOCK" memory 0x15000
"$BIN" client "$SOCK" oracle 'Machine\Software\RustyTree:Build'
"$BIN" client "$SOCK" nt 'NtPowerInformation 4 76'
"$BIN" client "$SOCK" nt 'NtQueryInformationToken 44 528'
"$BIN" client "$SOCK" stats ""
"$BIN" client "$SOCK" shutdown ""
wait $SERVER_PID
trap - EXIT
rm -f "$SOCK"
echo "GOOGLE-SEAT-SOCKET: PASS (membrane, external clients; not heart-backed)"

# Real trapped syscall leg: batch of genuine LiberNT ntdll stubs
# executed under SUD inclusive over the ntdll span, LiberNT numbering
# translated by export name (46 aliases); SIGSYS handler in
# orakernel::sud answers. Child process, seat process untouched.
NTDLL="$(dirname "$PE")/ntdll.dll"
if [ -f "$NTDLL" ]; then
  "$BIN" trap "$NTDLL"
else
  echo "SKIP trap leg: no ntdll.dll beside $PE"
fi
