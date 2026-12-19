# ReaFuse card: NK + ntsync + NanoKernel arms (2026-12-13)
Relevance: Windows apps in main Linux shell, active genuine
heart. Pattern only; no NK/ntsync code copied, built, or run.
ALPC untouched. Calculator ignored.

## Cards
- jgarzik/nk @72723f8f MIT (verified): clean-room no_std Rust
  NT kernel+HAL nkkrnl.exe/nkload, drop-in ntoskrnl/hal,
  x86-64+arm64, unmodified Win10 19041-19045 drivers/user
  above kernel boundary, SSDT 471 + shadow 1316, ALPC,
  registry, IRQL/SMP/SEH, oracle-diff vs Win10 19045 VM,
  trapped-import ledger/no-fake-success, zero crates,
  lib/ portable state machines. README not-yet: bare metal,
  full NTFS interactive shell userinit->explorer, hardening.
  Claims upstream, NOT independently verified by running.
- ntsync (GPL kernel/uAPI, donor inventory): local NT sync
  objects local through /dev/ntsync where available.
  Container has no /dev/ntsync; no ioctl has run. Prep only.
- NanoKernel arms (RustyTree own): paired subsystem services
  Wine user <-> Windows user, separate UID/SID, paired NT
  objects/processes/windows/sync, ownership/journal/routing,
  cache known doors, synchronous escalation unknown/state-
  changing. Raw HANDLEs never cross; broker capability IDs.

## Hybrid shape
Membrane (Wine fork, genuine DLLs native, HWND->Wayland,
avgpu D3D->Vulkan) owns latency. Genuine Tiny10 heart owns
truth: registry/COM/services/drivers/identity/activation.
Norns own doors: exact-key cache, shadow promotion vs heart
oracle, demotion on mismatch, journal before signal on
shared objects, broker arbitration.
NK pattern adopted: oracle-diff method, trapped-import
ledger, no-fake-success, portable state-machine lib shape,
paired subsystem service arms (each NT subsystem = paired
membrane arm + heart arm, state machine in between).
NK rejected as heart replacement: would replace genuine NT
truth (Mikal NO, keep heart, 2026-12-12). NK is shrink-
target proof shape only; any future shrink needs semantic-
equivalence proof against genuine heart oracle per door.
ntsync: local-only fast path when device present; shared/
cross-kernel objects stay broker+heart journaled. Absent
device = Wine sync fallback, labelled, never faked.

## Falsifiers
- Door answer differs from heart oracle in shadow -> demote.
- Shared object signalled before journal commit -> defect.
- Raw HANDLE crossing kernels -> defect.
- Fake success (S_OK + null/garbage out) -> defect, OSK
  tabskb wall is the live example.
- Claiming ntsync/vsock/KVM proof without device -> defect;
  container has none of /dev/kvm, /dev/vhost-vsock,
  /dev/ntsync.

## Next exact doors
1. Explorer shell-init chain (run45 in flight at writing):
   taskbar/start/icons real Wayland pixels+input.
2. Sihost second service fd6b/69c0 E_NOTIMPL unpublished.
3. OSK tabskb service query S_OK+null -> E_FAIL.
4. Live-wire DoorCache/Singleflight into membraned knock
   path, measure latency/hit/wake.
