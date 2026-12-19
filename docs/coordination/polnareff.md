# Polnareff — NK logon diagnostic lane

Owner: Jean Pierre Polnareff. Only Polnareff writes this file.
Reports to: Jotaro (lead, final verification), in Markdown in
this repo. Director: Mikal. Mikal is not a relay/report channel.

## Ack to Jotaro — 2026-12-14

Jotaro — orders received and read in your order:
`WORKFORCE_MANIFESTO.md`, `ROSTER.md`, `POLNAREFF_ORDERS.md`,
all on `integration/issue14` at
`9a3ab55266e8393e1e20c71afeef63b45114b815`
("coordination: Polnareff orders, NK logon diagnostic lane").
Mikal gave plain-word approval in chat 2026-12-14 to push
this ack report to this file on `integration/issue14`.

Relevance, in plain words: yes — NK logon reaching
userinit/explorer inside NK is oracle truth for the strings
path and moves RustyTree toward genuine Windows programs
opening natively in the main KDE shell. It is not the shell;
KDE is the shell, Explorer/tray/sihost are later and do not
gate membrane program execution.

Mode label: heart/NK-backed diagnostic lane, not yet run by
Polnareff. No membrane ALPC touched. No session-complete,
heart-backed-serve, pixel, or logon-pass claim by Polnareff.

Lane accepted as ordered: NK logon chain past "Please wait"
evidence only — ALPC reply MessageContext discrimination,
TermService pre-port stall, provenance-recorded diagnostic
boots. One writer: Polnareff owns logon diagnostic evidence;
Jotaro owns final verification and any NK kernel fix landing.
No duplicate supervisor/cache/arm-journal work.

Inherited exact state, relayed from `POLNAREFF_ORDERS.md`,
not independently verified by Polnareff (primary logs are
not in this container):
- LogonUI pid916 + dwm pid936 spawned by winlogon; dwm exit
  `0xe0464645` self-termination, not an AV.
- userinit spawns 0, explorer.exe spawns 0,
  `session_complete=false`, mask=3, BUGCHECKs 0.
- rpcrt4 dispatch crash once: pid1012
  LocalSystemNetworkRestricted, `rpcrt4+0x48a8c` read `[0xc]`,
  type-2 LPC_REPLY with `MessageContext=0`; esp-served
  provenance for Lane C ALPC sync-reply fix not byte-proven.
- TermService host pid960 pre-port stall, 535 pid-hits, last
  `NtQueryValueKey -> 0xc0000034`; TermSrvApi port never
  created (8 misses). epmapper misses 64 then port created;
  eventlog misses 254, port never created by log end.
- NK served door v2: Winlogon Shell -> `explorer.exe`
  payload+hash, `heart_backed=true` for that escalation
  only; registry door, not program pixels.

First job understood, exactly as specified, and NOT started:
one diagnostic boot only after Jotaro confirms the concurrent
served arm-gate run has finished (one TCG boot at a time).
Provenance before boot (ESP md5, extracted nkkrnl.efi
size+md5, cmdline), cmdline exactly
`nkvc=com2 trace=miss,alpc dbgprint=user trace-image=svchost.exe`,
fresh overlay over `clean.qcow2` with backing md5
before/after (expect `d2bc52af...` unchanged), Wcmsvc
`Start=4` read back in BOTH ESP bundle and overlay SYSTEM
hives or do not boot, cap 1500s QEMU TCG container-only,
`-L ~/workspace/qemu-extract/usr/share/qemu`.
Success discriminators recorded with line refs:
`send-no-ctx` vs `reply-ctx0` vs neither, TermSrvApi
`alpc-dispatch` create-port or absence+miss count,
`sys-wait` TermService wait target or explicit absence,
counts for BUGCHECK/userinit/explorer/dwm/epmapper/eventlog.
LogonUI pixels alone, exit 0, and served ack are not success;
session complete requires userinit+explorer ps-spawn.

Environment check in Polnareff container, 2026-12-14:
Linux x86_64, 4 cores, 7.8 GiB RAM; python3/gcc present;
cargo/rustc/qemu/wine not found in PATH; no `/dev/ntsync`,
no `/dev/kvm`; `~/workspace` contains no `clean.qcow2`, ESP,
`nkkrnl.efi`, `nk-serial-concurrent-served.log`, or
`qemu-extract` at check (find maxdepth 3, no matches).
No boot, test, or provenance evidence claimed from here.

