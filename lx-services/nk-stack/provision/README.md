# nk-stack provision — virtiofsd + Wine Mono payload (membrane)

Host-provisioning only, container-proven 2026-12-22. NOT guest-proven:
no NK boot, no virtio-fs mount in a guest, no .NET app in NK. Nothing
here binds a network socket (virtiofsd test used a unix socket only).
No Mono/Microsoft binaries in the repo — payloads live outside it under
`~/workspace/nk-tools/` and `~/workspace/nk-share/`.

Scripts: `get-virtiofsd.sh`, `provision-mono.sh` (idempotent-ish,
env-overridable `NK_TOOLS` / `NK_SHARE` / `MONO_VER`).

## (a) virtiofsd — obtained without sudo, runs

```text
$ apt-get download virtiofsd        # in ~/workspace/nk-tools/debs
Get:1 http://azure.archive.ubuntu.com/ubuntu noble-updates/universe amd64 virtiofsd amd64 1.10.0-1ubuntu0.1 [1048 kB]
$ dpkg-deb -x virtiofsd_1.10.0-1ubuntu0.1_amd64.deb ~/workspace/nk-tools/rootfs
$ ~/workspace/nk-tools/rootfs/usr/libexec/virtiofsd --version
virtiofsd 1.10.0
```

Deb is 1,047,586 bytes. Runtime deps already in container
(`libseccomp.so.2`, `libcap-ng.so.0`, libc) — `ldd` clean, no extra
packages extracted. `--help` works (vhost-user backend, `--socket-path`,
`--shared-dir`, `--cache`, `--sandbox`, `--tag`).

Daemon smoke (unix socket only, `--sandbox=none` for the test;
nk-stack's argv builder uses `--sandbox=chroot`, untested here):

```text
$ virtiofsd --socket-path=/tmp/nk-virtiofs-test.sock \
    --shared-dir=$HOME/workspace/nk-share --cache=auto --sandbox=none
[WARN virtiofsd::limits] Failure when trying to set the limit to 1000000,
  the hard limit (4096) of open file descriptors is used instead.
[INFO virtiofsd] Waiting for vhost-user socket connection...
# socket file created srwx------; killed after check
```

Coordinator wiring: set `[virtiofs] binary =
"/home/hatch/workspace/nk-tools/rootfs/usr/libexec/virtiofsd"` and
`shared_dir = "/home/hatch/workspace/nk-share"` in the real
`nk-stack.toml` (defaults are `/srv/nk-share` + PATH lookup, which
still fail closed — virtiofsd is not installed system-wide).

## (b) Wine Mono 9.0.0 — downloaded, prefix provisioned, hello PE runs

Host Wine: `wine-9.0 (Ubuntu 9.0~repack-4build3)`; wine32 absent
(warning on every invocation). Matching Mono is the 9.0.0 release:

```text
URL:    https://dl.winehq.org/wine/wine-mono/9.0.0/wine-mono-9.0.0-x86.tar.xz
size:   40,970,928 bytes
sha256: d73d440c08ebd67c93fbd6534f4f1b4e98aa07342f9c7d98c8aaeb74755eb9cf
kept:   ~/workspace/nk-tools/downloads/wine-mono-9.0.0-x86.tar.xz
```

Prefix: `~/workspace/nk-share/wineprefix` (`WINEARCH=win64`,
`wineboot --init` with `WINEDLLOVERRIDES=mscoree,mshtml=` so Wine does
not fetch its own Mono/Gecko MSI; exit 0 despite the expected
`syswow64\rundll32.exe: c0000135` wine32-missing line).

Shared layout extracted (233 MB on disk):

```text
~/workspace/nk-share/wineprefix/share/wine/mono/wine-mono-9.0.0/{bin,etc,lib,support}
```

`HKCU\Software\Wine\Mono` `RuntimePath` set via `wine reg add` and
read back via `wine reg query`:

```text
HKEY_CURRENT_USER\Software\Wine\Mono
    RuntimePath    REG_SZ    Z:\home\hatch\workspace\nk-share\wineprefix\share\wine\mono\wine-mono-9.0.0
```

Finding: the value must be a **Windows path**. A unix path loads
libmono, then corlib lookup joins with backslashes and fails:
`The assembly mscorlib.dll was not found ... installed in the
'/home/.../wine-mono-9.0.0\lib\mono\4.5\mscorlib.dll' directory.`

Guest value differs (share root = `Z:` in NK):
`Z:\wineprefix\share\wine\mono\wine-mono-9.0.0` — that is what REGF
hive provisioning must carry, not the host `user.reg` value.
Coordinator wiring: `[prefix] mono_version = "9.0.0"` in the real
`nk-stack.toml` (built-in default is still the SDD's `5.0.0`;
`runtime_path_guest` derives from `mono_version`), and
`path = "/home/hatch/workspace/nk-share/wineprefix"`.

### Hello PE smoke (host Wine, provisioning only)

No host `mcs`/`csc`/`mono`/`dotnet` in container. Compiled with the
payload's own `lib/mono/4.5/csc.exe` running under Wine (itself a
managed PE, so Mono load is proven twice), source at
`~/workspace/nk-share/hello/Hello.cs`:

```text
$ wine ...\wine-mono-9.0.0\lib\mono\4.5\csc.exe /nologo /out:...Hello.exe Hello.cs
csc_exit=0
$ wine Z:\home\hatch\workspace\nk-share\hello\Hello.exe
hello from wine-mono: 4.0.30319.42000 os=Microsoft Windows NT 6.2.9200.0
hello_exit=42        # Main returns 42 as coded
$ file Hello.exe
PE32 executable (console) Intel 80386 Mono/.Net assembly, for MS Windows
```

## Not proven / next

- virtiofsd `--sandbox=chroot` spawn via nk-stack `up` (argv exists,
  never run); QEMU attach; guest virtio-fs mount.
- Mono payload read by NK guest from `Z:`; guest RuntimePath in a real
  REGF hive; .NET app launch inside NK.
- 32-bit managed apps: wine32 absent on host; payload ships both
  `lib/x86` and `lib/x86_64`, guest side untested.
