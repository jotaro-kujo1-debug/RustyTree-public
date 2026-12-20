# RustyTree — unified shell

Open Windows programs in one shell on Linux, without a VM.
That is the project: **one unified shell, not a unified kernel.**

> **Wine is not an emulator.**
> **But we can make it play nice with one.**

![Open-Shell XP Luna Olive Green classic menu on RustyTree shell](docs/proof/openshell-xp-luna-olive-wine12.png)

## What it is now (2026-12-19)

- **Linux is boss** of CPU, memory, paging, devices. KDE stays
  underneath untouched.
- **Wine 12.0-rc2 (patched, wow64)** carries the Windows program/DLL
  surface and paints the shell: explorer desktop, taskbar, Start
  button with RustyTree logo, Progman window.
- **Rust translator** (NK-derived token/session/registry/object
  modules, Neko local, not heart-backed) answers hard NT questions
  Wine cannot answer right. Wineserver keeps handle/object/security
  contract and final deny.
- **Open-Shell 4.4.198** classic Start menu paints inside the shell
  desktop (`StartMenu.exe -nohook -open`, HOOK_NONE): Documents,
  Pictures, Music, Recent, My Computer, Settings, Control Panel,
  Help and Support, Run, Shut down, Search. Proof run 50560431404.
- No VM runtime, no Windows boot link, no RAIL. A pod/headless VM is
  only a fallback/oracle if the translator is not perfect.

## Download and run

