# PROJECTNORTH / Janus window-side secure ivshmem Wine-Wayland — REFUTED as one project (2026-12-14)

Relevance: RustyTree membrane = genuine Win10 apps/Explorer
HWND->Wayland surfaces on KDE/KWin, NK headless oracle, Rust
strings/doorbell shared-memory boundary hiding VM entry/exit,
Norns cache knowledge not authority, Win4Wine shell pattern,
gala-os pattern piece only. Relay claimed a Janus/window-side
secure ivshmem Wine-Wayland project (PROJECTNORTH?) could donor
window projection/identity, secure shared-memory boundary, Wine
Wayland driver shape. Container only, never Mikal's PC/VM/host,
nothing installed, no Microsoft binaries, pattern only, defensive
boundary only (vsock UAF/PwnEscape = defensive pattern only).
Cross-links: [GALA-OS-IVSHMEM-DOORBELL-NORNS.md](GALA-OS-IVSHMEM-DOORBELL-NORNS.md),
[WIN4WINE-SHELL.md](WIN4WINE-SHELL.md),
[THOR-WIN4WINE-FEDORA.md](THOR-WIN4WINE-FEDORA.md),
[RUST-VMM-GUESTMEMORY-SECCOMP.md](RUST-VMM-GUESTMEMORY-SECCOMP.md),
[VSOCK-REFCOUNT-DEFENSIVE.md](VSOCK-REFCOUNT-DEFENSIVE.md).
Prior state unchanged: genuine Explorer exits ~20s distinct=1
tray=none, VLC tray Wine-tray only, NK LogonUI/dwm pixels +
Please-wait, container no /dev/kvm/vhost-vsock/ntsync. Nothing
here moves those blockers directly.

## Verdict
**No such combined project found. The relay conflates at least
three separate real projects, none of which is a window-side
secure-ivshmem Wine Wayland driver:**
1. **AZGDO/PROJECTNORTH** — Rust clean-room NT *kernel*
   reimplementation. Zero janus/ivshmem/wayland code hits;
   win32k GUI explicitly out of initial scope.
2. **Ricky182771/Janus** — pre-alpha Shell/Python VFIO VM
   orchestrator aimed at Fedora KDE. Zero ivshmem/wayland/wine/
   looking-glass code hits; guest bridge not implemented.
3. **goktugvatandas/wayseam** (nearest real match, not named
   Janus/PROJECTNORTH) — per-window WGC capture -> 512MiB IVSHMEM
   ring -> GTK4 Wayland presenter on Omarchy/Hyprland. This is
   the only actual "window-side ivshmem" donor found, and it is
   pixel projection, not Wine, not KDE, not secure-boundary
   hardened in our sense.
Do not cite PROJECTNORTH or Janus as ivshmem/Wayland precedent.
Same failure shape as gala<->ivshmem pairing in the gala card
and thor-win4wine in the Thor card: real names, wrong join.

Searches tried 2026-12-14: web `PROJECTNORTH Janus Wine Wayland
ivshmem`, `projectnorth github Janus window`, `"Janus" Wine
Wayland ivshmem window-side secure shared memory`, `github Janus
ivshmem Wayland Wine driver`, `"PROJECTNORTH" AZGDO Janus`,
`"window-side" ivshmem secure Wine Wayland per-window surface`;
GitHub API repo search `projectnorth`, `janus+ivshmem` (0),
`janus+wayland+wine` (0), `"project north"+janus` (0),
`janus+window+ivshmem` (0), `janus+windows+linux+window`
(surfaced Ricky182771/Janus); GitHub code search inside both
repos (below; rate-limited after 4 queries on Janus, clipboard/
tray queries unanswered — README/tree already settle shape).

