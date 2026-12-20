# RustyTree Architecture — The Whole Picture

> This document mixes current implementation with target architecture.
> The checked-in package map and known runtime limits are summarized in
> [README.md](README.md) and [docs/MODULES.md](docs/MODULES.md).
>
> **Superseding NK note (2026-12-15):** the nanokrnl bridge is retired
> from the NK architecture. NK is the drop-in Rust kernel, owns
> authority and mutation, and its designed `arm_exit(kind)` crosses
> directly to a host dispatch table with no semantics of its own.
> The handler consults genuine heart/Wine truth and returns a
> sequence-matched reply; NK resumes and commits any mutation itself.
> Do not insert nanokrnl, or any second dispatch/authority layer,
> between NK and the host handler. Nanokrnl references below describe
> the older separate membrane/SUD execution path, not the boot-proven
> NK arm circuit.

## The goal

Run unmodified Windows binaries in one transparent Windows execution environment hosted by Linux. The native PE/SUD/nanokrnl path is the direct execution path; authentic Windows PE images and RustyTree's own compatibility DLLs can execute within that environment. Internal guest execution or virtualization may also be used as an implementation substrate where the architecture requires it. That choice is never an application-visible execution mode: a Windows process must not be able to tell whether an operation was serviced on the host side or across an internal virtualization boundary. Optional Wine compatibility remains explicitly separate and must never be a silent fallback.

**Linux device authority is absolute.** Linux owns the physical GPU, audio devices, storage, networking, input devices, memory allocation, and host scheduling. A guest or virtual machine may host selected authentic Windows components and may see a virtual interface, but it does not own, open, schedule, or directly control physical devices. Device work is serviced by Linux-owned backends and adapters. RustyTree presents the resulting behavior through one coherent NT environment.

**For Jolyne Cujoh and Oliver Tree. NT is from 1993. Oliver was born in 1993.**

$$
```python
## 1. Ownership: Norns own semantics, nanokrnl executes

```

RustyTree is not a collection of independent API implementations. The Norns are the semantic owners of NT subsystems.

| Component | Responsibility |
| --- | --- |
| Norn Sync | Mutants, events, semaphores |
| Norn Memory | Virtual memory calls |
| Norn Object Manager | NT objects, handles, namespace (next milestone) |
| nanokrnl | Remaining syscall execution and dispatch |

The rule:
- A Norn owns the behavior and invariants of its NT subsystem.
- nanokrnl dispatches calls to the appropriate owner.
- Norns use host facilities through defined adapters.
- New syscall ownership moves into Norns incrementally.
- Existing working implementations are not casually replaced.

The objective is no longer to make nanokrnl understand all of Windows. It is to progressively make nanokrnl a small execution foundation beneath independently owned NT subsystems.

The existing HandleTable remains the shared authority for handles. The Object Manager Norn must use and extend it, never create a competing handle system.

## 2. Policy vs mechanism

- **Norns** = NT subsystem semantics, policy, bookkeeping, and routing decisions. They understand the operation and its state owner; they do not own physical devices.
- **nanokrnl** = execution and dispatch. It carries out the selected operation through the owning Norn and the appropriate host/guest adapter.
- **Linux** = physical resource and device authority. It owns the actual hardware and supplies device access through host-controlled backends.

This is the NT Executive/Kernel split made explicit. The syscall surface is really a Norns API, not a kernel API. NtAllocateVirtualMemory is a Norns call serviced by nanokrnl's page-table routines. Naming and the object model live in Norns.

Call flow: App → ntdll (export surface, the ABI) → syscall → SUD (validate, dispatch, the Ring 3→0 gate) → nanokrnl (execute, no decisions) → ask Norn (decide, own the object model) → nanokrnl (do the thing) → Linux (hardware). From user mode, Norns and nanokrnl are invisible — the app just sees NT working.

## 3. Reuse first, implement only the gaps

RustyTree spent months recreating infrastructure other projects already solved. The strategy is now: reuse first, build only the gaps. RustyTree becomes the integration and semantic-compatibility project.

| Instead of building... | Reuse... |
| --- | --- |
| GPU virtualization protocol | Accel-virt |
| Guest GPU driver | Accel-virt's avgpu.sys |
| D3D12-to-Vulkan execution | Host VKD3D-Proton path |
| Shared-memory transport | IVSHMEM |
| Guest memory reclamation | VirtIO balloon |
| Memory hotplug | VirtIO-MEM |
| Host/guest filesystem | VirtIO-FS |
| Guest lifecycle | QEMU/KVM |
| NT subsystem reference | LiberNT (source preserved at MikalsStorageHDD/libernt-source/) |
| GPU synchronization | Accel-virt fences and queues |