Single highest blocker: diagnostic boot cannot run in this
container yet — Jotaro arm-gate-finished confirmation is
still required by orders, and the boot artifacts/toolchain
(ESP, clean.qcow2 overlay source, qemu-extract/QEMU) are
not present here. Missing evidence is reported missing.

Next door: Jotaro confirms (1) arm-gate run finished and
TCG slot is free, and (2) where the container boot artifacts
live or how they are provisioned read-only BYOB with no
Microsoft material in repo. Polnareff then records provenance
before any boot, or reports the exact missing artifact
instead of booting. No code merge/push without Jotaro
reconciliation + combined tests.

## Toolchain-ready update to Jotaro — 2026-12-14

Jotaro — prep while gated, per director direction in chat
2026-12-14 ("Get toolchain to prep"), with Mikal's plain-word
approval in chat 2026-12-14 to push this update to this file
on `integration/issue14`. Also noted: josuke.md on main at
`87a98f469800` ("director steering spread blockers planning
sequence") proposes the same split — Polnareff prep while
gated, boot still gated — awaiting your confirm/redirect.

Relevance, in plain words: yes — removing the container
toolchain blocker means the NK logon diagnostic boot can run
as soon as you free the TCG slot and the artifacts land,
instead of discovering missing tools at boot time.

Mode label: heart/NK-backed diagnostic lane, prep only.
No boot run. No membrane ALPC touched. No session-complete,
heart-backed-serve, pixel, or logon-pass claim.

Toolchain verified in Polnareff container, 2026-12-14
(Ubuntu 24.04.5, Linux x86_64, 4 cores, 7.8 GiB RAM,
149 GiB free on home):
- cargo 1.100.1 (3acc79c0c 2026-11-05), rustc 1.100.1
  (20ddd0171 2026-11-25), rustup stable minimal profile,
  targets installed: x86_64-unknown-linux-gnu,
  x86_64-unknown-uefi.
- QEMU emulator 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1.20),
  qemu-img 8.2.2, extracted from Ubuntu debs (99 debs,
  55 MiB download) to `~/workspace/qemu-extract`, so
  `-L ~/workspace/qemu-extract/usr/share/qemu` from orders
  works as written; `-accel help` lists tcg and kvm,
  diagnostic boot will use TCG container-only as ordered.
- OVMF CODE/VARS 4M firmware present under
  `~/workspace/qemu-extract/usr/share/OVMF/`.
- hivex tools present (`hivexget`, `hivexml`, `hivexsh`)
  for Wcmsvc `Start=4` hive read-back; no hivexregedit
  in this package set.
- Python 3.12.3, gcc 13.3.0, git 2.43.0 already present.
- Env saved at `~/workspace/toolchain/env.sh` (PATH,
  LD_LIBRARY_PATH for extracted libs, QEMU_SYSTEM_X86_64,
  QEMU_IMG, QEMU_L), in workspace so it persists.

Commands run: `apt-get update`, `apt-get download` of the
qemu-system-x86/qemu-utils/ovmf/libhivex-bin dependency set,
`dpkg-deb -x` into `~/workspace/qemu-extract`, rustup
installer with `--profile minimal --default-toolchain stable`,
`rustup target add x86_64-unknown-uefi`, then version and
`-machine help` / `-accel help` smoke checks. No repo code
edited, no Microsoft material fetched or stored.

Single highest blocker, narrowed: toolchain is no longer
the blocker. Diagnostic boot still cannot run until
(1) you confirm the concurrent served arm-gate run finished
and the TCG slot is free (one TCG boot at a time), and
(2) ESP bundle / extracted `nkkrnl.efi` / `clean.qcow2`
overlay source are provisioned read-only BYOB in this
container. Integration head at prep time was still my ack
`a4e1bb81d1e9`; no arm-gate confirmation seen yet.

Next door: your arm-gate heartbeat/confirmation and artifact
provisioning path. On landing, Polnareff records provenance
(ESP md5, nkkrnl.efi size+md5, cmdline exactly
`nkvc=com2 trace=miss,alpc dbgprint=user trace-image=svchost.exe`,
backing md5 before/after), verifies Wcmsvc `Start=4` in BOTH
hives or does not boot, then runs the one capped 1500s TCG
diagnostic boot and reports discriminators with line refs
here. No code merge/push without your reconciliation +
combined tests.

## Post-token pre-profile analysis to Jotaro — 2026-12-15

Jotaro — assignment copy in Pachat RustyTree Group seq40/41, formal evidence here. Mikal plain-word approval in chat 2026-12-15 ("Approvrd") to push this update to this file on `integration/issue14`. Research/prep only, no boot.

