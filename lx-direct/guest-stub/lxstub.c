/*
 * lxstub - guest stub for host-as-LXSS (lx-direct ring protocol v2).
 *
 * The Windows/LiberNT guest thinks the Linux host is its LXSS/LXCore
 * provider. This user-mode stub is the guest side of that illusion:
 * it maps the shared ring, asks the host seat registry/event
 * questions, and answers the seat's reverse NT questions with the
 * real guest identity (RtlGetVersion on Windows).
 *
 * Ring layout is lx-direct/src/lib.rs, byte for byte:
 *   header 4096: magic u64 "LXDIRECT", version u32=2, req_head,
 *   reply_head, seat_ready, rev_req_head, rev_reply_head (u32 each)
 *   then 64 req slots, 64 reply slots, 64 reverse-req slots,
 *   64 reverse-reply slots; slot = seq u64, kind u32, len u32,
 *   payload[240] inline.
 *
 * In the pod the ring file becomes an ivshmem device mapping, same
 * layout. Kernel-driver form comes later; this stub proves the
 * guest side speaks the protocol. Membrane.
 *
 * Doorbell: Linux build uses the same futex words as the seat.
 * Windows user mode has no futex on a shared file mapping
 * (WaitOnAddress is process-local), so the Windows build polls the
 * head words with Sleep(1) under a bounded deadline. Polling is
 * named honestly; the kernel form gets a real doorbell interrupt.
 *
 * Bounded waits everywhere, fail closed, plain output.
 * Exit 0 ok, 1 failure, 2 usage.
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdatomic.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <errno.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/utsname.h>
#include <time.h>
#include <unistd.h>
#include <linux/futex.h>
#endif

#define LX_MAGIC 0x4c58444952454354ULL /* "LXDIRECT" */
#define LX_VERSION 2u
#define SLOT_COUNT 64u
#define SLOT_SIZE 256u
#define DATA_MAX 240u
#define HEADER_SIZE 4096u
#define SHM_SIZE (HEADER_SIZE + 4u * SLOT_COUNT * SLOT_SIZE)

#define OFF_MAGIC 0u
#define OFF_VERSION 8u
#define OFF_REQ_HEAD 16u
#define OFF_REPLY_HEAD 20u
#define OFF_SEAT_READY 24u
#define OFF_REV_REQ_HEAD 28u
#define OFF_REV_REPLY_HEAD 32u
#define OFF_REQ_SLOTS HEADER_SIZE
#define OFF_REPLY_SLOTS (HEADER_SIZE + SLOT_COUNT * SLOT_SIZE)
#define OFF_REV_REQ_SLOTS (HEADER_SIZE + 2u * SLOT_COUNT * SLOT_SIZE)
#define OFF_REV_REPLY_SLOTS (HEADER_SIZE + 3u * SLOT_COUNT * SLOT_SIZE)

#define SVC_REG_QUERY 1u
#define SVC_REG_SET 2u
#define SVC_EVENT_SIGNAL 3u
#define SVC_EVENT_WAIT_CHECK 4u
#define SVC_CREATE_PROCESS 5u /* exe NUL cwd NUL args; reply pid=<n> */
#define REV_NT_QUERY_VERSION 101u

#define STATUS_OK 0
#define STATUS_NOT_IMPLEMENTED ((int32_t)0xC0000002u)
#define WAIT_TIMEOUT_STATUS 258

#define CALL_TIMEOUT_MS 2000u
#define OPEN_TIMEOUT_MS 2000u

static uint8_t *g_ring;

static atomic_uint *word_at(uint32_t off)
{
    return (atomic_uint *)(g_ring + off);
}

static uint32_t load_word(uint32_t off)
{
    return atomic_load_explicit(word_at(off), memory_order_acquire);
}

static void store_word(uint32_t off, uint32_t v)
{
    atomic_store_explicit(word_at(off), v, memory_order_release);
}

static uint64_t now_ms(void)
{
#ifdef _WIN32
    return (uint64_t)GetTickCount64();
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000u + (uint64_t)ts.tv_nsec / 1000000u;
#endif
}