## 1. AZGDO/PROJECTNORTH — verified, wrong layer
- VERIFIED (GitHub API + README, 2026-12-14):
  https://github.com/AZGDO/PROJECTNORTH — owner AZGDO, created
  2026-12-04, pushed 2026-12-10 (HEAD c399469 "NT-LPC-0023 x64
  LPC message envelope behavioral spec"), 0 stars/forks, 1 open
  issue, ~2.9MB. Language Rust 3,077,268 B + Python 520,499 B.
  License: API SPDX Apache-2.0; README says dual Apache-2.0 OR
  MIT (LICENSE-APACHE + LICENSE-MIT in tree). Pattern/code use
  would still need per-file audit; none taken.
- Architecture (their README): compatibility-first clean-room
  reimplementation of Windows NT kernel, x86-64, Win11 24H2/
  Server 2025 target, UEFI/QEMU bare-metal proof, no_std crates
  (north-core/abi/hal-x64/mm/kernel/boot), black-box evidence
  corpus (`analysis/evidence/NT-*-blackbox-*.json`, hundreds of
  files), behavioral-spec pipeline (analyst extracts facts ->
  spec with provenance -> implementer -> verifier vs Windows),
  fast-decomp as evidence tool only, no leaked source, no
  decompiler-output copying. Status honestly stated: "No
  Windows-compatible kernel services, driver compatibility,
  syscall parity, or performance claim has been demonstrated."
- Window/Wayland/ivshmem: code search janus=0, ivshmem=0,
  wayland=0; wine=56 (references only); win32k=12, and README
  scope table: win32k 1,480 syscalls "explicitly outside the
  initial ntoskrnl scope", out of scope = "win32k GUI, DirectX,
  user-mode Win32 DLLs, shell, applications". No HWND, no
  surface, no tray/taskbar/clipboard/input, no KDE/KWin, no
  Fedora (UEFI bare metal + QEMU), no Wine driver.
- Boundary TCB: ring-0 kernel itself — the inverse of our
  boundary. No guard pages/VolatileSlice/seccomp/hostile-
  descriptor discipline for a shared-memory door; user-memory
  copy validation in boot proof is kernel-internal, not a
  membrane<->NK descriptor protocol.
- Grade vs RustyTree invariants: native HWND->Wayland N/A,
  proxy taskbar identity N/A, SNI tray N/A, supervisor fallback
  N/A, cache-not-authority N/A, timing-bail N/A. Direction
  conflict like gala: clean-room kernel/DLL replacement vs
  genuine DLLs + genuine heart truth. **Window grade: F (absent).
  Pattern grade: B-** for one piece only — black-box behavioral
  spec + evidence corpus with provenance, i.e. how NK traces
  become Norn pattern cards without copying implementation:
  spec keyed by syscall/door, evidence JSON, verifier vs real
  Windows = heart shadow-verify shape. Their honesty framing
  ("not claimed" list) also matches our mode-labelling rule.
  Reject: kernel replacement, clean-room DLL direction,
  fast-decomp-derived anything beyond facts, Win11-24H2 target
  drift (our truth is Win10 genuine build; verify per build).

## 2. Ricky182771/Janus — verified, blueprint shell tooling
- VERIFIED (GitHub API + README/tree, 2026-12-14):
  https://github.com/Ricky182771/Janus — created 2026-01-23,
  pushed 2026-03-14 (0381812, virt-manager console + e1000e),
  5 stars, 1 fork, GPL-3.0, Shell 142,485 B + Python 28,871 B.
  Description claims "VFIO passthrough + Looking Glass + Ghost
  Shell mode ... on Fedora KDE ... early blueprint stage" —
  description is aspiration; README says pre-alpha: host VFIO/KVM
  diagnostics, dry-run-first vfio-pci bind with rollback, libvirt
  VM template/lifecycle, curses TUI, module API scaffolding.
  Explicitly not implemented: guest bridge agent, desktop
  integration layer, end-to-end profile lifecycle.
- Window/Wayland/ivshmem: code search ivshmem=0, wayland=0,
  wine=0, looking-glass=0 (clipboard/tray queries hit GitHub
  rate limit, unanswered; tree has no presenter/agent code, so
  no tray/taskbar/clipboard/input implementation to grade).
  No per-window surfaces, no Wine Wayland driver, no projection
  code — Looking Glass/Ghost Shell are roadmap words only.
- KDE/Fedora x86_64: Fedora KDE named in description only; no
  KWin/Wayland code found, no Fedora run evidence in README.
  VFIO passthrough is dead on Mikal's i7-3770K (VT-d fused off,
  single GTX 1060) — same reject as any passthrough donor.
