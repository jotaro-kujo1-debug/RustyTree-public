/* test_appsplit - application splitter membrane proof.
 *
 * One host process. Genuine-shape Nt stubs in a guest exec range
 * trap through windroid-seam; rt_appsplit_route splits per SSN:
 * local routes answered Linux side in this process, guest routes
 * sent over a real TCP loopback channel to guest_answerer (separate
 * process, membrane stand-in for the VM Windows kernel - not a VM).
 * Return values and output buffers remerge into this same caller.
 * Proof bar defined before code (2026-12-23): local exact, guest
 * registry work exact with copy-in/copy-out, translated handle only,
 * unknown SSN and channel-down fail closed exact NTSTATUS, counters
 * exact. */
#define _GNU_SOURCE
#include "rt_appsplit.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

static int g_pass, g_fail;
#define CHECK(name, cond) do { \
    if (cond) { g_pass++; printf("PASS %s\n", name); } \
    else { g_fail++; printf("FAIL %s\n", name); } \
} while (0)

typedef int64_t (*guest_stub_fn)(uint64_t, uint64_t, uint64_t, uint64_t);
__asm__(
    ".globl call_guest_nt\n"
    "call_guest_nt:\n"
    "  mov %r8, %r9\n"
    "  mov %rcx, %r8\n"
    "  mov %rsi, %rcx\n"
    "  jmp *%rdi\n");
