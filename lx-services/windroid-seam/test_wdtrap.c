/* test_wdtrap - membrane proof for the x86_64 inverted-seccomp seam.
 * Guest stub = genuine ntdll shape bytes in a designated guest exec
 * range (mmap after host snapshot). Host syscall from host range must
 * pass untrapped. Unknown SSN fail-closed. GS TEB read exact. */
#define _GNU_SOURCE
#include "rt_wdtrap.h"

#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <unistd.h>

static int g_pass, g_fail;
#define CHECK(name, cond) do { \
    if (cond) { g_pass++; printf("PASS %s\n", name); } \
    else { g_fail++; printf("FAIL %s\n", name); } \
} while (0)

#define SSN_KNOWN   0x0123u
#define SSN_UNKNOWN 0x0999u

static uint32_t seen_ssn;
static uint64_t seen_arg[4];

static int64_t handler(const rt_trap_frame *tf, void *user)
{
    (void)user;
    seen_ssn = tf->ssn;
    memcpy(seen_arg, tf->arg, sizeof seen_arg);
    if (tf->ssn == SSN_KNOWN)
        return (int64_t)(tf->arg[0] + tf->arg[1] + tf->arg[2] + tf->arg[3]);
    return RT_STATUS_NOT_IMPLEMENTED; /* honest, no zero placeholder */
}

typedef int64_t (*guest_stub_fn)(uint64_t, uint64_t, uint64_t, uint64_t);

/* Call a guest stub with NT x64 convention (rcx,rdx,r8,r9), as a
 * genuine DLL caller would. SysV in: rdi=fn rsi=a rdx=b rcx=c r8=d. */
__asm__(
    ".globl call_guest_nt\n"
    "call_guest_nt:\n"
    "  mov %r8, %r9\n"
    "  mov %rcx, %r8\n"
    "  mov %rsi, %rcx\n"
    "  jmp *%rdi\n");
extern int64_t call_guest_nt(guest_stub_fn fn, uint64_t a, uint64_t b,
                             uint64_t c, uint64_t d);

/* Write genuine-shape stub: mov r10,rcx; mov eax,SSN; syscall; ret */
static guest_stub_fn make_stub(uint8_t *dst, uint32_t ssn)
{
    uint8_t code[] = {0x4c,0x8b,0xd1, 0xb8,0,0,0,0, 0x0f,0x05, 0xc3};
    memcpy(code + 4, &ssn, 4);
    memcpy(dst, code, sizeof code);
    __builtin___clear_cache((char *)dst, (char *)dst + sizeof code);
    return (guest_stub_fn)dst;
}

int main(void)
{
    int ranges = rt_wdtrap_snapshot_host_ranges();
    printf("host_ranges=%d\n", ranges);
    CHECK("snapshot-host-ranges", ranges > 0);

    /* Guest exec range mapped AFTER snapshot: not a host range. */
    uint8_t *guest = mmap(NULL, 4096, PROT_READ | PROT_WRITE | PROT_EXEC,
                          MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    CHECK("guest-range-mmap", guest != MAP_FAILED);
    if (guest == MAP_FAILED) return 1;
    guest_stub_fn known = make_stub(guest, SSN_KNOWN);
    guest_stub_fn unknown = make_stub(guest + 64, SSN_UNKNOWN);
    /* GS TEB stub: mov rax, gs:[0x30]; ret  (65 48 8b 04 25 30 00 00 00 c3) */
    uint8_t teb_code[] = {0x65,0x48,0x8b,0x04,0x25,0x30,0x00,0x00,0x00,0xc3};
    memcpy(guest + 128, teb_code, sizeof teb_code);
    __builtin___clear_cache((char *)guest + 128, (char *)guest + 128 + sizeof teb_code);
    typedef void *(*teb_fn)(void);
    teb_fn read_teb_self = (teb_fn)(guest + 128);

    CHECK("install-filter", rt_wdtrap_install(handler, NULL) == 0);

    /* Host-range Linux syscall passes untrapped. */
    uint64_t traps_before = rt_wdtrap_trap_count();
    long pid = syscall(SYS_getpid);
    printf("host_getpid=%ld traps=%llu\n", pid,
           (unsigned long long)rt_wdtrap_trap_count());
    CHECK("host-syscall-untrapped", pid > 0 && pid == (long)getpid() &&
          rt_wdtrap_trap_count() == traps_before);

    /* Guest known SSN traps, args exact, return reaches caller. */
    int64_t r = call_guest_nt(known, 10, 20, 30, 40);
    printf("guest_known ssn=0x%x args=%llu,%llu,%llu,%llu ret=%lld traps=%llu\n",
           seen_ssn,
           (unsigned long long)seen_arg[0], (unsigned long long)seen_arg[1],
           (unsigned long long)seen_arg[2], (unsigned long long)seen_arg[3],
           (long long)r, (unsigned long long)rt_wdtrap_trap_count());
    CHECK("guest-trap-ssn-exact", seen_ssn == SSN_KNOWN);
    CHECK("guest-trap-args-exact",
          seen_arg[0] == 10 && seen_arg[1] == 20 &&
          seen_arg[2] == 30 && seen_arg[3] == 40);
    CHECK("guest-return-exact", r == 100);
    CHECK("guest-trap-counted", rt_wdtrap_trap_count() == traps_before + 1);

    /* Unknown SSN fail-closed honest NTSTATUS, not zero. */
    int64_t r2 = call_guest_nt(unknown, 1, 2, 3, 4);
    printf("guest_unknown ssn=0x%x ret=0x%llx\n", seen_ssn,
           (unsigned long long)r2);
    CHECK("unknown-ssn-not-implemented",
          seen_ssn == SSN_UNKNOWN && r2 == RT_STATUS_NOT_IMPLEMENTED && r2 != 0);

    /* Host still untrapped after guest traps. */
    traps_before = rt_wdtrap_trap_count();
    CHECK("host-after-guest-untrapped",
          syscall(SYS_getpid) == (long)getpid() &&
          rt_wdtrap_trap_count() == traps_before);

    /* GS TEB seam: fake TEB, NtTib.Self at +0x30 points at itself. */
    static uint8_t teb[0x1000] __attribute__((aligned(16)));
    *(void **)(teb + 0x30) = teb;
    CHECK("gs-teb-set", rt_wdtrap_set_gs_teb(teb) == 0);
    void *self = read_teb_self();
    printf("gs_teb_self=%p teb=%p\n", self, (void *)teb);
    CHECK("gs-teb-self-exact", self == (void *)teb);
    CHECK("gs-teb-clear", rt_wdtrap_clear_gs_teb() == 0);

    /* Bad stub shape (bare syscall, no mov eax,SSN) refused exact. */
    uint8_t bad_code[] = {0x0f,0x05,0xc3};
    memcpy(guest + 192, bad_code, sizeof bad_code);
    __builtin___clear_cache((char *)guest + 192, (char *)guest + 195);
    int64_t r3 = call_guest_nt((guest_stub_fn)(guest + 192), 0, 0, 0, 0);
    printf("guest_badshape ret=0x%llx refused=%llu\n",
           (unsigned long long)r3,
           (unsigned long long)rt_wdtrap_refused_count());
    CHECK("bad-shape-refused", r3 == RT_STATUS_INVALID_PARAMETER &&
          rt_wdtrap_refused_count() == 1);

    printf("test_wdtrap PASS=%d FAIL=%d\n", g_pass, g_fail);
    return g_fail ? 1 : 0;
}
