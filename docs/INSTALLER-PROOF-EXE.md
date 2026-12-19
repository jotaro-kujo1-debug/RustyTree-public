# Installer differential proof — EXE, not MSI

Fixture: RSI Launcher-Setup-2.19.2.exe (Star Citizen launcher,
NSIS Electron EXE, 362,326,280 bytes,
sha256 2eb2beb4c1145fa9f5a9bdf69abfff384ae30472b3085ce494ce14db63a4dcc9,
official install.robertsspaceindustries.com CDN, fetched on runner
only, never committed). Annoying launcher class, no anti-cheat in
the launcher. User order 2026-12-19: installer proof EXE, not MSI.

Harness: scripts/installer-differential.sh via
.github/workflows/exe-installer-differential.yml on public Actions
(private repo Actions billing-blocked; container seccomp SIGSYS-kills
32-bit installer stubs locally, Actions allows 32-bit).
Lane A stock Wine (Ubuntu wine32+wine64), lane B translator-on-Wine
12.0-rc2 wow64 + RustyTree patch (Neko local, not heart-backed),
wineserver authority seat unchanged. Args: /S. Marker:
Program Files/Roberts Space Industries/RSI Launcher/RSI Launcher.exe.
Run smoke: RSI Launcher.exe --no-sandbox --disable-gpu, 45s,
alive-at-timeout (124) = GUI launcher running.

## First run 50542766727 — NOT_PROVEN, exact blocker found

lane_A_exit=2 lane_B_exit=2, marker=no both.
electron-builder NSIS script checks/kills a running app via
PowerShell `Get-CimInstance Win32_Process ... StartsWith(...)`.
Wine powershell.exe stub returned 0 unconditionally, so setup
believed the launcher was already running, kill attempts also
"succeeded", abort exit 2.

## Fix

programs/powershell/main.c in patches/wine-12.0-rc2-nkom.patch:
real Win32_Process path check/kill semantics (Toolhelp snapshot +
QueryFullProcessImageNameW prefix match; check exits 0 found /
1 not found, Stop-Process pipeline terminates matches).
Verified locally x64: not-running path exit=1, C:\windows exit=0.
LGPL-2.1-or-later, NOTICE-WINE.md updated.

## Proof runs

50548717229 and 50550089885 (job success, artifact
exe-installer-differential-50550089885):
lane_A_exit=2 lane_B_exit=124 lane_A_marker=no lane_B_marker=yes
lane_A_run=skipped lane_B_run=124
differential=PASS stock-fail translator-install-run

Caveat, plain: lane B installer process itself hit the timeout
(420s, then 600s) after installing — marker present and the
auto-launched launcher alive in the install log, then the separate
run smoke alive 45s (Electron notification log timestamps in
lane-B-run.log). Install+run proven; clean installer exit not
claimed. Stock lane fails fast exit 2, no marker.