Download the release tarball (`rustytree-shell-*.tar.gz`) from
[GitHub Releases](https://github.com/jotaro-kujo1-debug/RustyTree-public/releases/tag/shell-20261219),
or clone this repo. Source package: install builds patched Wine on
your machine; no prebuilt Wine/Microsoft binaries are shipped. Then:

```sh
tar xzf rustytree-shell-*.tar.gz
cd rustytree-shell-*/
./scripts/rustytree-shell.sh install   # builds patched Wine, installs Open-Shell
# Update later: git pull, then install again. A changed Wine patch is
# reapplied to the pristine source and rebuilt incrementally; the
# prefix in ~/.local/share/rustytree-shell/ is preserved.
./scripts/rustytree-shell.sh run       # fullscreen shell over KDE
./scripts/rustytree-shell.sh stop
```

`run` opens a desktop-sized Wine shell window over KDE and asks the
window manager for fullscreen (`wmctrl` if present; on KDE Wayland
this is an XWayland window). Close the cmd window / Exit desktop and
you are back on KDE. Nothing in KDE is replaced or modified. First install builds Wine from
source and downloads Open-Shell from its official release
(sha256 pinned); expect a long first build. Desktop background is
dark olive, not white. State lives in
`~/.local/share/rustytree-shell/`.

Dependencies (Fedora/KDE): `gcc gcc-c++ make flex bison gettext
curl tar git unzip rust cargo mingw64-gcc mingw32-gcc
freetype-devel libX11-devel libXext-devel`. Debian/Ubuntu:
`gcc g++ make flex bison gettext curl tar git unzip cargo
gcc-mingw-w64-x86-64 gcc-mingw-w64-i686 libfreetype-dev libx11-dev
libxext-dev`.

Env knobs: `RUSTYTREE_SIZE=1920x1080`, `RETROBAR=1` (opt-in;
RetroBar XP taskbar not proven yet), `RUSTYTREE_HOME=...`,
`WINEPREFIX=...`.

## Proven / not proven

Proven, real frames, translator-on-Wine 12.0-rc2, Neko local:

- Shell desktop + taskbar + Start (RustyTree logo) + cmd banner
  `Microsoft Windows 10.0.19045` + prompt, session-1 token, same run.
- Open-Shell install + XP Luna Olive Green classic menu paint (above).
- Menu destinations paint, Actions runs 50568945797/50570006972,
  screenshot each in docs/proof/: Pictures, My Computer (C:/Z:
  drives), Control Panel (applets listed), Run dialog, Music
  via Run shell:My Music, Help folder, Recent submenu,
  Shut Down submenu; Shut Down ends the Wine session (host
  untouched). Root fixes in Wine patch: Folder DDE ViewFolder,
  explorer ::{CLSID} root, shell: protocol + Run dialog,
  CMF_DEFAULTONLY default verb, IAppVisibility.
- RSI Launcher 2.19.2 NSIS EXE installs and runs where stock Wine
  fails (differential PASS, `docs/INSTALLER-PROOF-EXE.md`); clean
  installer exit not claimed.
- Wine Notepad and genuine Tiny10 Notepad main + About paint.
- NTsync selected and held in Actions; object/session/token/registry
  probes 5 cycles, fails=0.

Not proven yet, plainly:

- Documents menu click and Settings submenu still do not paint
  a window in Luna style (double-folder item / submenu does not
  expand); shell:Personal destination itself works.
- RetroBar XP taskbar: NOT proven. XP Luna menu paints.
  RetroBar 1.22 needs .NET 10 (Wine bug 59041 breaks .NET 10
  WPF); RetroBar 1.21.32 on .NET 6 + wine-mono + GDI gets past
  IAppVisibility (implemented in shell32) then FailFasts in WPF
  HwndSource.SetLayoutSize, runs 50567900604/50568945797/
  50570006972. Wine explorer taskbar remains.
- Start-button intercept (hooked phase still opens Wine menu;
  `-nohook -open` is the proven path), rich Programs shortcuts,
  guest SAM/LSA/profile truth (Unbound until bound; `user.reg` is a
  test-prefix artifact, never truth), guest desktop/session_complete.

## Credits and licences

GPL-3.0 combined work. Wine LGPL-2.1-or-later, patch-set model:
`patches/NOTICE-WINE.md`, `LICENSES/`. Open-Shell MIT, RetroBar
Apache-2.0, fetched at install time, not vendored. All donor credits:
`donors/CREDITS.md`. Shout-out to Microsoft Windows. No Microsoft
binaries in this repo or release. Dedicated to Oliver Tree.

Creator: Codertherapimuse Jotaro. Director: Mikal.

---

## Legacy runtime notes (older shape, kept for reference)

The text below describes the earlier nanokrnl/Norn runtime shape.
It is not the current unified-shell path above.
# RustyTree

RustyTree is an experimental Linux-hosted runtime for running selected
Windows x64 applications. `nanokrnl` loads PE images, sets up core Windows
process structures, and uses Linux syscall-user-dispatch (SUD) to route a
partial NT syscall surface into the userspace runtime. This is not a full
Windows implementation and does not support WoW64. Its default native
backend is not Wine or a VM; an optional Wine backend is available for
applications the native backend cannot yet run.

## Project map

- The root `orakernel` package contains `nanokrnl`, the PE/TEB/PEB loader,
  the SUD dispatcher, and the hosted object, registry, I/O, window, and
  graphics components.
- `nornnt`, `nornnt-sync`, and `nornnt-mem` provide the Norn core and the
  synchronization and memory adapters used by the runtime. Their dispatch
  integration is in `src/norn.rs`.
- `ourdlls/{ntdll,kernelbase,kernel32}` are Rust-built compatibility
  libraries sharing `ourdlls/common`; they are not Microsoft binaries.
- `dxgkrnl-elf` and `dxgkrnl-stub` are separate graphics components.
- `qt-shell/` is an optional CMake/Qt companion and is outside the Cargo
  workspace.
- `nornnt-llm` is an optional helper/test package, not part of the syscall
  dispatch path.

The package and module map is in [docs/MODULES.md](docs/MODULES.md); the
Cargo dependency graph is in [docs/DEPENDENCY_MAP.md](docs/DEPENDENCY_MAP.md).
These are the current structural references. Some older report documents
still mention the former `rustytree-inspect` CLI; those command references
are not current targets.

## Build and test

The root manifest is the workspace root. From the repository root:

```sh
cargo build --workspace
cargo test --workspace --all-targets
```

### Windows oracle VM

RustyTree can use an existing Windows VM as a read-only registry oracle. The
guest agent must be started inside Windows without changing the VM's disk,
partitions, or host configuration:

```powershell
powershell -ExecutionPolicy Bypass -File tools\oracle-agent.ps1 -Transport vsock -Port 1024
```

For a live VSock round trip, the host session must expose `/dev/vsock` and the
guest must listen on port `1024`. Run:

```sh
tools/oracle-vm.sh vsock <guest-cid> 1024
```

When VSock is unavailable, the same protocol can be proved through an existing
TCP listener:

```sh
tools/oracle-vm.sh tcp <guest-host>:1024
```

The oracle is currently for the `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion`
`ProductName` query. `/dev/vsock` absence means only Unix/TCP transport can be
proven in a Flatpak or other host-device-restricted session.

Run an image with:

```sh
cargo run -p orakernel --bin nanokrnl -- --image /path/to/app.exe \
  [--system32 /path/to/Windows/System32]
```

To launch through the installed Wine runtime instead (Wine manages its own
`wineserver`), select the Wine backend:

```sh
cargo run -p orakernel --bin nanokrnl -- --backend wine \
  --image /path/to/app.exe -- [application arguments]
```

The native backend remains the default. The Wine backend delegates execution
to Wine; it does not yet replace or enhance Wine's server protocol.

## Host windows and runtime learning

Visible Windows HWNDs are presented as host desktop windows. Wayland is
preferred when reachable; X11/Xwayland is used as a fallback. Override
selection with `NANOKRNL_WINDOW_BACKEND=wayland`, `x11` (including Xwayland),
or `auto`.

Each native launch records a per-EXE JSONL profile under
`$XDG_STATE_HOME/orakernel/learned/` (or
`~/.local/state/orakernel/learned/`). Set `NANOKRNL_LEARN_DIR` to choose another
directory. the profile includes trapped syscall observations (including decoded
ProcessMitigationPolicy queries), DllMain entry/results and the NT syscalls
observed during each DllMain, HWND metadata, and which host-window backend
successfully presented content.
Sync and memory Norn state is restored for that same EXE on later launches.
Raw HWNDs and pointers are diagnostic observations only; they are not replayed.
These profiles are readable inputs for later compatibility work, not generated
Rust source or an automatic substitute for implementing missing NT behavior.

Individual subsystem tests are also available as Cargo targets, for example:

```sh
cargo test -p nornnt
cargo test -p nornnt-sync
cargo test -p nornnt-mem
```

## Current limits

The runtime implements a partial, evolving API surface. Source code or a
passing synthetic test does not establish compatibility with a Windows
generation or arbitrary application. The per-generation evidence policy is
described in [docs/COMPATIBILITY_MATRIX.md](docs/COMPATIBILITY_MATRIX.md).

Norn learning hooks still run synchronously in syscall dispatch. This does not
establish that every dispatch path is async-signal-safe.