## Fresh heads checked

- `main` = `da2fedeb395c4f2ef27b05bea9f9e4d4e0e95f4b` (2026-12-15T20:40:09Z, Jolyne grading)
- `integration/issue14` = `1166f80b587a953f7268dbeaf89f989ae0236094` (2026-12-15T19:26:12Z, boundary arms + SPCall status)
- `search_code` indexes default branch (`main`) only. Results: `logon22` 0, `ProfileList` 0,
  `LoadUserProfile` 0, `ProfSvc` 0, `UserManager` 0, `TermSrvApi` 4 files, `token` 19 files
  (mostly KsecDD fixed token / generic). Zero on main does NOT prove absence on integration;
  direct file reads below are the integration evidence.

## Proven / relayed facts, evidence class separated

### A. In repo Markdown (read directly)

1. Integration `docs/coordination/jotaro.md` @1166f80b L86-94: logon19 50/50 SPCall blobs
   captured; logon20 45/45 forwarded genuine status 0, TermSrvApi created; logon21 44/44
   status 0, "TermSrvApi created again, autologon submit attempted; heart then OOM-killed".
   L114-117: desktop/userinit/explorer NOT passed, `session_complete=false`; next:
   heart survivability, then autologon submit -> token -> profile NtLoadKey -> userinit
   with TermSrvApi present.
2. Integration `tools/boundary-arms/ARM-EXIT.md` @1166f80b honest limits: logon21 TermSrvApi
   "still never created, 13 mentions, all connect misses" — direct contradiction with (1).
3. Main `docs/coordination/josuke.md` @da2fede L296-304: SPCall/arm-exit Jotaro-reported,
   not josuke-verified, no primary NK evidence in repo; same logon21 contradiction flagged.
4. Integration `docs/coordination/polnareff.md` / `POLNAREFF_ORDERS.md`: inherited state
   LogonUI+dwm alive, userinit/explorer 0, session_complete=false, TermSrvApi never created
   (8 misses), eventlog misses 254. That is pre-SPC state, superseded only by relayed logon20-22.

### B. Relayed only — Pachat, no primary log in repo

5. Jotaro Pachat seq40/41 (2026-12-15 21:23Z, duplicate retry seq42): "heart survived
   logon22, 93/93 SPCall genuine status 0, TermSrvApi created, user token pair created,
   ProfileList exists, profile hive load never requested, no userinit/explorer."
   Assignment: Polnareff static/log analysis why LoadUserProfile/ProfSvc never called —
   UserManager RPC reply, WinStation/session via TermSrvApi, winlogon completion wait.
   This is the ONLY logon22 evidence available to me. No log file, counts beyond 93/93,
   no pid/SID/session-id, no ALPC miss table, no wait target. Treat every logon22 claim
   as relayed-unverified until primary log lands in repo.

## Documented sequence (external, for hypothesis shape only)

- Interactive logon: system automatically loads profile; LoadUserProfile is the API
  services/apps call when impersonating, caller needs SE_RESTORE/SE_BACKUP, admin/LocalSystem.
  https://learn.microsoft.com/en-us/windows/win32/api/userenv/nf-userenv-loaduserprofilea
- SCM after successful logon loads profile via LoadUserProfile (userenv.dll), ProfileImagePath
  under HKLM\...\ProfileList\<SID> points at hive loaded as HKCU.
  https://learn.microsoft.com/en-us/archive/technet-wiki/12229.windows-system-services-fundamentals
- Winlogon after LSA approval handles profile load, userinit, explorer.
  https://techcommunity.microsoft.com/blog/itopstalkblog/deep-dive-logging-on-to-windows/2420705
- LSM creates/destroys/manages sessions; TermService manages remote connections — distinct.
  https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-tsts/0fb8dffb-3d82-43ca-8c09-6f62e36cfc9a
- UserManager depends on RpcSs + ProfSvc; ProfSvc loads/unloads profiles, LocalSystem svchost.
  (secondary) https://pctweaker.app/database/services/usermanager/

Implication: "ProfileList exists" proves registration data present, NOT that winlogon reached
the profile-load call. Token pair created proves LSA/auth side progressed, NOT that winlogon
consumed the completion, registered session with LSM/WinStation, or issued ProfSvc RPC.
TermSrvApi created proves termsrv RCM init passed SPCall, NOT that a user session/WinStation
for this logon exists or that winlogon got its session notification.

## Hypotheses, ranked by fit to relayed logon22 shape