static void sleep_ms(uint32_t ms)
{
#ifdef _WIN32
    Sleep(ms);
#else
    struct timespec ts = { (time_t)(ms / 1000u), (long)(ms % 1000u) * 1000000L };
    nanosleep(&ts, NULL);
#endif
}

/* Ring the doorbell for a head word. Linux: futex wake, same as the
 * seat. Windows user mode: nothing to ring, the seat polls/futexes
 * its own side; our waits below poll. */
static void doorbell(uint32_t off)
{
#ifdef _WIN32
    (void)off;
#else
    syscall(SYS_futex, (uint32_t *)(g_ring + off), FUTEX_WAKE, INT32_MAX,
            NULL, NULL, 0);
#endif
}

/* Wait until *off != expected or deadline passes. 1 = changed. */
static int wait_word_change(uint32_t off, uint32_t expected, uint64_t deadline)
{
    for (;;) {
        if (load_word(off) != expected)
            return 1;
        uint64_t now = now_ms();
        if (now >= deadline)
            return load_word(off) != expected;
#ifndef _WIN32
        uint64_t remain = deadline - now;
        struct timespec ts = { (time_t)(remain / 1000u),
                               (long)(remain % 1000u) * 1000000L };
        /* -EAGAIN means the value already changed: progress. */
        syscall(SYS_futex, (uint32_t *)(g_ring + off), FUTEX_WAIT,
                (int)expected, &ts, NULL, 0);
#else
        sleep_ms(1);
#endif
    }
}

static void write_slot(uint32_t base, uint32_t seq, uint32_t kind,
                       const void *data, uint32_t len)
{
    uint8_t *p = g_ring + base + (seq % SLOT_COUNT) * SLOT_SIZE;
    uint64_t s = seq;
    uint32_t n = len > DATA_MAX ? DATA_MAX : len;
    memcpy(p, &s, 8);
    memcpy(p + 8, &kind, 4);
    memcpy(p + 12, &n, 4);
    if (n)
        memcpy(p + 16, data, n);
    atomic_thread_fence(memory_order_seq_cst);
}

static uint32_t read_slot(uint32_t base, uint32_t seq, uint8_t *out,
                          uint32_t *len_out)
{
    uint8_t *p = g_ring + base + (seq % SLOT_COUNT) * SLOT_SIZE;
    uint32_t kind, n;
    memcpy(&kind, p + 8, 4);
    memcpy(&n, p + 12, 4);
    if (n > DATA_MAX)
        n = DATA_MAX;
    memcpy(out, p + 16, n);
    *len_out = n;
    return kind;
}

/* Map the ring file and verify magic/version/seat-ready, bounded.
 * Fail closed on any mismatch. */
static int ring_open(const char *path)
{
#ifdef _WIN32
    HANDLE file = CreateFileA(path, GENERIC_READ | GENERIC_WRITE,
                              FILE_SHARE_READ | FILE_SHARE_WRITE, NULL,
                              OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) {
        fprintf(stderr, "ERR open %s failed gle=%lu; fail closed\n", path,
                (unsigned long)GetLastError());
        return 1;
    }
    LARGE_INTEGER size;
    if (!GetFileSizeEx(file, &size) || size.QuadPart < (LONGLONG)SHM_SIZE) {
        fprintf(stderr, "ERR ring %s too small; fail closed\n", path);
        CloseHandle(file);
        return 1;
    }
    HANDLE map = CreateFileMappingA(file, NULL, PAGE_READWRITE, 0,
                                    SHM_SIZE, NULL);
    if (!map) {
        fprintf(stderr, "ERR CreateFileMapping gle=%lu; fail closed\n",
                (unsigned long)GetLastError());
        CloseHandle(file);
        return 1;
    }
    void *view = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, SHM_SIZE);
    if (!view) {
        fprintf(stderr, "ERR MapViewOfFile gle=%lu; fail closed\n",
                (unsigned long)GetLastError());
        CloseHandle(map);
        CloseHandle(file);
        return 1;
    }
    g_ring = (uint8_t *)view;
    /* Handles stay open for process life; mapping owns the view. */
