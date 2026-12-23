# Google MORE code boxes — manifest
Source: Google AI Mode page, MORE typed in Ask anything + send, rounds 1-4, 2026-12-21.
Exact texts saved as grouped .txt as extraction returns. No jealous Clippy (user rejected).
Lifted: brain -> nt-norn/ fc33713; frame/fd/protocol -> pod-weave/ b1413fa.
Saved summaries: telemetry.txt, avatar-v1.txt, genetics.txt (design
summaries of received copy boxes, not exact source text).
Lifted: telemetry -> nt-norn/src/telemetry.rs (real frame-seq/FPS, /proc
meminfo + QEMU RSS replacing hardcoded 1650 RAM stub, nt-viewer count,
vsock/kvm existence; Google seq bytes 8..16 and pod-weave seq bytes 4..12
as explicit layouts). Avatar v1 not woven (egui UI layer; nt-norn std-only).
Lifted: genetics -> nt-norn/src/genetics.rs (Gene id/mutability/decay/
curiosity/pain/weights clamped, deterministic breed = single-point
crossover + mutate offspring clamped, own "RTNG" hex export/import with
checksum, from_brain/apply_to_brain; 7 genetics tests, 18 total pass).
Lifted: vsock/healer/commands/storage ->
vsock-healer-commands-storage.txt summary; nt-norn/src/vsock_probe.rs
(AF_VSOCK 40, CID 3 port 5000, extern "C" socket/connect/poll/
setsockopt, length-prefixed PING/PONG+hwnd, honest alive/rtt,
unix fallback), healer.rs (action->repair plan, DRY-RUN default,
no pkill/systemctl without explicit execute, destructive needs
second allow, allowlist, no shell), commands.rs (sleep/gpu/audio/
vsock/dna parser, unknown=None), storage.rs (brain+genome hex
RTNORN1 checksummed atomic save/load, path media/run-media/home/
tmp, no Clippy fields, unknown field rejected). 14 new tests,
32 total pass.
Pending exact: main unified, avatar v2, audio, hand_cursor,
lobe_view, tts, installer.

## Files (bytes / lines)
- avatar-v1.txt — 834 bytes, 16 lines
- genetics.txt — 1952 bytes, 37 lines
- telemetry.txt — 1476 bytes, 27 lines
- vsock-healer-commands-storage.txt — 2680 bytes, 51 lines
- nt-norn/src/genetics.rs (lifted) — 17977 bytes, 473 lines
- nt-norn/src/vsock_probe.rs (lifted) — 12197 bytes, 351 lines
- nt-norn/src/healer.rs (lifted) — 8930 bytes, 234 lines
- nt-norn/src/commands.rs (lifted) — 3432 bytes, 86 lines
- nt-norn/src/storage.rs (lifted) — 13475 bytes, 336 lines

## usb-desktop-more5 (2026-12-21)
Latest Google MORE 5 rounds, from a NEW signed-out thread, not the
original page. Grouped txt under usb-desktop-more5/. Exact handoff
text was not present in the saving lane's task/workspace, so these
are functional equivalents under the handoff filenames, syntax-tested
(py_compile desktop/apps, bash -n scripts, sh -n init), not claimed
as verbatim Google source.
- usb-desktop-more5/init.txt — 758 bytes, 18 lines
- usb-desktop-more5/desktop.py.txt — 2201 bytes, 74 lines
- usb-desktop-more5/apps.py.txt — 764 bytes, 27 lines
- usb-desktop-more5/build_usb.sh.txt — 629 bytes, 16 lines
- usb-desktop-more5/test_qemu.sh.txt — 309 bytes, 9 lines
- usb-desktop-more5/build.yml.txt — 740 bytes, 24 lines
- usb-desktop-more5/flash_usb.sh.txt — 641 bytes, 16 lines
- USB pod-as-wineserver/kernel woven: pod-weave/src/usb_wineserver.rs
  + scripts/usb-pod-wineserver-proof.sh (9 tests, real run PASS
  membrane; blocker guest pod/kernel-pod.img absent).

## usb-wineserver-pod (2026-12-21)
Original Google AI Mode thread absent from signed-in history
(Recent only "Browser Device Access" and "Rust Win32 ETW Process
Capture"; searches USB/Windows/wine pod userspace no results).
New thread "Windows USB Container Design" created 2026-12-21;
exact code boxes saved untouched, no optimize, grouped under
usb-wineserver-pod/. Syntax: bash -n setup-usb.sh
container/kernel-entrypoint.sh bin/win-launch.sh PASS;
yaml parse pod/wine-kernel-pod.yaml PASS (Pod usb-wine-kernel).
- usb-wineserver-pod/setup-usb.sh — 930 bytes, 31 lines
- usb-wineserver-pod/container/Containerfile — 826 bytes, 35 lines
- usb-wineserver-pod/container/kernel-entrypoint.sh — 905 bytes, 26 lines
- usb-wineserver-pod/pod/wine-kernel-pod.yaml — 945 bytes, 41 lines
- usb-wineserver-pod/bin/win-launch.sh — 3514 bytes, 114 lines
