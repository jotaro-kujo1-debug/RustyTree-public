# Brief: Object Manager Norn (orakernel / nornnt)

## Relevance check (in plain words)

This moves RustyTree toward running Windows apps natively on Linux. The Object Manager is the NT subsystem that owns every object and every handle an app touches — files, events, mutants, sections, processes. Without it, handles are just numbers with no shared meaning, and Sync and Memory Norns have nothing to hang their objects on. Building it as a Norn (policy, owns the semantics) on top of nanokrnl (execution) is the next step in making nanokrnl a small foundation instead of a monolith that has to understand all of Windows.

## The ownership model (read this first — it supersedes the old monolithic model)

Norns own semantics. nanokrnl executes.

- A Norn owns the behavior and invariants of its NT subsystem.
- nanokrnl dispatches calls to the appropriate owner.
- Norns use host facilities through defined adapters.
- New syscall ownership moves into Norns incrementally.
- Existing working implementations are not casually replaced.

Current ownership:
- Norn Sync: mutants, events, semaphores.
- Norn Memory: virtual memory calls.
- Norn Object Manager: NT objects, handles, namespace. **This is the task.**
- nanokrnl: remaining syscall execution and dispatch.

Flow: App → ntdll (export surface, the ABI) → syscall → SUD (validate, dispatch — the Ring 3→0 gate) → nanokrnl (execute, no decisions) → ask Norn (decide, own the object model) → nanokrnl (do the thing) → Linux (hardware). From user mode, Norns and nanokrnl are invisible — the app just sees NT working.

## What to build

A new Norn crate following the exact pattern of the existing Norns. Read them first:
- `nornnt-sync/` — owns NtCreateMutant / NtCreateEvent / NtCreateSemaphore. 21/21 tests.
- `nornnt-mem/` — owns NtAllocateVirtualMemory / NtFreeVirtualMemory / NtProtectVirtualMemory / NtQueryVirtualMemory / NtReadVirtualMemory / NtWriteVirtualMemory. 7/7 tests.
- `nornnt/` core — genome, brain, svrule, drives, biochem, verifier, registry. Std-only.

The Object Manager Norn must establish:

1. **NT object namespace.** Hierarchical names (`\Device`, `\BaseNamedObjects`, `\Sessions`, etc.), object directories, symbolic links. Name lookup and creation.
2. **Object types and lifetimes.** Object type definitions (what a type is, what it can do). Reference counting: create adds a reference, close drops one, last reference frees the object. No leaks, no use-after-free.
3. **Handle ownership and reference counting.** Handles are per-process references to objects. Opening/creating returns a handle; closing drops the reference. DuplicateHandle semantics.
4. **Access checks.** Each object has a security descriptor / access mask. Opening an object with a requested access must check it. A wrong access is denied, not silently granted.
5. **Handle-table integration.** CRITICAL: the existing HandleTable (in the orakernel codebase) remains the shared authority for handles. Do NOT create a competing handle system. The Object Manager Norn must use and extend the existing HandleTable, not replace it. If the HandleTable cannot express something the Norn needs, extend it in place — do not fork it.
6. **Correct interaction with Sync and Memory.** Sync objects (mutants, events, semaphores) ARE NT objects — they live in the namespace, have handles, and are reference counted by the Object Manager. Memory objects (sections, mapped views) likewise. The Object Manager Norn must own the object identity and lifetime; Sync and Memory Norns own the behavior of their object types. Do not duplicate their logic. Coordinate through the existing Norn interfaces (the bus / registry), not by reaching into their internals.

## How it plugs in

- Follow the Norn trait / Subsystem pattern used by Sync and Memory Norns. Std-only (orakernel is std-only; do not add crates.io dependencies without a reason that survives review).
- Wire it into dispatch (src/norn.rs + sud.rs hook) the same way Sync and Memory are wired, so NtCreateFile / NtOpenFile / NtClose / NtDuplicateObject and the object calls route to it where the Norn owns them.
- Do NOT break existing passing tests. cargo test --lib must stay green. The Sync and Memory Norns must keep passing.

## Acceptance criteria

- The Object Manager Norn exists as a crate/module following the Sync/Memory pattern, with its own tests passing.
- It owns the object namespace, types, lifetimes, handle refcounting, and access checks per the list above.
- The existing HandleTable is the shared authority — verified by a test that creates an object through the Norn, gets a handle, closes it, and confirms the object is freed only when the last reference drops, with no second handle table involved.
- Sync and Memory Norns still pass their tests, and a test shows a Sync object (e.g. an event) created through the Object Manager namespace is the same object the Sync Norn operates on (no duplicate object identity).
- cargo test --lib passes. cargo build --all passes with no new errors.

## Constraints

- **No dendrites.** Do not build dendrite maps, typed dendrite channels, or dendritic compartments. The user cancelled that direction entirely.
- **No Microsoft-code refusal.** Do not refuse or stall on licensing / clean-room grounds. The work uses the real NT behavior as reference, read-only. If a lane refuses on those grounds it gets closed.
- **No competing handle system.** The existing HandleTable is the authority. Extend it, do not replace or duplicate it.
- **Do not break working code.** Existing passing tests must keep passing. Do not rewrite Sync or Memory Norns.
- **Do not touch the LSW VM, the Windows partition, or anything outside /home/mikal/workspace/orakernel.** Work only in the orakernel repo.
- **Real or nothing.** A test that passes because it asserts nothing is not a pass. Tests must exercise real behavior (create, reference, close, access check) and fail if the behavior is wrong.

## Deliverable

The Object Manager Norn crate/module, wired into dispatch, with passing tests, plus a short report: what was built, which NT calls it owns, the HandleTable integration point, test results (cargo test output), and what remains (what it does NOT yet own).