- Security shape: "glass box", dry-run default, explicit
  --apply + root gating, rollback first-class — good supervisor
  hygiene pattern. BUT templates enable anti-detection defaults
  (KVM hidden state, hypervisor bit disabled): **reject
  outright** — RustyTree is an honest compat layer, no stealth/
  anti-cheat-evasion signals, ever (doctrine: never fake
  identity). GPL-3.0 shell code: pattern only, no copy into
  private core.
- Grade: window/identity/tray/cache/timing invariants all N/A
  (absent). **Window grade: F. Pattern grade: C** for
  dry-run-first + rollback + root-gating in a supervisor that
  mutates host state — our supervisor fallback (KDE never
  blank) already covers the need with stricter rules; Janus
  adds nothing we lack. Reject: VFIO, stealth defaults, sudo
  host mutation flows, blueprint-as-proof.

## 3. wayseam — nearest real window-side ivshmem (grade separately)
- VERIFIED (GitHub API + README at 0dc56cc, crawled 2026-12-14):
  https://github.com/goktugvatandas/wayseam — created
  2026-08-26, pushed 2026-10-19 (Release 0.2.1), 5 stars, 1 fork,
  Python 928,856 B + PowerShell 205,628 + C# 161,577 + QML.
  License: README "MIT — see LICENSE"; API SPDX NOASSERTION
  (custom/nonstandard text) — treat as unverified, pattern only,
  no code copied. Alpha, daily use by author (their claim;
  ~26ms median keypress-to-pixels their measurement, not ours).
  Began as WinPodX fork (ported guest-agent transport/app
  discovery/desktop-entry/container/FreeRDP, provenance file) —
  note WinPodX daemon shape is explicitly not ours.
- Architecture: Win11 guest agent captures each presented
  top-level HWND via Windows Graphics Capture (WGC), publishes
  frames over WSRING2 protocol into 512MiB IVSHMEM-plain device
  (tmpfs file /dev/shm/wayseam/wayseam-ivshmem.bin), host
  per-window GTK4 presenter with own app-id on Hyprland;
  guest desktop geometry mirrors host tiling 1:1 (placement
  reported back, invisible-frame compensation) so guest
  hit-test/z-order matches host view. 1MiB header page = slot
  descriptors + input ring + control state; per-window slot =
  4KiB publication record + double-buffered 3840x2160 BGRA.
  Input ring consumed by 1kHz guest thread; clicks stay on HTTP
  control plane (:8767->8765) because guest hit-tests caption
  vs window-management; clipboard text sync; scroll/Unicode
  keys; cursor drawn in-frame with hotspot + contrast rim.
  Desktop Mode fallback = FreeRDP full desktop. Guest needs
  parsec-vdd virtual display driver + virtio-win IVSHMEM driver,
  manual install; Omarchy/Dockur VM adopted, Hyprland IPC for
  tile geometry; one monitor scale-1 exercised, fractional/
  multi-monitor untested, Mica/Acrylic backdrop capture gap.
- Secure boundary? Partially, and only the first rung:
  "host copies a payload once and validates it with a
  seqlock/generation check" = copy-out-once + torn-write reject,
  matching gala card descriptor discipline in spirit. Absent/
  unstated: guard pages, sparse offered slots, epoch/side-lock,
  rights per slot, descriptor bounds/aggregate caps, seccomp
  worker, hostile-guest fuzz. Flat 512MiB tmpfs arena + header
  descriptors + HTTP control plane = larger TCB than our sparse
  slot table; guest agent is trusted code with display-driver
  ping duties. Our gala/Rust-VMM cards are already ahead here;
  wayseam confirms seqlock+copy-once works at frame rates, it
  does not donor the hardening.
- Identity/tray/taskbar: presenter app-id per window + menu
  entries + bar applet presence dots; no SNI tray bridge, no
  genuine taskbar, no Shell_NotifyIcon hosting, no proxy
  metadata-only identity — identity is the projected window
  itself. Clipboard text only. Input honest (real guest
  hit-test) but HTTP click path is a latency/TCB smell.
- KDE/KWin/Fedora: none. Hyprland IPC + Omarchy (Arch) +
  Quickshell applet; GTK4 presenter could in principle present
  under KWin, but tiling/placement logic is Hyprland-shaped and
  KDE taskbar/SNI integration absent. Fedora x86_64 unproven.