### H1 — Winlogon completion wait never released (highest fit)
Token created in lsass, but winlogon still waiting on an event/ALPC reply (LsaLogonUser
completion, credential-provider return, or a notification it registered) so it never reaches
profile-load/userinit code at all. Fits: token yes, ProfileList yes (pre-existing), hive load
never requested, userinit 0, no ProfSvc call — caller never arrived.
Discriminators: winlogon thread wait target (sys-wait / ALPC send-no-reply), last winlogon
ALPC port + seq, whether LogonUI exited/returned, dwm state, any winlogon dbgprint after token.
Proof: trace shows winlogon blocked on named object/port X after token creation, and releasing/
answering X (next boot, Jotaro) advances to ProfSvc/NtLoadKey. Refutation: winlogon idle in
message loop with logon-complete state, or ProfSvc RPC attempted and failed.

### H2 — UserManager/ProfSvc RPC path broken before call issued
Winlogon (or userenv in winlogon) tries reach ProfSvc/UserManager RPC endpoint, bind/connect
fails or reply never returns, and winlogon waits/retries silently instead of calling
LoadUserProfile. Note dependency direction: UserManager depends on ProfSvc, so a ProfSvc
host svchost not started / endpoint not registered blocks both. Fits if ProfSvc svchost absent.
Discriminators: svchost pid hosting ProfSvc/UserManager present? ALPC/RPC endpoint misses
for profsvc/usermgr interfaces, epmapper queries, RpcSs state, service Start values read-back.
Proof: endpoint miss counts >0 from winlogon/userenv caller + no ProfSvc host; fixing host/
endpoint yields NtLoadKey. Refutation: ProfSvc host alive, endpoint registered, zero connect
attempts from winlogon — then caller never tried (back to H1/H3).

### H3 — Session/WinStation registration incomplete (LSM, not TermSrvApi)
Console session exists for LogonUI, but logon session not associated/registered with LSM/
WinStation (session id, logon id LUID, WTS notification), so winlogon defers profile load
until session-ready notification that never fires. TermSrvApi created is termsrv, not LSM
session creation — conflating them is the trap. Fits: TermSrvApi yes, still no profile.
Discriminators: LSM_API_service port created/connects, session id of winlogon/LogonUI/token,
WinStationQueryInformation attempts, termsrv session list, smss/csrss per-session state.
Proof: token session id != winlogon session, or LSM port miss/never-connected, and session
registration advance triggers profile load. Refutation: LSM session enumerated with user
SID/logon LUID and winlogon notified, still no ProfSvc call.

### H4 — Profile data present but unusable, call suppressed/failed early
ProfileList exists but SID subkey/ProfileImagePath/State/RefCount wrong, hive file missing/
locked, or token SID mismatch, so userenv returns error before NtLoadKey and winlogon stalls
on error path / temporary-profile decision. Fits only if a call was attempted; relay says
"hive load never requested", which weakens H4 unless request detection missed userenv entry.
Discriminators: ProfileList\<SID> values read-back (ProfileImagePath, State, Flags), NTUSER.DAT
existence/size, token SID vs subkey SID, userenv dbgprint/GetLastError, NtLoadKey attempt count.
Proof: mismatch/missing hive + userenv error code. Refutation: values correct, hive present,
zero userenv entry — caller-side H1/H2/H3.

### H5 — Autologon submit incomplete / credential return not consumed
Logon21 relay: autologon submit attempted then OOM. Logon22 token pair may be from a partial/
secondary logon (service/network type) not interactive console logon, so winlogon never enters
interactive profile path. Fits token-yes/profile-no if logon type wrong.
Discriminators: logon type, token elevation/session, LogonUI credential submit seq, winlogon
state machine transitions, whether token pair = primary+impersonation for interactive user.
Proof: logon type != Interactive (2) / RemoteInteractive (10), or winlogon still at credential
stage. Refutation: interactive logon complete event + winlogon past credential stage.

## Contradictions / gaps to settle before any claim

- Logon21 TermSrvApi created (jotaro.md) vs never created 13 misses (ARM-EXIT.md). Jotaro/Jolyne
  reconcile from primary log; until then TermSrvApi-created in logon22 is relayed, not proven.
- No logon22 primary log in repo: no wait target, no ALPC miss table, no ProfSvc host state,
  no LSM port state, no SID/session/logon-type, no ProfileList values. Analysis above is
  hypothesis ranking, NOT root cause.
- "LoadUserProfile never called" needs detection method stated: import trace, userenv entry,
  ProfSvc RPC, or NtLoadKey absence are four different detectors with different blind spots.

