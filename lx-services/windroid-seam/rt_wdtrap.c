/* rt_wdtrap.c - own-code x86_64 port of the winDroid inverted-seccomp
 * trap pattern (MIT, credit in rt_wdtrap.h). See header. */
#define _GNU_SOURCE
#include "rt_wdtrap.h"

#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <ucontext.h>
#include <unistd.h>

#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>

#ifndef AUDIT_ARCH_X86_64
#define AUDIT_ARCH_X86_64 0xC000003E
#endif
#ifndef ARCH_SET_GS
#define ARCH_SET_GS 0x1001
#endif

#define MAX_HOST_RANGES 256

static struct { uint64_t start, end; } g_ranges[MAX_HOST_RANGES];
static int g_range_count = -1;
static rt_trap_handler_fn g_handler;
static void *g_user;
static volatile uint64_t g_traps;
static volatile uint64_t g_refused;

int rt_wdtrap_snapshot_host_ranges(void)
{
    FILE *f = fopen("/proc/self/maps", "r");
    if (!f) return -1;
    g_range_count = 0;
    char line[512];
    while (fgets(line, sizeof line, f)) {
        unsigned long long s, e;
        char perms[8] = {0};
        if (sscanf(line, "%llx-%llx %7s", &s, &e, perms) == 3 &&
            strchr(perms, 'x') && g_range_count < MAX_HOST_RANGES) {
            /* merge with previous if adjacent/overlapping */
            if (g_range_count > 0 && s <= g_ranges[g_range_count - 1].end) {
                if (e > g_ranges[g_range_count - 1].end)
                    g_ranges[g_range_count - 1].end = e;
            } else {
                g_ranges[g_range_count].start = s;
                g_ranges[g_range_count].end = e;
                g_range_count++;
            }
        }
    }
    fclose(f);
    return g_range_count;
}

/* Genuine ntdll x64 stub shape:
 *   4c 8b d1                mov r10, rcx
 *   b8 <ssn:u32>            mov eax, SSN
 *   0f 05                   syscall
 *   c3                      ret
 * On x86_64 SECCOMP_RET_TRAP the signal RIP is past the syscall
 * insn (run-verified: refused trap resumed at the stub ret), so
 * stub base is rip-10 and RIP is left alone. Decode and verify
 * exactly; anything else is refused fail-closed, never guessed. */
static void sigsys_handler(int sig, siginfo_t *info, void *uctx)
{
    (void)sig; (void)info;
    ucontext_t *uc = (ucontext_t *)uctx;
    greg_t *g = uc->uc_mcontext.gregs;
    uint64_t rip = (uint64_t)g[REG_RIP];
    const uint8_t *p = (const uint8_t *)(rip - 10);

    if (!g_handler || rip < 0x10000 ||
        p[0] != 0x4c || p[1] != 0x8b || p[2] != 0xd1 || p[3] != 0xb8 ||
        p[8] != 0x0f || p[9] != 0x05) {
        g_refused++;
        g[REG_RAX] = (greg_t)RT_STATUS_INVALID_PARAMETER;
        return;
    }
    uint32_t ssn;
    memcpy(&ssn, p + 4, 4);
    if ((uint32_t)g[REG_RAX] != ssn) {
        g_refused++;
        g[REG_RAX] = (greg_t)RT_STATUS_INVALID_PARAMETER;
        return;
    }
    rt_trap_frame tf;
    tf.ssn = ssn;
    tf.arg[0] = (uint64_t)g[REG_R10];
    tf.arg[1] = (uint64_t)g[REG_RDX];
    tf.arg[2] = (uint64_t)g[REG_R8];
    tf.arg[3] = (uint64_t)g[REG_R9];
    tf.rip = rip;
    tf.rsp = (uint64_t)g[REG_RSP];
    g_traps++;
    g[REG_RAX] = (greg_t)g_handler(&tf, g_user);
}

int rt_wdtrap_install(rt_trap_handler_fn handler, void *user)
{
    if (!handler || g_range_count <= 0) return -1;
    g_handler = handler;
    g_user = user;

    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_sigaction = sigsys_handler;
    sa.sa_flags = SA_SIGINFO | SA_NODEFER;
    sigemptyset(&sa.sa_mask);
    if (sigaction(SIGSYS, &sa, NULL) != 0) return -1;

    /* BPF: arch must be x86_64 (else ALLOW - not our guest);
     * IP inside any snapshotted host exec range -> ALLOW;
     * everything else -> TRAP. Same inverted shape as donor. */
    struct sock_filter prog[4 + MAX_HOST_RANGES * 6 + 1];
    int n = 0;
    uint32_t off_arch = (uint32_t)offsetof(struct seccomp_data, arch);
    uint32_t off_ip_lo = (uint32_t)offsetof(struct seccomp_data, instruction_pointer);
    uint32_t off_ip_hi = off_ip_lo + 4;

    prog[n++] = (struct sock_filter)BPF_STMT(BPF_LD | BPF_W | BPF_ABS, off_arch);
    prog[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AUDIT_ARCH_X86_64, 1, 0);
    prog[n++] = (struct sock_filter)BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW);

    for (int i = 0; i < g_range_count; i++) {
        uint32_t s_hi = (uint32_t)(g_ranges[i].start >> 32);
        uint32_t s_lo = (uint32_t)g_ranges[i].start;
        uint32_t e_hi = (uint32_t)(g_ranges[i].end >> 32);
        uint32_t e_lo = (uint32_t)g_ranges[i].end;
        if (s_hi != e_hi) return -1; /* fail closed, no partial filter */
        /* if ip_hi != s_hi skip range; if ip_lo < s_lo skip;
         * if ip_lo >= e_lo skip; else ALLOW. Jump offsets are
         * relative to next insn. Range block is 6 insns. */
        prog[n++] = (struct sock_filter)BPF_STMT(BPF_LD | BPF_W | BPF_ABS, off_ip_hi);
        prog[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, s_hi, 0, 4);
        prog[n++] = (struct sock_filter)BPF_STMT(BPF_LD | BPF_W | BPF_ABS, off_ip_lo);
        prog[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JGE | BPF_K, s_lo, 0, 2);
        prog[n++] = (struct sock_filter)BPF_JUMP(BPF_JMP | BPF_JGE | BPF_K, e_lo, 1, 0);
        prog[n++] = (struct sock_filter)BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW);
    }
    prog[n++] = (struct sock_filter)BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_TRAP);

    if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0) return -1;
    struct sock_fprog fprog = { .len = (unsigned short)n, .filter = prog };
    if (syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER,
                SECCOMP_FILTER_FLAG_TSYNC, &fprog) != 0 &&
        prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &fprog) != 0)
        return -1;
    return 0;
}

uint64_t rt_wdtrap_trap_count(void) { return g_traps; }
uint64_t rt_wdtrap_refused_count(void) { return g_refused; }

int rt_wdtrap_set_gs_teb(void *teb)
{
    if (!teb) return -1;
    return (int)syscall(SYS_arch_prctl, ARCH_SET_GS, teb);
}

int rt_wdtrap_clear_gs_teb(void)
{
    return (int)syscall(SYS_arch_prctl, ARCH_SET_GS, 0);
}
