#!/bin/sh
# Provision Wine Mono shared payload + prefix + .NET hello smoke (host only).
# Membrane/host-provisioning only; NOT guest-proven. No Mono/Microsoft
# binaries go in the repo: payload lives under $NK_SHARE / $NK_TOOLS.
#
# Proven 2026-12-22 in container: wine-9.0 (Ubuntu 9.0~repack-4build3),
# wine-mono 9.0.0 (the release matching Wine 9.0) from official WineHQ:
#   https://dl.winehq.org/wine/wine-mono/9.0.0/wine-mono-9.0.0-x86.tar.xz
#   40,970,928 bytes, sha256
#   d73d440c08ebd67c93fbd6534f4f1b4e98aa07342f9c7d98c8aaeb74755eb9cf
# Hello.cs compiled with the payload's own csc.exe under Wine (no host
# mcs/csc/mono/dotnet in container), Hello.exe ran, exit 42 (as coded):
#   hello from wine-mono: 4.0.30319.42000 os=Microsoft Windows NT 6.2.9200.0
set -eu
NK_SHARE="${NK_SHARE:-$HOME/workspace/nk-share}"
NK_TOOLS="${NK_TOOLS:-$HOME/workspace/nk-tools}"
MONO_VER="${MONO_VER:-9.0.0}"
PREFIX="$NK_SHARE/wineprefix"
TARBALL="wine-mono-$MONO_VER-x86.tar.xz"
URL="https://dl.winehq.org/wine/wine-mono/$MONO_VER/$TARBALL"

wine --version
mkdir -p "$NK_TOOLS/downloads" "$PREFIX" "$NK_SHARE/hello"
[ -f "$NK_TOOLS/downloads/$TARBALL" ] || \
    curl -L -o "$NK_TOOLS/downloads/$TARBALL" "$URL"
sha256sum "$NK_TOOLS/downloads/$TARBALL"

# Prefix first, mscoree/mshtml disabled so Wine does not try to download
# its own Mono/Gecko MSI; the shared payload below is the only Mono.
# wine32 is absent in the container: wineboot warns
#   wine: failed to open L"C:\\windows\\syswow64\\rundll32.exe": c0000135
# but exits 0 and the win64 prefix is usable.
export WINEPREFIX="$PREFIX" WINEARCH=win64 WINEDEBUG=-all
if [ ! -f "$PREFIX/user.reg" ]; then
    WINEDLLOVERRIDES="mscoree,mshtml=" timeout 120 wineboot --init </dev/null
    wineserver -k 2>/dev/null || true
fi

# Shared layout: <prefix>/share/wine/mono/wine-mono-<ver>/{bin,lib,etc,support}
mkdir -p "$PREFIX/share/wine/mono"
tar -xJf "$NK_TOOLS/downloads/$TARBALL" -C "$PREFIX/share/wine/mono/"

# RuntimePath MUST be a Windows path. A unix path loads libmono but the
# corlib lookup then joins with backslashes and fails verbatim:
#   The assembly mscorlib.dll was not found or could not be loaded.
#   It should have been installed in the
#   `/home/.../wine-mono-9.0.0\lib\mono\4.5\mscorlib.dll' directory.
# Host value (Z: = / in this prefix):
HOST_RUNTIME_PATH="Z:$(printf '%s' "$PREFIX/share/wine/mono/wine-mono-$MONO_VER" | tr '/' '\\')"
timeout 60 wine reg add 'HKCU\Software\Wine\Mono' /v RuntimePath \
    /t REG_SZ /d "$HOST_RUNTIME_PATH" /f </dev/null
timeout 60 wine reg query 'HKCU\Software\Wine\Mono' /v RuntimePath </dev/null
# Guest value (share root mounted as Z: in NK) is different and is what
# REGF hive provisioning must carry:
#   Z:\wineprefix\share\wine\mono\wine-mono-9.0.0
# i.e. nk-stack.toml [prefix] mono_version = "9.0.0" (runtime_path_guest
# derives from it). Do not copy the host user.reg value into the guest.

# Smoke: compile + run a real managed PE with the payload's own csc.exe.
cat > "$NK_SHARE/hello/Hello.cs" <<'EOF'
using System;
class Hello {
    static int Main() {
        Console.WriteLine("hello from wine-mono: " + Environment.Version + " os=" + Environment.OSVersion);
        return 42;
    }
}
EOF
ZPREFIX="Z:$(printf '%s' "$NK_SHARE" | tr '/' '\\')"
timeout 120 wine "$ZPREFIX\\wineprefix\\share\\wine\\mono\\wine-mono-$MONO_VER\\lib\\mono\\4.5\\csc.exe" \
    /nologo "/out:$ZPREFIX\\hello\\Hello.exe" "$ZPREFIX\\hello\\Hello.cs" </dev/null
set +e
timeout 120 wine "$ZPREFIX\\hello\\Hello.exe" </dev/null
echo "hello_exit=$? (42 expected)"
set -e
wineserver -k 2>/dev/null || true
