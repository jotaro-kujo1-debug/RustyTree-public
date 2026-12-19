# thor-win4wine — REFUTED as fork; AYN Thor ARM64 test in upstream win4wine

Cross-link: [WIN4WINE-SHELL.md](WIN4WINE-SHELL.md) (parent card; its
151-patch count is stale — master 2026-12-14: Wine 11.0 + **379
patches**, latest release **v0.19.0**, shells XP/Win2k/Win7/ReactOS).
Container-only pattern card, no code copied, no MS binaries (BYOB ISO).

## Verdict on relayed claim
Relay: "community thor-win4wine fork runs Win7 shell on Fedora
44/ArmadaOS with patched Wine, Box64, labwc, bypassing standard
installer." **Mostly true event, wrong shape: there is no
thor-win4wine fork.** "Thor" is the **AYN Thor handheld** (Snapdragon
8 Gen 2, ARM64). The test is documented in upstream
mikuta0407/win4wine itself. Searches tried 2026-12-14:
`thor-win4wine Fedora Win7 shell`, `"win4wine" fork Fedora labwc
Box64`, `"AYN Thor" win4wine ArmadaOS Fedora 44`, `github win4wine
fork thor`, `"thor-win4wine" OR "win4wine-thor"` — zero repo hits for
a thor fork; every hit resolves to upstream INSTALL.en.md ARM64
section. Known forks/contributors upstream: AshesTom (XP extras,
Arch), tslmy (Box64), youp211 (Win7 English fixes), yuyukkuri
(Win2k PR #14), chrisnew/LunaticOS (C WM). None named thor.

## Verified (primary: upstream repo, crawled 2026-12-14)
- Repo/owner/license: github.com/mikuta0407/win4wine,
  **LGPL-2.1-or-later** (code+patches; `wayland/patches/labwc/`
  GPL-2.0-only, `wayland/patches/wlroots/` MIT). MS files excluded,
  extracted locally from user ISO, binaries unmodified, no
  disassembly (their ground rules).
- Thor test (INSTALL.en.md "ARM64 machines"): AYN Thor, **Fedora 44
  based OS**, Box64 0.4.5, Wayland session, ReactOS + English XP +
  English Win7 shells, repo at **45d7286**. `setup.sh` NOT used:
  prefixes made with `prefix/create.py`, `prefix/reactos.py`,
  `prefix/win7.py`; own launcher ran `session/supervisor.py`;
  labwc built for ARM64 with `wayland/build.sh` versions/patches/
  options; `readiness_timeout=90` (slow under Box64).
- Box64 role: ARM64-only x86-64→ARM translation of the whole Wine
  build, fed copied Debian 13 x86-64 libs (`scripts/box64-wine.sh`,
  wrapper scripts not symlinks). FEX alternative failed: prefix
  lacked syswow64, 32-bit shells didn't run. **Irrelevant on
  x86_64 Ivy Bridge** — native Wine, no translation layer.
- Fedora x86_64: **NOT proven.** README master: "Debian 13 or
  similar (tested on Debian 13; others untested; Ubuntu, Arch and
  Fedora TBD)". Arch: setup.sh installs same packages via pacman,
  untested beyond package step. Fedora work exists only as PRs:
  #12 "setup: Fedora (dnf) support" and yuyukkuri PR #14's
  `scripts/setup-fedora.sh` (Win2k + LightDM) — Win2k shell merged
  upstream, Fedora installer not in master INSTALL. So Fedora-first
  for Mikal = our own packaging work, not a donor-proven path.
  Debian 13 amd64 remains the only installer-proven distro.
- Win7 shell (docs/windows7.md, Japanese): Win7 SP1 x64
  explorer.exe renamed `C:\w7\w7-explorer.exe`, HKLM Winlogon
  Shell=w7-explorer.exe. Core native DLLs: explorerframe, shell32,
  shlwapi, propsys, shdocvw, dui70, duser, profapi, thumbcache,
  linkinfo + shell-only sndvolsso/winbrand/shacct/authui/printui/
  compstui, actxprxy (renamed w7actxprxy), imageres/sud/DeviceCenter
  (resource-only), tray set stobject/batmeter/mmres/SndVol.exe,
  network set pnidui/VAN/netshell/… , Aero msstyles (format 4,
  Wine patch 0113), Common Controls 6 isolated at `C:\w7\comctl32.dll`
  for shell DLLs only (patch 0126; giving it to apps breaks them).
  **No sihost** (Win8+ component, absent) and **no dwm.exe**: Basic
  look, Wine answers "no desktop composition" (patch 0125), no
  Aero glass/thumbnails/Peek. Registry built from WinSxS component
  manifests (`w4w manifests` → .reg), never whole-hive transplant;
  staged sets get own registry files (registry-tray.reg,
  registry-network.reg, registry-devices.reg, registry-settings.reg).
  Win7-specific Wine patches originally 0094–0136, since grown
  (tray/audio/network patches into 03xx range). Tested JP Win7 Pro
  SP1; English via KB2483139 MUI swap, English media untested
  (Thor run used English Win7 shell per INSTALL).
- Session shape: LightDM greeter (per-shell logon screen, PAM real
  auth) → supervisor (now `session/supervisor.c` on master; .py at
  Thor commit) → patched Wine + bridge-wm X11 WM/proxy windows +
  tray bridge `bridge-wm/tray.c`, or Wayland: patched labwc+wlroots
  instead of WM, per-monitor scale, real transparency on Start orb.
  X11 is primary/tested; Wayland "even more experimental". Crash
  fallback: Wine explorer + xterm, never blank. Tray: Linux icons
  into genuine notification area + genuine network/volume/battery
  icons fed by NetworkManager/PipeWire-PulseAudio; Win7 volume icon
  additionally needs Wine Windows Audio service + device-icon
  patches or stobject won't show it.

## Relayed / unverified
- "ArmadaOS": upstream says only "Fedora 44 based OS", does not name
  Armada. Armada is a real Fedora-bootc SteamOS-style distro for AYN
  Thor/Odin (armada-os/armada), so plausible, but **not verified as
  the Thor test OS** from primary source. Do not cite as proven.
- Any Fedora/KDE/KWin run: none found. Thor session was labwc
  Wayland, not Plasma; Armada's KDE desktop was not the shell host.

## Transfer to RustyTree Win10 membrane (Fedora/KDE/Wayland, NK oracle)
Highest transferable piece: **staged native-DLL + manifest-registry
prefix construction decoupled from the installer** — prefix tools +
supervisor run standalone (Thor bypass proves it), each subsystem
(tray/network/devices/settings) staged as file set + own .reg +
Wine service patches, per-process DLL override isolation
(comctl32 pattern). Directly relevant to our tray=none blocker:
genuine tray icons are not just Shell_TrayWnd+Shell_NotifyIcon;
Win7 needed stobject registration + audio service alive + device
icon before volume icon appeared. Win10 analog: audit sihost/
ShellExperienceHost/UserManager staging the same way, subsystem by
subsystem, NK trace as teacher. Second: answering composition
queries to get a Basic shell without dwm — Win10 Explorer is far
more sihost/DWM-coupled than Win7, so expect partial analog only
(never fake DWM/sihost success; honest Basic-mode answers where
genuine code supports them).

Reject / caution:
- labwc as compositor: replaces WM wholesale; cannot run inside
  KDE/KWin Plasma session. Transfer only the requirement list
  (per-output scale, primary-output taskbar, frame/proxy identity,
  orb transparency) to KWin surface compositing; audit
  wayland/patches before assuming protocol needs.
- Box64/FEX, ARM64 libs, readiness_timeout: handheld-only.
- 379-patch wholesale import; XP/Win7 shell assumptions (no
  sihost/PSM/AppReadiness/UWP in Win7 either); LightDM greeter
  replacing SDDM/KDE login; setup.sh sudo/LightDM/Samba/CUPS
  machine mutation — container test only, never Mikal's PC.
- Fedora dnf packaging: unproven upstream; budget our own.

## Confidence / unresolved
High: no thor fork; Thor=AYN Thor upstream test at 45d7286;
license; Win7 DLL/tray/no-dwm shape; Fedora x86 unproven.
Unresolved: exact Thor OS (Armada?); who ran Thor test (tslmy
credited for Box64 generally); Wayland-session tray bridge parity
vs X11 tray.c; PR #12/#14 Fedora installer current status;
whether prefix/*.py bypass still matches master supervisor.c/w4w
(Go) tooling. Next donor step if pursued: container-only audit of
wine/patches tray/shell subset + wayland/labwc patches vs our Wine
fork — pattern audit, no patch import without per-patch review.

Sources:
- https://github.com/mikuta0407/win4wine/blob/master/.github/readme/INSTALL.en.md
- https://github.com/mikuta0407/win4wine/blob/master/.github/readme/README.en.md
- https://github.com/mikuta0407/win4wine/blob/master/docs/windows7.md
- https://github.com/mikuta0407/win4wine/pull/14