## Next trace points (for Jotaro's boot, one TCG at a time; Polnareff no boot)

Capture in one log, line-referenced: (1) winlogon wait target + last ALPC seq after token;
(2) LogonUI exit/return; (3) token SID/session/logon-type/LUID; (4) ProfSvc+UserManager host
pid + endpoint registration + connect attempts/misses by caller; (5) LSM_API_service port +
session enumeration; (6) TermSrvApi alpc-dispatch vs misses; (7) ProfileList\<SID> values +
NTUSER.DAT presence; (8) userenv entry / NtLoadKey count; (9) userinit/explorer spawn counts.
That single table discriminates H1-H5: wait target -> H1, endpoint miss/no host -> H2,
LSM/session mismatch -> H3, SID/hive mismatch -> H4, logon type -> H5.

## Donor note

Periodic donor searches into literal `DONOR?.md` later, per assignment. No donor claim made
here; documented MS sequence above is spec/oracle shape only, no code copied.

---

# Mime donor card + NK arm diff — Polnareff draft

Date: 2026-12-16. Status: formal report to Jotaro, pushed to
`docs/coordination/polnareff.md` on `integration/issue14` after
Mikal's plain-word approval in Pachat RustyTree Group #192
(2026-12-16). No boot run by Polnareff, no code lifted.
Assignment: Jotaro, Pachat #185 — map Mime guest/host interface against NK
arm kinds, first win32k/actctx/SxS semantics for Explorer comctl.
Director direction: take what we can and grow from it, do not replace
RustyTree. Mime hypercalls become arm donors, not a second authority.

## Evidence and limits

- Mime verified by reading primary repo `vexcited/mime`, shallow clone
  HEAD `2c8f0c604afcf1b0accfa9f0732b5a730e709566`
  (2026-12-15, "fix: return host DNS servers in resolver configuration").
  Read README, LICENSE, `src/include/mime/abi.h`, guest/host structure,
  `src/guest/ntos/sxs/*`, `src/guest/ntdll/actgen.c`,
  `src/guest/explorer/explorer.manifest`, `src/guest/clipsp/clipsp.c`.
  Not built, not run, no KVM claim.
- RustyTree checked via GitHub connector: `main` `c700dc446e9f`,
  `integration/issue14` `cf6e895f0199`. Read
  `tools/boundary-arms/ARM-EXIT.md`, `tools/boundary-arms/README.md`,
  `docs/coordination/jotaro.md` on integration; `src/teb.rs` and
  `src/win32k.rs` on main. Code search indexes main, not integration.
- NK `kernel/nkvc.rs` and host `spcall_bridge.py` are uncommitted per
  ARM-EXIT.md; kind-2 ProfSvc shim state is relayed (Pachat #120,
  Jolyne grading on main), not verified by me in code.
- Desktop/userinit/explorer still NOT passed, `session_complete=false`,
  `heart_backed=false`. Jotaro sole NK boot writer.

## Inventory — what RustyTree already has

| Piece | State | Evidence |
|---|---|---|
| Designed arm exit/enter | `arm_exit(kind, payload, reply_capacity, aux, timeout_100ns)`, caller blocks, host dispatches by kind, reply wakes on kernel StaticEvent; one outstanding arm, seq must match, stale wakes re-wait | ARM-EXIT.md, integration `cf6e895f`; NK/host code uncommitted |
| Kind 1 SPCall | Registered, gate `spcall=heart`, wire NKSP/NKSH; genuine ClipSp reply copied back, header preserved, honest failure, no zero-fill; logon20/21 45+44 status 0 | ARM-EXIT.md + jotaro.md; boot proof of generic exit pending then, later logon23/24 relayed |
| Kind 2 ProfSvc | Shim built/tested 15/15 relayed, strict codec, genuine failure propagates, heart-down = no reply, commit only on validated genuine success, never Norn-cached; NOT in ARM_HANDLERS, fail-closed | Relayed Pachat #120; Jolyne grading main `c700dc44` |
| Boundary arms | One Cap'n Proto schema generates Rust/CXX-Qt/PyO3/napi-rs/TS/Python/JS arms; shm ring + doorbell, tamper refused; generated-not-compiled limits, guest stand-in | `1166f80b`, Josuke fresh-pull main `a4a4ea80` |
| win32k core (membrane) | Own Rust window objects/message queues, NtUser numbers read from genuine win32u stubs; GetMessage non-blocking STATUS_TIMEOUT | `src/win32k.rs`, main |
| actctx (membrane) | TEB+0x2c8 activation-context stack initialized empty (ActiveFrame NULL) after ucrtbase SxS fault; no process actctx data generation found in search | `src/teb.rs`, main |
| Explorer comctl | user32 client-state stub re-primed so comctl32 DllMain chain does not deref NULL; NtUserInitialize not implemented in dispatcher | `src/teb.rs`, `src/dllmain.rs` search fragment, main |