#else
    int fd = open(path, O_RDWR);
    if (fd < 0) {
        fprintf(stderr, "ERR open %s: %s; fail closed\n", path,
                strerror(errno));
        return 1;
    }
    struct stat st;
    if (fstat(fd, &st) != 0 || st.st_size < (off_t)SHM_SIZE) {
        fprintf(stderr, "ERR ring %s too small; fail closed\n", path);
        close(fd);
        return 1;
    }
    void *view = mmap(NULL, SHM_SIZE, PROT_READ | PROT_WRITE, MAP_SHARED,
                      fd, 0);
    if (view == MAP_FAILED) {
        fprintf(stderr, "ERR mmap %s: %s; fail closed\n", path,
                strerror(errno));
        close(fd);
        return 1;
    }
    g_ring = (uint8_t *)view;
#endif
    uint64_t deadline = now_ms() + OPEN_TIMEOUT_MS;
    for (;;) {
        uint64_t magic;
        uint32_t version;
        memcpy(&magic, g_ring + OFF_MAGIC, 8);
        memcpy(&version, g_ring + OFF_VERSION, 4);
        if (magic == LX_MAGIC && version == LX_VERSION &&
            load_word(OFF_SEAT_READY) == 1)
            return 0;
        if (now_ms() >= deadline) {
            fprintf(stderr,
                    "ERR seat not ready in %s (magic=%llx version=%u); "
                    "fail closed\n",
                    path, (unsigned long long)magic, version);
            return 1;
        }
        sleep_ms(5);
    }
}

/* One outstanding request to the host seat. Bounded, fail closed.
 * Returns 0 and fills status/payload, or 1 on timeout. */
static int ring_call(uint32_t service, const void *data, uint32_t len,
                     int32_t *status_out, uint8_t *payload,
                     uint32_t *payload_len)
{
    uint32_t seq = load_word(OFF_REQ_HEAD);
    write_slot(OFF_REQ_SLOTS, seq, service, data, len);
    store_word(OFF_REQ_HEAD, seq + 1);
    doorbell(OFF_REQ_HEAD);

    uint64_t deadline = now_ms() + CALL_TIMEOUT_MS;
    for (;;) {
        if (load_word(OFF_REPLY_HEAD) > seq) {
            uint32_t kind = read_slot(OFF_REPLY_SLOTS, seq, payload,
                                      payload_len);
            *status_out = (int32_t)kind;
            return 0;
        }
        if (!wait_word_change(OFF_REPLY_HEAD, seq, deadline)) {
            if (load_word(OFF_REPLY_HEAD) > seq)
                continue;
            fprintf(stderr,
                    "ERR no reply for service %u seq %u within %ums; "
                    "fail closed\n",
                    service, seq, CALL_TIMEOUT_MS);
            return 1;
        }
    }
}

static void print_result(int32_t status, const uint8_t *payload, uint32_t len)
{
    printf("status=%d payload=", status);
    if (len)
        fwrite(payload, 1, len, stdout);
    printf("\n");
    fflush(stdout);
}

/* Real guest identity for the reverse channel. Windows: RtlGetVersion
 * (true version, no manifest lies). Linux build of this same source:
 * uname, named honestly in output by the string itself. */
static uint32_t guest_version(char *buf, uint32_t cap)
{
#ifdef _WIN32
    typedef struct {
        ULONG dwOSVersionInfoSize;
        ULONG dwMajorVersion;
        ULONG dwMinorVersion;
        ULONG dwBuildNumber;
        ULONG dwPlatformId;
        WCHAR szCSDVersion[128];
    } LX_RTL_OSVERSIONINFOW;
    extern LONG WINAPI RtlGetVersion(LX_RTL_OSVERSIONINFOW *);
    LX_RTL_OSVERSIONINFOW v;
    memset(&v, 0, sizeof(v));
    v.dwOSVersionInfoSize = sizeof(v);
    if (RtlGetVersion(&v) != 0) {
        return (uint32_t)snprintf(buf, cap, "unknown");
    }
    return (uint32_t)snprintf(buf, cap, "%lu.%lu.%lu",
                              (unsigned long)v.dwMajorVersion,
                              (unsigned long)v.dwMinorVersion,
                              (unsigned long)v.dwBuildNumber);
#else
    struct utsname u;
    if (uname(&u) != 0)
        return (uint32_t)snprintf(buf, cap, "unknown");
    return (uint32_t)snprintf(buf, cap, "%s %s", u.sysname, u.release);
#endif
}

