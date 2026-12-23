/* rt_wdtrap - x86_64 inverted-seccomp trap seam.
 *
 * Pattern credit: winDroid (LemonFan-maker/winDroid, MIT License,
 * Copyright (c) 2026 winDroid Contributors) src/trap/trap_arm64.cpp -
 * snapshot host exec ranges, BPF instruction_pointer check, host IP
 * SECCOMP_RET_ALLOW, guest IP SECCOMP_RET_TRAP, SIGSYS handler decodes
 * SSN from the stub instruction bytes. This file is own code for the
 * x86_64 seam (AUDIT_ARCH_X86_64, mov eax,SSN; syscall stub shape,
 * GS-based TEB), no donor code copied.
 *
 * Relevance: RustyTree one root/session/shell/profile, genuine DLLs
 * native on Linux. If this trap ports, ordinary apps may not need the
 * NK guest mediator/seat/driver. Membrane seam only.
 */
#ifndef RT_WDTRAP_H
#define RT_WDTRAP_H

#include <stdint.h>
#include <stddef.h>

/* NTSTATUS values returned to the guest caller in RAX. */
#define RT_STATUS_SUCCESS            ((int64_t)0x00000000)
#define RT_STATUS_NOT_IMPLEMENTED    ((int64_t)(int32_t)0xC0000002)
#define RT_STATUS_INVALID_PARAMETER  ((int64_t)(int32_t)0xC000000D)

typedef struct rt_trap_frame {
    uint32_t ssn;        /* decoded from stub bytes, cross-checked vs RAX */
    uint64_t arg[4];     /* NT x64: r10, rdx, r8, r9 */
    uint64_t rip;        /* guest RIP at the syscall instruction */
    uint64_t rsp;
} rt_trap_frame;

/* Host handler: return value is placed in guest RAX verbatim.
 * Return an NTSTATUS (sign-extended) for status-style services. */
typedef int64_t (*rt_trap_handler_fn)(const rt_trap_frame *tf, void *user);

/* Snapshot current host exec ranges from /proc/self/maps. Must be
 * called before any guest exec range is mapped, and before install.
 * Returns number of ranges, or -1 on failure. */
int rt_wdtrap_snapshot_host_ranges(void);

/* Install SIGSYS handler + inverted seccomp filter.
 * Fail-closed: returns -1 and installs nothing usable if ranges were
 * not snapshotted or the filter cannot be installed. */
int rt_wdtrap_install(rt_trap_handler_fn handler, void *user);

/* Number of guest traps dispatched so far. */
uint64_t rt_wdtrap_trap_count(void);

/* Number of traps refused for stub-shape/SSN mismatch (fail-closed). */
uint64_t rt_wdtrap_refused_count(void);

/* GS TEB seam: Windows x64 TEB is GS-based (NtTib.Self at GS:0x30);
 * Linux x86_64 host TLS is FS-based, GS is free. Set GS base to a
 * caller-owned TEB buffer for guest entry, restore after.
 * Returns 0 on success, -1 on failure (GS left unchanged attempt). */
int rt_wdtrap_set_gs_teb(void *teb);
int rt_wdtrap_clear_gs_teb(void);

#endif