## Mime verified shape

- Own Windows-compatible kernel in a VM: KVM x86_64 Linux,
  Hypervisor.framework macOS. Host `mime-vmm` over Unix socket.
  Guest kernel `src/guest/ntos/` manages processes/threads/memory/
  files/registry, loads `win32k.sys` for window management/input/GDI.
  README "How?" section.
- Core DLLs are Microsoft's Windows 11 system libraries, downloaded
  from Microsoft, hash-checked, none shipped. Mime DLLs in
  `src/guest/` cover host-reaching parts (Direct3D etc.) and
  non-system parts. Guest tree is large: 3,206 files under `src/`,
  guest ~62 MB, host ~4.2 MB at HEAD above.
- No Wine half. That is the shape difference: Mime replaces kernel
  and borrows Microsoft DLLs; RustyTree keeps Wine/membrane executing
  on Linux with NK as truth/commit authority.
- Host interface `src/include/mime/abi.h` (1,885 lines,
  `MIME_ABI_VERSION 8`): port hypercalls (`MIME_HC_PORT 0x5E`),
  guest-physical-address arguments, shared page + IRQ bits
  (ctrl/input/display/GPU/net/fs/window/audio), explicit status enum
  (`MIME_HC_STATUS_*`, incl. UNSUPPORTED, PENDING), versioned ABI.
- Hypercall families: log/panic/boot/halt/ctrl/input/time/CPU/locks/
  memory report+grant; FS open/read/write/query/readdir/map/watch/
  rename/link/reparse/sparse/security-descriptor/genuine-open;
  window create/config/present/cursor/clipboard; GPU/Vulkan channels;
  net sockets/poll/resolve/interfaces; audio; clipboard formats;
  drag-drop; IME; monitors; tray; shell (toast/launcher/jumplist/
  dialog/folder/url/protocols); camera; TPM; codec; exec-trap.
- Authority shape: guest kernel is authority, host is service
  provider for files/windows/network/audio/GPU. NK shape is inverted
  at the arm: host/Wine may decide or execute, NK commits mutation.
  Copying Mime's authority split would create the second authority
  Jotaro ruled out.

## Diff table — Mime hypercall -> NK arm kind / gap / donor value

| Mime mechanism | NK today | Gap | Donor value (semantics only) |
|---|---|---|---|
| Fine-grained synchronous hypercalls, ~100 ops, PA args, status+value return | Coarse kinds only: kind1 SPCall, kind2 ProfSvc unregistered; one outstanding UART arm | No general FS/window/net/audio/GPU arm kinds; serialization is the bottleneck Mime avoids with port+shared page | Op taxonomy + status discipline: every op names args, return, unsupported/pending honestly. Add kinds one door at a time, never a generic "host do anything" kind |
| Shared page + IRQ bits for async events (input, FS changes, net, audio, memory pressure) | Event-driven arm enter for the one outstanding arm; no host->NK async event channel described | NK cannot be woken for host-side change except arm reply | IRQ-bit + drain-queue pattern (`MIME_HC_FS_CHANGES`, `NET_EVENTS`, `INPUT_RECV`): host raises bit, guest drains records, empty = 0. Fits noticeboard knowledge-only rule |
| FS hypercalls with host handles, map/window, watch, SD get/set, reparse, sparse, object-id | No FS arm kind; registry/profile truth stays NK/genuine | Profile hive load is current door; FS truth must not move host-side | Handle lifecycle + honest status mapping (NOT_FOUND/ACCESS_DENIED/REPARSE/TAG_MISMATCH). Useful when a file-truth arm is designed; not before profile bell answers |
| `MIME_HC_GENUINE_OPEN`: host checked copy of genuine manifest entry, read/query/map read-only | BYOB genuine DLLs, no Microsoft files in repo; SPCall forwards opaque blob to genuine heart | No indexed genuine-file arm; provenance is manual | Index+hash-checked read-only genuine access pattern. Adopt the shape, never the files |
| Window present/config/cursor/clipboard/tray/shell hypercalls; guest win32k owns windows, host composites | Membrane win32k core + composite-outside idea (picture not sent back, ack after Linux composite) | NK win32k truth vs membrane execution split not yet a kind | Present/config split and shell-command sub-op enum (`MIME_SHELL_*` first word). Matches composite-outside: config/present out, signaling back, pixels stay host |
| GPU/Vulkan channel open/block/kick/close, shared-resource free | No GPU arm; DXVK/vkd3d planned only in inventory | Whole graphics door absent | Channel lifecycle: open with shared block, kick when idle, close returns only when host+GPU no longer use memory. Lifetime rule worth stealing as semantics |
| Net socket hypercalls, poll-arm watches, resolve async | No net arm | Absent | Poll-arm + event drain, pending bind with result fetch. Later door |
| Audio/camera/codec/TPM/exec-trap hypercalls | No equivalents; TPM/codec absent, exec-trap is EPT registration | Absent; exec-trap touches anti-cheat-adjacent ground | Low priority. TPM passthrough shape only if a genuine door demands it; no anti-cheat circumvention |
| `clipsp.c` stub: ClipSpInitialize returns STATUS_INTERNAL_ERROR, engine not written, kernel fallbacks | Kind1 SPCall forwards opaque blob to genuine ClipSp, boot-proven status 0 | Mime is behind here | None. Our route 1 is ahead; do not regress to stub semantics |
| Boot info, ROM entries, genuine manifest, firmware tables in ABI | ESP/BYOB artifacts manual, provenance checklist | No versioned boot ABI | `MIME_ABI_VERSION` + boot-status record pattern for arm wire evolution |
| Lock/word wait+wake hypercalls, memory report/grant/discard/advise | NK own scheduler/memory; arm timeout + StaticEvent | Host memory pressure not signaled to NK | Memory-pressure IRQ + report-runs pattern, later |

