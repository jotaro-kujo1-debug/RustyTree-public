#!/usr/bin/env bash
# Build RustyTree-Guest.zip v2: drop-in guest driver package for an
# existing Windows VM install. Two drivers, pick ONE in the guest:
#   RustyTreeLX.sys     legacy service driver (install.cmd)
#   RustyTreeLXPnP.sys  PnP driver + RustyTreeLX.inf (install-pnp.cmd)
# Sources built fresh here, never edited: legacy lxdrv.c, PnP
# pnp/rtpnp.c, lxstub.c, junctions (pod guest). Membrane: binaries
# built and checksummed, never loaded or run in a Windows guest yet.
set -eu
cd "$(dirname "$0")"
ROOT="$(cd .. && pwd)"
STAGE="$(mktemp -d /tmp/rt-guest-pkg-XXXXXX)"
VERIFY="$(mktemp -d /tmp/rt-guest-verify-XXXXXX)"
trap 'rm -rf "$STAGE" "$VERIFY"' EXIT
mkdir -p "$STAGE/RustyTree-Guest"
OUT="$STAGE/RustyTree-Guest"

x86_64-w64-mingw32-gcc -O2 -Wall -Wextra \
  -I/usr/x86_64-w64-mingw32/include/ddk \
  -nostdlib -fno-stack-protector -shared \
  -Wl,--subsystem,native -Wl,--entry,DriverEntry \
  -o "$OUT/RustyTreeLX.sys" \
  "$ROOT/lx-direct/guest-stub/driver/lxdrv.c" -lntoskrnl -lhal

x86_64-w64-mingw32-gcc -O2 -Wall -Wextra \
  -I/usr/x86_64-w64-mingw32/include/ddk \
  -nostdlib -fno-stack-protector -shared \
  -Wl,--subsystem,native -Wl,--entry,DriverEntry \
  -o "$OUT/RustyTreeLXPnP.sys" \
  pnp/rtpnp.c -lntoskrnl

x86_64-w64-mingw32-gcc -O2 -Wall -Wextra \
  -o "$OUT/lxstub.exe" \
  "$ROOT/lx-direct/guest-stub/lxstub.c" -lntdll

cp "$ROOT/pod/rustytree-pod/guest/junctions.cmd" "$OUT/"
cp "$ROOT/pod/rustytree-pod/guest/unjunctions.cmd" \
   "$OUT/junctions-undo.cmd"
# Test-sign both drivers: testsigning mode rejects fully unsigned
# .sys with error 577 (proven guest 2026-12-21). Self-signed code
# cert generated per build; guest imports RustyTreeTest.cer via
# sign-cert.cmd into Root + TrustedPublisher.
CERTDIR="$(mktemp -d /tmp/rt-guest-cert-XXXXXX)"
openssl req -x509 -newkey rsa:2048 -keyout "$CERTDIR/key.pem" \
  -out "$CERTDIR/cert.pem" -days 3650 -nodes \
  -subj "/CN=RustyTree Test Signing" \
  -addext "extendedKeyUsage=codeSigning" 2>/dev/null
openssl x509 -in "$CERTDIR/cert.pem" -outform DER \
  -out "$OUT/RustyTreeTest.cer"
for sys in RustyTreeLX.sys RustyTreeLXPnP.sys; do
  osslsigncode sign -certs "$CERTDIR/cert.pem" -key "$CERTDIR/key.pem" \
    -n "RustyTree LX Driver" -h sha256 \
    -in "$OUT/$sys" -out "$OUT/$sys.signed" >/dev/null
  mv "$OUT/$sys.signed" "$OUT/$sys"
  osslsigncode verify -CAfile "$CERTDIR/cert.pem" "$OUT/$sys" \
    | grep -q "Signature verification: ok"
done
rm -rf "$CERTDIR"

cp install.cmd uninstall.cmd sign-cert.cmd README.txt "$OUT/"
cp pnp/RustyTreeLX.inf pnp/install-pnp.cmd "$OUT/"

# cmd/inf/readme files must be CRLF or labels/goto and INF parsing
# break on some Windows builds.
for f in "$OUT"/*.cmd "$OUT"/*.inf "$OUT/README.txt"; do
  sed -i 's/\r$//; s/$/\r/' "$f"
done

(cd "$OUT" && sha256sum \
  RustyTreeLX.sys RustyTreeLXPnP.sys RustyTreeLX.inf lxstub.exe \
  RustyTreeTest.cer junctions.cmd junctions-undo.cmd \
  install.cmd install-pnp.cmd uninstall.cmd sign-cert.cmd \
  README.txt > SHA256SUMS)

rm -f RustyTree-Guest.zip
(cd "$STAGE" && zip -q -r "$OLDPWD/RustyTree-Guest.zip" RustyTree-Guest)
ls -l RustyTree-Guest.zip
sha256sum RustyTree-Guest.zip
unzip -l RustyTree-Guest.zip

# Verify: fresh unzip, checksums inside must all pass.
unzip -q RustyTree-Guest.zip -d "$VERIFY"
(cd "$VERIFY/RustyTree-Guest" && sha256sum -c SHA256SUMS)
echo "VERIFY PASS: unzip + SHA256SUMS all OK"