extern int64_t call_guest_nt(guest_stub_fn fn, uint64_t a, uint64_t b,
                             uint64_t c, uint64_t d);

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
    const char *port_env = getenv("RT_APPSPLIT_PORT");
    int port = port_env ? atoi(port_env) : 27361;
    printf("host_pid=%ld channel_port=%d\n", (long)getpid(), port);

    int ranges = rt_wdtrap_snapshot_host_ranges();
    printf("host_ranges=%d\n", ranges);
    CHECK("snapshot-host-ranges", ranges > 0);

    uint8_t *guest = mmap(NULL, 4096, PROT_READ | PROT_WRITE | PROT_EXEC,
                          MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    CHECK("guest-range-mmap", guest != MAP_FAILED);
    if (guest == MAP_FAILED) return 1;
    guest_stub_fn nt_time   = make_stub(guest + 0,   RT_SSN_QUERY_SYSTEM_TIME);
    guest_stub_fn nt_pid    = make_stub(guest + 64,  RT_SSN_QUERY_PROCESS_ID);
    guest_stub_fn nt_create = make_stub(guest + 128, RT_SSN_CREATE_KEY);
    guest_stub_fn nt_set    = make_stub(guest + 192, RT_SSN_SET_VALUE_KEY);
    guest_stub_fn nt_query  = make_stub(guest + 256, RT_SSN_QUERY_VALUE_KEY);
    guest_stub_fn nt_close  = make_stub(guest + 320, RT_SSN_CLOSE_KEY);
    guest_stub_fn nt_unk    = make_stub(guest + 384, 0x0999u);

    CHECK("install-trap", rt_wdtrap_install(rt_appsplit_route, NULL) == 0);

    /* Channel down before connect: guest route fails closed exact,
     * host process survives, nothing faked locally. */
    uint64_t host_handle = 0;
    int64_t st = call_guest_nt(nt_create,
        (uint64_t)"Software\\RustyTree\\AppSplit",
        (uint64_t)&host_handle, 0, 0);
    printf("guest_route_channel_down status=0x%llx\n",
           (unsigned long long)st);
    CHECK("channel-down-fail-closed",
          st == RT_STATUS_PIPE_DISCONNECTED && host_handle == 0);

    CHECK("channel-connect", rt_appsplit_connect((uint16_t)port) == 0);

    /* LOCAL route 1: system time answered Linux side. */
    int64_t filetime = 0;
    st = call_guest_nt(nt_time, (uint64_t)&filetime, 0, 0, 0);
    int64_t expect_min =
        ((int64_t)time(NULL) + 11644473600ll - 5) * 10000000ll;
    printf("local_time status=0x%llx filetime=%lld\n",
           (unsigned long long)st, (long long)filetime);
    CHECK("local-time-exact",
          st == RT_STATUS_SUCCESS && filetime > expect_min);

    /* LOCAL route 2: process id is this same host process. */
    int64_t pid_ret = call_guest_nt(nt_pid, 0, 0, 0, 0);
    printf("local_pid ret=%lld host_pid=%ld\n",
           (long long)pid_ret, (long)getpid());
    CHECK("local-pid-same-process", pid_ret == (int64_t)getpid());

    /* GUEST route: create key, caller sees translated handle only. */
    st = call_guest_nt(nt_create,
        (uint64_t)"Software\\RustyTree\\AppSplit",
        (uint64_t)&host_handle, 0, 0);
    printf("guest_create status=0x%llx host_handle=0x%llx\n",
           (unsigned long long)st, (unsigned long long)host_handle);
    CHECK("guest-create-success", st == RT_STATUS_SUCCESS);
    CHECK("host-handle-translated",
          (host_handle & 0xFFFFFFFF00000000ull) == 0 &&
          (host_handle & 0xFFFF0000ull) == 0xA5000000ull);

    /* GUEST route: set value, bytes copy in over the channel. */
    static const char payload[] = "split-remerged";
    rt_set_value_params sp = { "Answer", (const uint8_t *)payload,
                               (uint32_t)sizeof payload };
    st = call_guest_nt(nt_set, host_handle, (uint64_t)&sp, 0, 0);
    printf("guest_set status=0x%llx len=%u\n",
           (unsigned long long)st, sp.data_len);
    CHECK("guest-set-success", st == RT_STATUS_SUCCESS);

    /* GUEST route: query value back, bytes copy out and remerge
     * into this same caller process. */
    char out_buf[64] = {0};
    uint32_t out_len = 0;
    rt_query_value_params qp = { "Answer", (uint8_t *)out_buf,
                                 sizeof out_buf, &out_len };
    st = call_guest_nt(nt_query, host_handle, (uint64_t)&qp, 0, 0);
    printf("guest_query status=0x%llx len=%u value=%s\n",
           (unsigned long long)st, out_len, out_buf);
    CHECK("guest-query-exact",
          st == RT_STATUS_SUCCESS && out_len == sizeof payload &&
          memcmp(out_buf, payload, sizeof payload) == 0);

    /* GUEST route: missing value, honest guest-side NTSTATUS. */
    rt_query_value_params qm = { "NoSuchValue", (uint8_t *)out_buf,
                                 sizeof out_buf, &out_len };
    st = call_guest_nt(nt_query, host_handle, (uint64_t)&qm, 0, 0);
    printf("guest_query_missing status=0x%llx\n",
           (unsigned long long)st);
    CHECK("guest-missing-not-found",
          st == RT_STATUS_OBJECT_NAME_NOT_FOUND);

    /* Unknown SSN: not in route table, fail closed, no fake. */
    st = call_guest_nt(nt_unk, 1, 2, 3, 4);
    printf("unknown_ssn status=0x%llx\n", (unsigned long long)st);
    CHECK("unknown-ssn-not-implemented",
          st == RT_STATUS_NOT_IMPLEMENTED && st != 0);

    /* GUEST route: close through translated handle. */
    st = call_guest_nt(nt_close, host_handle, 0, 0, 0);
    printf("guest_close status=0x%llx\n", (unsigned long long)st);
    CHECK("guest-close-success", st == RT_STATUS_SUCCESS);

    /* Closed translated handle reused: refused host-side exact. */
    st = call_guest_nt(nt_set, host_handle, (uint64_t)&sp, 0, 0);
    printf("closed_handle_reuse status=0x%llx\n",
           (unsigned long long)st);
    CHECK("closed-handle-invalid", st == RT_STATUS_INVALID_HANDLE);

    /* Channel down after close: guest route fails closed again,
     * local route still answered, host process alive. */
    rt_appsplit_channel_close();
    uint64_t h2 = 0;
    st = call_guest_nt(nt_create, (uint64_t)"Software\\RustyTree\\Again",
                       (uint64_t)&h2, 0, 0);
    printf("guest_route_after_close status=0x%llx\n",
           (unsigned long long)st);
    CHECK("channel-closed-fail-closed",
          st == RT_STATUS_PIPE_DISCONNECTED && h2 == 0);
    pid_ret = call_guest_nt(nt_pid, 0, 0, 0, 0);
    CHECK("local-still-works-after-close", pid_ret == (int64_t)getpid());

    rt_appsplit_counters c;
    rt_appsplit_get_counters(&c);
    printf("counters local=%llu guest=%llu guest_failed=%llu "
           "refused=%llu unknown=%llu traps=%llu\n",
           (unsigned long long)c.local, (unsigned long long)c.guest,
           (unsigned long long)c.guest_failed,
           (unsigned long long)c.refused, (unsigned long long)c.unknown,
           (unsigned long long)rt_wdtrap_trap_count());
    /* local: time, pid, pid-after-close = 3
     * guest: create, set, query, query-missing, close = 5
     * guest_failed: before-connect, after-close = 2
     * refused: closed-handle reuse = 1, unknown = 1, traps = 12 */
    CHECK("counters-exact",
          c.local == 3 && c.guest == 5 && c.guest_failed == 2 &&
          c.refused == 1 && c.unknown == 1 &&
          rt_wdtrap_trap_count() == 12);

    printf("test_appsplit PASS=%d FAIL=%d\n", g_pass, g_fail);
    return g_fail ? 1 : 0;
}