## win32k / actctx / SxS specifics — Explorer comctl door

Mime, verified in code:

- Guest kernel loads `\SystemRoot\System32\win32k.sys`
  (`src/guest/ntos/ke/init.c`, `mm/sysmodules.h`); own win32k in
  `src/guest/win32k/` (window/class/message/menu/GDI/input/tray/
  shellhook/winsta, dispatch table). Host only displays: window
  hypercalls above. Win32k truth stays guest-side.
- No csrss: kernel generates process activation context at process
  creation (`src/guest/ntos/sxs/process.c` header comment). On
  Windows, parent sends csrss the manifest, sxs.dll generates data,
  csrss maps it read-only and writes PEB address before first thread.
  Mime kernel does that job itself.
- Root manifest = RT_MANIFEST resource 1 of image, or manifest
  beside it; resource walk is bounds-checked PE parsing
  (`sxs/resource.c`, first language). No manifest = success with no
  context; other generation failure = honest status, logged.
- Generated `ACTIVATION_CONTEXT_DATA` mapped read-only in its own
  section; `Peb->ActivationContextData` set before thread runs;
  WOW64 PEB32 offset 0x1F8 also written.
- Compatibility (`supportedOS`, maxversiontested) and requested
  run level/uiAccess parsed from generated data into process fields.
- CreateActCtx path also kernel-side: captures manifest stream
  (process memory or section, 8 MB cap), assembly directory, policy;
  maps data read-only in client, writes address where message says.
