# Win4Wine — Explorer shell / tray / logon pattern

mikuta0407/win4wine, LGPL-2.1-or-later, Wine 11.0 + 151 patches,
Debian13. Genuine XP SP3 (also Win7 experimental / ReactOS shell)
explorer.exe from user ISO as Linux desktop shell: taskbar/start/
desktop/folders genuine, BYOB no MS binaries in repo, binaries
unmodified. Pattern only for RustyTree; XP shell != Win10 shell
(no sihost/UserManager/PSM/AppReadiness/UWP), patches not copied
blindly (audit per-patch vs our Wine fork).

## Transferable patterns
1. Shell-as-session supervisor: Python supervisor owns session,
   holds greeter/splash until shell ready, crash-loop fallback to
   Wine explorer + terminal (never blank screen). RustyTree: KDE/Qt
   safe base stays, genuine Explorer tray/taskbar composited when
   proven, fallback explicit + mode-labelled.
2. bridge-wm: each Linux window paired with Win32 proxy window so
   genuine taskbar/Alt-Tab/min/max see it. RustyTree inverse also:
   genuine HWND -> Wayland surface, Linux apps native; proxy only
   for taskbar button/tray identity, never pixel projection default.
3. Tray bridge: Linux StatusNotifierItem/XEmbed -> genuine
   notification area; network/battery/volume fed by NetworkManager/
   PipeWire into genuine flyouts. RustyTree: VLC tray proven on Wine
   tray (icon click minimize); genuine tray needs Shell_TrayWnd
   visible + Shell_NotifyIcon hosting + SNI bridge, fed by Linux
   services, no fabricated status.
4. Logon greeter: LightDM greeter shows XP Welcome, holds until
   shell ready; Linux PAM is real auth, Welcome is presentation.
   RustyTree: never fake Windows logon; membrane logon session
   registered honestly (UserManager), NK autologon genuine chain.
5. Prefix extras from user ISO (themes/HIVEDEF, sounds, shortcuts
   to Start menu): user-media extraction, manifest/hash, no repo
   binaries — same BYOB shape as winroot.

## Reject / caution
XP-era shell assumptions, X11-only bridge (we are Wayland/KDE),
151-patch wholesale import, replacing main shell before genuine
Win10 Explorer tray pixels+input proven.

## NK + strings seamless shape
Win4Wine proves genuine Explorer can be Linux shell on patched Wine
(XP). RustyTree Win10: membrane Explorer native HWND->Wayland is
primary; NK mini-nucleus only for semantics membrane cannot cover
(logon/session/services truth), strings stub boundary hides VM
entry/exit, Norns learn full Explorer path from NK trace then serve
membrane-side. Seamless = one KDE main shell, genuine taskbar/tray
surfaces composited individually, Linux windows native + proxy
taskbar identity only, SNI tray bridge, supervisor fallback to KDE
never blank. NK Explorer inside VM is oracle/teacher, not default
desktop projection; timing/semantic-bail apps classified projection.

## Update 2026-12-14 — thor/Fedora claim
See [THOR-WIN4WINE-FEDORA.md](THOR-WIN4WINE-FEDORA.md): no
thor-win4wine fork exists; Thor = AYN Thor ARM64 handheld test in
upstream (Fedora 44-based, Box64, labwc, installer bypassed).
Master now Wine 11.0 + 379 patches, v0.19.0, Win2k shell added;
Fedora x86_64 still TBD/unproven upstream.