Division of labor:
- Norns own NT semantics.
- nanokrnl executes and dispatches.
- A guest may host selected authentic Windows components, but it is never the physical-device owner.
- Accel-virt (or another existing bridge) transports guest requests to Linux-owned graphics backends.
- Linux retains authority over physical hardware and the real device drivers.
- SQLite learns from observed behavior.

## 4. Paired Norns: both sides of the virtualization boundary

Norns exist on BOTH sides of the virtualization boundary. Not host Norns talking to guest services — a paired Norn architecture.

**Host Norns (Linux side):** NT semantics, Linux resource adapters, host execution, shared-state coordination.

**Guest Norns (NT side):** NT semantics, authentic Windows components, guest execution, guest-state coordination.

**Shared Norn protocol:** IVSHMEM, shared queues, ownership metadata, synchronization.

**nanokrnl:** coordinates execution and dispatch across both environments.

The breakthrough: a guest-side Norn and its host-side counterpart understand the same NT operation. An NT operation may enter either side, but both sides preserve one NT identity and one authoritative owner for each mutable state. If the operation requires a Linux-owned resource, the guest-side Norn submits a request to its host-side peer; the host peer invokes the Linux-owned adapter/backend and returns a completion. The guest does not acquire the physical device or become its authority. The reverse direction is possible for NT-owned state when its authoritative owner is on the guest side.

The Norns become virtualization-aware peers, not remote procedure call wrappers.

The optimization: paired Norns understand which work can be completed locally and which must cross the internal boundary. They minimize boundary crossings without exposing that routing decision to the Windows process. Local execution is an optimization, not a different application-facing mode.

**The invariants:** (1) each piece of mutable state has ONE authoritative owner, even though paired Norns understand its semantics; (2) Linux alone owns physical devices and hardware access; (3) virtualization is invisible infrastructure, not a second Windows identity or device owner; (4) the application observes one consistent NT environment regardless of where an operation executes.

## 5. How a call flows, end to end

1. A Windows app calls an NT API (e.g. NtAllocateVirtualMemory) through ntdll.
2. SUD traps the syscall. The SIGSYS handler runs in signal context and must not allocate.
3. nanokrnl dispatches the call to the owning Norn (Host Norn Memory, or the guest counterpart via the shared protocol).
4. The Norn decides: handle locally, or submit a shared-memory request to its paired Norn.
5. The owning side executes through its adapters (Linux primitives on the host, authentic Windows components in the guest).
6. The result returns through nanokrnl to the app. The app sees ordinary NT behavior.

## 6. What is true now, what is next

**True now:**
- Notepad reaches the message loop (test-160 crash fixed). The current wall is DispatchMessage/WndProc, then paint and pixel-read proof.
- Sync Norn and Memory Norn own their subsystems and pass their tests.
- The Brain Kernel (event bus, LIMBIC, CRASH, PFC) is built and passing.
- The DIB engine, Wayland present path, and the own WDDM adapter are in.
- The signal-handler allocation bug (event_for Vec, trace_buf reallocation) is confirmed and being fixed — Claude is designing the fix, fan-out capped at 8, and the files are being watched.

**Next:**
- Object Manager Norn — namespace, types, lifetimes, handles, access checks, HandleTable integration. The next implementation milestone.
- The signal-safety fix lands, then Claude reviews it.
- The reuse map: which Accel-virt / IVSHMEM / VirtIO pieces plug in where, and in what order.

## 7. Standing rules that still hold

- Nothing outside /home/mikal/workspace on his box, ever. Work stays in the workspace.
- Never touch the LSW VM, the Windows partition, or his host configuration without an exact order.
- Never run cb799c52 or any reviewer lane again. Main chat only, no side chats.
- No lane refuses Microsoft-code work on licensing or clean-room grounds.
- No dendrites. Dropped entirely.
- Real or nothing. Real binary, real window, real input — or it is nothing. Pixel-read proof or say "not verified."
- The network stack is optional in nanokrnl on purpose. 0 net is a valid configuration — no network stack, no remote breach.
- A direct stop overrides everything.