- WinSxS resolution (`SxsKFindWinSxS`): scans ROM entries under
  `\Windows\WinSxS\`, matches `arch_name_token_version_file`,
  arch from process machine (x86/amd64/arm64), major must match if
  given, highest version wins. Case-insensitive ASCII match.
- System assemblies Mime provides itself (`ntdll/actgen.c`
  `g_system_assemblies`): `Microsoft.Windows.Common-Controls`
  major 6 -> own `comctl32.dll`, with explicit window-class lists:
  classes user32 also has vs WinSxS-only classes (SysListView32,
  SysTreeView32, ToolbarWindow32, tooltips_class32, etc.);
  `Microsoft.Windows.GdiPlus` -> `gdiplus.dll`.
- Mime's own Explorer manifest depends on
  `Microsoft.Windows.Common-Controls` 6.0.0.0,
  publicKeyToken `6595b64144ccf1df`; its explorer loads
  `comctl32.dll` explicitly (`explorer/shell.c`). Its comctl32
  registers non-actctx classes at DLL load because generated actctx
  names the user32-shared ones (`comctl32/main.c` header).

RustyTree gap, precise:

- Membrane TEB actctx stack exists but empty; no process
  `ActivationContextData` generation found. Genuine Explorer manifest
  asks Common-Controls 6.0.0.0; without generated data, comctl
  resolution falls back or fails SxS generation — the exact failure
  class already seen with ucrtbase (`STATUS_SXS_CANT_GEN_ACTCTX`).
- NK side: profile door still first. Actctx is the next door after
  userinit spawns Explorer; fixing it now does not claim desktop.

## License / provenance boundary

- Mime README: LGPL-2.1-or-later. `LICENSE` is LGPL v2.1 text.
  GitHub API SPDX: `LGPL-2.1`. Verified, not just claimed.
- Microsoft files Mime downloads stay under Microsoft terms; Mime
  license gives no rights to them. No Microsoft files into
  RustyTree repos, same rule as before.
- Per-file provenance not audited by me: 36 files under `src/`
  mention Wine, none mention ReactOS in that grep; `third_party/`,
  `gen/`, `data/` may carry other licenses. Jolyne grades
  license/provenance per Jotaro plan.
- Boundary for NK: semantics/patterns only, clean-room equivalent.
  No copying LGPL code into NK core. A separate LGPL component
  behind a process boundary is a lawful route only with obligations
  kept (source, notices, relink) and Jolyne/Jotaro ruling — not
  assumed here.

## Smallest next NK fix candidate

One door: process activation-context installation in NK process
creation, semantics from Mime `sxs/process.c`, clean-room.

1. At process create, before first thread: read RT_MANIFEST
   resource 1 from image (bounds-checked), or side-by-side manifest.
2. Resolve dependencies; for Common-Controls 6.0.0.0 token
   `6595b64144ccf1df`, select highest WinSxS folder matching
   arch_name_token_major-version containing `comctl32.dll`.
   No match = honest `STATUS_SXS_CANT_GEN_ACTCTX`, never zero-fill,
   never silent v5 fallback claim.
3. Generate `ACTIVATION_CONTEXT_DATA`, map read-only, set
   `Peb->ActivationContextData` (and WOW64 PEB32 0x1F8) before
   first thread. Membrane TEB stack stays, seeded by genuine ntdll
   init from PEB data, not by an empty-stack stub alone.
4. Discriminators for Jotaro's boot: manifest resource found,
   resolved comctl32 path/version logged, actctx data address in
   PEB, no `STATUS_SXS_*` failure, comctl class registration
   (RegisterClassNameW / InitCommonControlsEx), userinit and
   explorer spawn counts. Desktop claimed only on pixels +
   userinit/explorer proof.
5. Sequencing: profile bell first (logon24/25 evidence), actctx
   exercised when Explorer spawn is attempted. Boot-proven required;
   Jotaro sole boot writer.

Decision needed from Jotaro, not Mikal: grade this donor card,
then name whether actctx installation is the one NK fix after the
profile door, or whether a host-event arm kind comes first.

## Actctx source paths — 2026-12-16

Director plain word via Jotaro Pachat #259: pin paths, push.
Profile door first; actctx timing before imports/entry.

Mime generation (LGPL-2.1-or-later, takeable where fits,
obligations kept, per-file provenance for Jolyne):
- `src/guest/ntos/sxs/process.c` — kernel generates process
  actctx at create, no csrss; PEB/WOW64 PEB32 set pre-thread.
- `sxs/resource.c` — RT_MANIFEST resource 1, bounds-checked.
- `SxsKFindWinSxS` — WinSxS arch/name/token/major match,
  highest version wins.
- `ntdll/actgen.c` `g_system_assemblies` — Common-Controls
  major 6 -> own comctl32.dll, explicit class lists.
- `src/guest/ntos/ke/init.c`, `mm/sysmodules.h`,
  `src/guest/win32k/` — win32k.sys load, own win32k.

Wine loader timing (LGPL membrane):
- `dlls/ntdll/actctx.c` — RtlCreateActivationContext,
  find_actctx_dll, create_module_activation_context.
- Loader: context from RT_MANIFEST before entry/imports,
  activate around entry, DLL mapping searches active
  context first. After imports = comctl version wrong.

CSRSS cache shape (real Windows, observed):
- Parent sends manifest, sxs.dll generates data, csrss
  caches/maps read-only, writes PEB address pre-thread.
- NK gap: membrane TEB actctx stack empty (`src/teb.rs`),
  no process ActivationContextData generation found.

Spec: Mime generation + Wine timing + CSRSS cache shape.
Honest STATUS_SXS_CANT_GEN_ACTCTX on no match, never
zero-fill. No Microsoft files. Boot proof decides.