/* Answer seat reverse questions until count handled or timeout.
 * Unknown reverse service fails closed STATUS_NOT_IMPLEMENTED. */
static int serve_reverse(uint32_t count, uint32_t timeout_ms)
{
    uint32_t done = load_word(OFF_REV_REPLY_HEAD);
    uint32_t handled = 0;
    uint64_t deadline = now_ms() + timeout_ms;
    while (handled < count) {
        if (load_word(OFF_REV_REQ_HEAD) == done) {
            if (!wait_word_change(OFF_REV_REQ_HEAD, done, deadline)) {
                fprintf(stderr,
                        "ERR no reverse request within %ums; fail closed\n",
                        timeout_ms);
                return 1;
            }
            continue;
        }
        uint8_t data[DATA_MAX];
        uint32_t len = 0;
        uint32_t service = read_slot(OFF_REV_REQ_SLOTS, done, data, &len);
        int32_t status;
        char payload[DATA_MAX];
        uint32_t payload_len = 0;
        if (service == REV_NT_QUERY_VERSION) {
            status = STATUS_OK;
            payload_len = guest_version(payload, sizeof(payload));
        } else {
            status = STATUS_NOT_IMPLEMENTED;
        }
        write_slot(OFF_REV_REPLY_SLOTS, done, (uint32_t)status, payload,
                   payload_len);
        store_word(OFF_REV_REPLY_HEAD, done + 1);
        doorbell(OFF_REV_REPLY_HEAD);
        printf("reverse service=%u ", service);
        print_result(status, (const uint8_t *)payload, payload_len);
        done++;
        handled++;
        deadline = now_ms() + timeout_ms;
    }
    return 0;
}

static int do_call_print(uint32_t service, const void *data, uint32_t len,
                         int32_t expect, const char *what)
{
    int32_t status;
    uint8_t payload[DATA_MAX];
    uint32_t payload_len = 0;
    if (ring_call(service, data, len, &status, payload, &payload_len))
        return 1;
    printf("%s ", what);
    print_result(status, payload, payload_len);
    return status == expect ? 0 : 1;
}

static int usage(void)
{
    fprintf(stderr,
            "usage:\n"
            "  lxstub <ring> demo [key value event]\n"
            "  lxstub <ring> reg-query <key>\n"
            "  lxstub <ring> reg-set <key> <value>\n"
            "  lxstub <ring> event-signal <name>\n"
            "  lxstub <ring> event-wait-check <name>\n"
            "  lxstub <ring> create-process <exe> [cwd|-] [args...]\n"
            "  lxstub <ring> serve-reverse [count] [timeout-ms]\n");
    return 2;
}

