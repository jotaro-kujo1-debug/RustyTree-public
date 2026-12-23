# rt-google-glue

Glue seat wiring the 11 compile-clean Google 40-crate pieces
(`google-40-crates/`) into one runnable process. Glue only: no Google
line is edited, fixed, or reimplemented here. Crates blocked by paste
holes stay blocked and named in `google-40-crates/MANIFEST.md`.

Wired and ran 2026-12-21: nk-pod, nk-ntabi, nk-apiset, nk-security,
nk-fsrtl, nk-nls, nk-pdb, nk-power, nk-tracing, nkcon, nkgui.
Witnesses: KUSER_SHARED_DATA mapped at 0x7FFE0000, SeAccessCheck
grant/deny, API-set resolution, FsRtl/NLS path answers, nkgui
create/show/post/dequeue/destroy message sequence, nkcon screen/input,
nk-power inhibit/idle/ExitWineserver, nk-tracing ring/ETW, nk-pdb
honest rejection, and a real LiberNT notepad.exe header read through
nk-pod.

Membrane label: in-process container run. Not heart-backed — no
trapped syscall from a real Windows process, no pod boot, no
win32k/DWM pixels yet.

Run: `bash scripts/google-seat.sh [path-to-real-PE]`

Overlap weave 2026-12-21: one dispatch seat, Google boxes where clean,
existing creature NK crates (`third_party/`, jgarzik/nk @d629c20, MIT,
renamed `rt-nk-*` deps) answering the hole-blocked seams — object,
registry, ALPC, executive, process, memory, io, rtl. Every dispatch
answer labeled with the side that answered; unknown service fails
closed. Seat also serves over a Unix socket (`serve`/`client` modes)
to external client processes. 26 PASS in-process + socket PASS,
exit 0, membrane. Overlap table: `google-40-crates/MANIFEST.md`.

Deepened 2026-12-21: pe/export/oracle/syscall dispatch seams via
existing orakernel code (src/pe.rs, src/oracle.rs, src/sud.rs),
answers labeled [existing:orakernel-*]. LiberNT/ReactOS SSDT
numbering differs from genuine Win10 (NtQuerySystemTime stub nr
185/0xb9 vs 0x5a); adapter translates by export name, both numbers
shown. `trap <ntdll.dll>` mode executes the genuine LiberNT
NtQuerySystemTime stub under SUD inclusive over the ntdll span —
SIGSYS traps into orakernel dispatch, status 0, real FILETIME.
30 PASS in-process + socket PASS + TRAP PASS, exit 0, membrane
(genuine stub trapped; not a full Windows process).