- Grade vs invariants: native HWND->Wayland **violated as
  default** (WGC pixel projection; WGC already dropped as
  core/fallback priority 2026-12-12, membrane/Norn/avgpu is the
  route) — but exactly matches our **projection classification**
  for timing/semantic-bail apps: per-window, identity-bearing,
  desktop hidden, honest fallback mode. Proxy metadata-only
  taskbar: no. SNI tray: no. Supervisor fallback never-blank:
  partial (Desktop Mode FreeRDP switch is explicit, mode-
  labelled — good shape, wrong transport for us). Cache-not-
  authority: N/A (no cache; every frame crosses). Timing:
  16-25ms capture floor stated honestly — projection latency
  is disclosed, not faked; that honesty is adoptable.
  **Projection grade: B (best real per-window ivshmem evidence
  found). Membrane grade: D (wrong layer as default).**

## Other Janus names checked, not donors
- NellInc/Janus (search snippet only, unverified beyond it):
  NT/9x driver translation / binary recompilation, Apache-2.0
  claimed. Kernel-driver translation = blocked class for us
  (network anti-cheat never, no Windows kernel driver into
  Linux host); not window/ivshmem/Wayland. Not pursued.
- Vibra-Ingenn/Janus: Go local-LLM runner, MIT. Irrelevant.
- Level1Techs "Janus/Porthole" (2017-era forum): name suggested
  for ivshmem framebuffer streaming that became Looking Glass
  lineage. Historical naming only, no repo. Looking Glass =
  full-desktop framebuffer projection, already known, not
  per-window identity.

## Highest transferable piece
**wayseam's per-window slot + placement-mirror + explicit mode
fallback, as the projection-class design reference** — slot =
publication record + double-buffered frame, seqlock/generation
copy-once validation, host tile geometry mirrored into guest so
guest routing stays truthful, watcher auto-presents new
top-level windows, Wayseam/Desktop mode switch explicit and
labelled. Transplant the *shape* into our sparse-slot doorbell
design (gala card) for timing/semantic-bail apps only: slots
become offered/rescindable with epoch+rights+guard pages,
control moves off HTTP onto side-locked control socket,
presenter becomes KWin surface with proxy metadata identity +
SNI tray bridge, supervisor fallback stays KDE (never FreeRDP
desktop, never blank). Second: PROJECTNORTH black-box spec/
evidence corpus shape for Norn pattern cards. Third: Janus
dry-run/rollback supervisor hygiene (already covered).

## Rejects
- Any claim PROJECTNORTH/Janus implements window-side, secure
  ivshmem, or Wine Wayland — refuted above, do not relay again.
- WGC capture as core/default; pixel projection as default;
  HTTP guest control plane / WinPodX daemon shape; parsec-vdd
  + manual guest driver installs as membrane requirement;
  Hyprland/Omarchy coupling; flat 512MiB arena without sparse
  slots/guards/epoch; clean-room NT kernel replacement;
  VFIO passthrough (no VT-d on 3770K); anti-detection/stealth
  VM defaults; GPL-3.0 Janus code and NOASSERTION wayseam code
  into private core (pattern only until license read per file).

## Confidence / unresolved
High: PROJECTNORTH exists, is NT-kernel-only, win32k out of
scope, zero janus/ivshmem/wayland hits; Ricky Janus is pre-alpha
VFIO shell tooling, zero ivshmem/wayland/wine/looking-glass
hits, guest bridge unimplemented; wayseam architecture as
README-stated at 0dc56cc. Medium: wayseam performance/alpha
claims (author-measured, not reproduced; container has no
/dev/kvm so no local proof possible or claimed). Unresolved:
Janus clipboard/tray code-search queries rate-limited (tree/
README make implementation implausible, not formally zero);
wayseam LICENSE exact text (NOASSERTION vs MIT claim);
whether relay meant wayseam under a wrong name, or a private/
unindexed repo — if a URL surfaces, re-grade from primary
source, do not backfill this card's verdict. Next exact step if
projection class is pursued: container-only WSRING2-shape slot
table over sealed memfd with hostile-descriptor fuzz (gala card
step 2), presenter stub on KWin protocol only — no WGC, no
guest drivers, no HTTP.