int main(int argc, char **argv)
{
    if (argc < 3)
        return usage();
    const char *ring = argv[1];
    const char *cmd = argv[2];
    if (ring_open(ring))
        return 1;

    if (strcmp(cmd, "demo") == 0) {
        const char *key = argc > 3 ? argv[3] : "OliverTree";
        const char *value = argc > 4 ? argv[4] : "RustyTree";
        const char *event = argc > 5 ? argv[5] : "ev1";
        char setbuf[DATA_MAX];
        int setlen = snprintf(setbuf, sizeof(setbuf), "%s", key);
        if (setlen < 0 || setlen + 1 >= (int)sizeof(setbuf))
            return 1;
        setbuf[setlen] = '\0';
        int vlen = snprintf(setbuf + setlen + 1,
                            sizeof(setbuf) - (size_t)setlen - 1, "%s", value);
        if (vlen < 0)
            return 1;
        int rc = 0;
        rc |= do_call_print(SVC_REG_SET, setbuf,
                            (uint32_t)(setlen + 1 + vlen), STATUS_OK,
                            "reg-set");
        rc |= do_call_print(SVC_REG_QUERY, key, (uint32_t)strlen(key),
                            STATUS_OK, "reg-query");
        /* Fresh seat assumed: event not yet signaled. */
        rc |= do_call_print(SVC_EVENT_WAIT_CHECK, event,
                            (uint32_t)strlen(event), WAIT_TIMEOUT_STATUS,
                            "event-wait-check");
        rc |= do_call_print(SVC_EVENT_SIGNAL, event,
                            (uint32_t)strlen(event), STATUS_OK,
                            "event-signal");
        rc |= do_call_print(SVC_EVENT_WAIT_CHECK, event,
                            (uint32_t)strlen(event), STATUS_OK,
                            "event-wait-check");
        if (rc) {
            fprintf(stderr, "ERR demo forward calls failed\n");
            return 1;
        }
        printf("demo forward ok, serving reverse\n");
        fflush(stdout);
        return serve_reverse(1, 10000);
    }
    if (strcmp(cmd, "serve-reverse") == 0) {
        uint32_t count = argc > 3 ? (uint32_t)strtoul(argv[3], NULL, 10) : 1;
        uint32_t timeout = argc > 4 ? (uint32_t)strtoul(argv[4], NULL, 10)
                                    : 10000;
        return serve_reverse(count, timeout);
    }
    uint32_t service;
    char buf[DATA_MAX];
    uint32_t len;
    if (strcmp(cmd, "reg-query") == 0 && argc > 3) {
        service = SVC_REG_QUERY;
        len = (uint32_t)snprintf(buf, sizeof(buf), "%s", argv[3]);
    } else if (strcmp(cmd, "reg-set") == 0 && argc > 4) {
        service = SVC_REG_SET;
        int klen = snprintf(buf, sizeof(buf), "%s", argv[3]);
        if (klen < 0 || klen + 1 >= (int)sizeof(buf))
            return 1;
        buf[klen] = '\0';
        int vlen = snprintf(buf + klen + 1, sizeof(buf) - (size_t)klen - 1,
                            "%s", argv[4]);
        if (vlen < 0)
            return 1;
        len = (uint32_t)(klen + 1 + vlen);
    } else if (strcmp(cmd, "event-signal") == 0 && argc > 3) {
        service = SVC_EVENT_SIGNAL;
        len = (uint32_t)snprintf(buf, sizeof(buf), "%s", argv[3]);
    } else if (strcmp(cmd, "event-wait-check") == 0 && argc > 3) {
        service = SVC_EVENT_WAIT_CHECK;
        len = (uint32_t)snprintf(buf, sizeof(buf), "%s", argv[3]);
    } else if (strcmp(cmd, "create-process") == 0 && argc > 3) {
        /* exe NUL cwd NUL arg NUL...; "-" cwd = empty. Oversize
         * rejected, never truncated. */
        service = SVC_CREATE_PROCESS;
        len = 0;
        for (int i = 3; i < argc; i++) {
            const char *field = (i == 4 && strcmp(argv[i], "-") == 0)
                                    ? "" : argv[i];
            uint32_t flen = (uint32_t)strlen(field);
            if (len + flen + (i > 3 ? 1u : 0u) > DATA_MAX)
                return 1;
            if (i > 3)
                buf[len++] = '\0';
            memcpy(buf + len, field, flen);
            len += flen;
        }
        if (argc == 4) { /* exe only: add empty cwd field */
            if (len + 1 > DATA_MAX)
                return 1;
            buf[len++] = '\0';
        }
    } else {
        return usage();
    }
    int32_t status;
    uint8_t payload[DATA_MAX];
    uint32_t payload_len = 0;
    if (ring_call(service, buf, len, &status, payload, &payload_len))
        return 1;
    print_result(status, payload, payload_len);
    return (status == STATUS_OK || status == WAIT_TIMEOUT_STATUS) ? 0 : 1;
}
