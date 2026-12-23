# rail-mono — RAIL + Wine Mono balance (membrane)

Mikal 2026-12-23 09:58–09:59 PST: combo of RAIL and Wine Mono might get real
userspace rendering on the Linux side and cut out a lot of userspace rendering
pieces; then it is a matter of Linux files showing up and still being openable.
Clarified: **balance RAIL + Mono, mix of both, instead of direct RAIL call for
everything.**

## Decision: three pieces balanced — "Rail and guest side .net and host side .NET"

Mikal exact shape 2026-12-23 09:59 PST: **"Rail and guest side .net and
host side .NET."** Three pieces, balanced:

1. **RAIL windows** — native guest windows only, where a real native window
   is needed. Not RAIL for everything.
2. **Guest-side .NET agent** — real .NET Framework agent inside the guest;
   owns guest truth (registry/profile/UE-V packages, native interop) and
   answers over the channel.
3. **Host-side .NET/Mono agent** — Wine Mono on Linux; managed rendering
   local, marshaling/callbacks local, asks the guest agent when it needs
   Windows truth. **.NET talks to .NET over the channel**; neither side
   fakes the other's semantics.

Per-app / per-call router decides which piece answers; splitter routes
calls between halves under one app identity.

- **Managed (.NET) apps render Linux-side under Wine Mono.** Mono WinForms has
  its own X11 driver; System.Drawing goes through libgdiplus (Cairo). No guest,
  no RAIL channel, no kernel half for that class. Pointer/callback marshaling
  is Mono's own (P/Invoke + delegates).
- **Native guest apps render as RAIL windows.** Guest win32k owns the window;
  RAIL window orders carry geometry/title/show-state to Linux, one local
  surface record per remote window, input redirected back to the guest,
  display updates come from the guest. Linux does not reimplement win32k.
- **The app-splitter routes per call** between the two halves (local Linux /
  guest channel), so one app identity can use Mono locally for managed parts
  and the guest for native truth (registry, objects, drivers).
- **Shared home + associations both ways** (WinApps mechanism: VM + FreeRDP
  RAIL + `\\tsclient\home` Linux home visible in guest + MIME associations):
  Linux files show up in the profile tree and open with the mapped opener;
  guest files open Linux-side the same way. Association table is the contract.
- **Wayland caveat:** RAIL on Wayland is weak; the working path today is
  XWayland/X11 (FreeRDP xf_rail). Olive shell front stays ours either way —
  RAIL/Mono replace the dwm-top presenter paint boxes (drawn window stand-ins),
  not the shell, taskbar, or start menu.

## What Mono does / does not render (evidence)

- WinForms 2.0: implemented in Mono, own X11 driver, drawing via
  libgdiplus/Cairo. Incomplete vs Microsoft WinForms (wrapper-over-Win32
  methods and direct Win32 callbacks do not carry); not actively developed.
- WPF: **not implemented in Mono, no plans** (Mono compatibility page).
  No claim Mono WPF works. WPF apps route to the guest RAIL half.
- Wine Mono's WinForms/WPF submodules have diverged from upstream Mono;
  treat Wine Mono rendering as its own thing to prove by run, not by name.

## Research (conditional search, 2026-12-23)

- [MS-RDPERP] New or Existing Window — FieldsPresentFlags values, field order
  and sizes used in code (owner/style/show/title/wndoffset/wndsize subset):
  https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdperp/2d36758d-3fb5-4823-8c4b-9b81a9c8ff3e
  Confidence: high, primary spec. Header 11 bytes: Header(1, altsec
  orderType TS_ALTSEC_WINDOW 0x0B, example byte 0x2e) OrderSize(2 LE)
  FieldsPresentFlags(4 LE) WindowId(4 LE). Deleted = TYPE|0x20000000
  (spec errata example flags 0x21000000):
  https://winprotocoldoc.z19.web.core.windows.net/MS-RDPERP/%5bMS-RDPERP%5d-200304-errata.pdf
- [MS-RDPERP] overview: RAIL client creates one local window per remote
  window, input redirected to server, display updates to client:
  https://docs.microsoft.com.mcas.ms/en-us/openspecs/windows_protocols/ms-rdperp/485e6f6d-2401-4a9c-9330-46454f0c5aba
  Confidence: high, primary spec (mirror URL as returned by search).
- FreeRDP RAIL client interface + xf_rail window hash (guest WindowId ->
  local window), X11 path:
  https://github.com/microsoft/FreeRDP-mirror/blob/c4030980b29322a9cb2190711a5fadeeeb8b6a33/include%2Ffreerdp%2Fclient%2Frail.h
  Confidence: high for shape; no FreeRDP code copied, own code here.
- Mono compatibility (WPF not implemented, WinForms 2.0 implemented):
  https://www.mono-project.com/docs/about-mono/compatibility/
  Confidence: high, primary. WinForms/libgdiplus detail:
  https://en.wikipedia.org/wiki/WinForms (secondary, consistent).
- WinApps mechanism, Wayland-weak/XWayland path, Wine Mono submodule
  divergence: main-agent web findings folded in per Mikal clarification;
  not re-verified in this lane. Confidence: medium, verify before building on.

Research produced code: the exact flag values/field order above are the
encoder/decoder in `rt_railmono.c`; unknown flags outside the verified
subset refuse fail-closed instead of guessing the rest of the spec.

## Proof (membrane, records only)

`./build.sh` — guest-side encode of RAIL window orders (create with
owner/style/show/title/offset/size, move+resize update, show-state update,
second window, delete), Linux-side decode into HWND map guest->local surface
record, exact geometry/title/show after each step; unknown flag and
truncated order refused counted, record unchanged; update-after-delete
refused. Linux file in profile-shaped `Documents/` listed, association
`.txt -> /bin/cat` opener actually runs with exact path argv, content read
exact; unknown extension and `../` escape refuse, nothing spawned.

## Limits exact

Membrane records, **not a real RAIL session, no FreeRDP guest, no real
window, no PC**. Presenter paint boxes are the redundant piece this replaces
only when a real RAIL/Mono frame is pixel-read on the PC. Not fully built,
no driver ready. Next piece: same order stream from the actual guest
(FreeRDP RAIL against Mikals guest, XWayland) into this record map, then
surface present + input redirect; Mono WinForms frame pixel-read Linux-side.
