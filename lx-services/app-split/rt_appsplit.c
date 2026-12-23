/* rt_appsplit.c - host-side router. Own code.
 *
 * Runs inside the SIGSYS trap handler of the calling process, so the
 * route path uses only static buffers and raw fd I/O - no malloc, no
 * stdio. Socket syscalls issue from libc (a snapshotted host exec
 * range) and pass the inverted seccomp filter untrapped; only the
 * guest stub range traps. One process identity: the caller thread
 * blocks on the channel, the guest side finishes its part, the
 * return value and output buffer remerge into the same caller.
 */
#define _GNU_SOURCE
#include "rt_appsplit.h"

#include <arpa/inet.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

static int g_channel_fd = -1;
static rt_appsplit_counters g_counters;

/* Handle translation table: host handle 0xA5000000|(slot+1) maps to
 * the raw guest handle, which never reaches the caller. */
#define RT_HOST_HANDLE_BASE 0xA5000000ull
#define RT_MAX_HANDLES 64
static uint64_t g_guest_handles[RT_MAX_HANDLES];

int rt_appsplit_connect(uint16_t port)
{
    if (g_channel_fd >= 0) return -1;
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0) return -1;
    struct sockaddr_in addr;
    memset(&addr, 0, sizeof addr);
    addr.sin_family = AF_INET;
    addr.sin_port = htons(port);
    addr.sin_addr.s_addr = htonl(0x7f000001u); /* 127.0.0.1 */
    if (connect(fd, (struct sockaddr *)&addr, sizeof addr) != 0) {
        close(fd);
        return -1;
    }
    g_channel_fd = fd;
    return 0;
}

void rt_appsplit_channel_close(void)
{
    if (g_channel_fd >= 0) close(g_channel_fd);
    g_channel_fd = -1;
}

void rt_appsplit_get_counters(rt_appsplit_counters *out)
{
    *out = g_counters;
}

static int write_all(int fd, const void *buf, size_t len)
{
    const uint8_t *p = (const uint8_t *)buf;
    while (len > 0) {
        ssize_t n = write(fd, p, len);
        if (n <= 0) return -1;
        p += n;
        len -= (size_t)n;
    }
    return 0;
}

static int read_all(int fd, void *buf, size_t len)
{
    uint8_t *p = (uint8_t *)buf;
    while (len > 0) {
        ssize_t n = read(fd, p, len);
        if (n <= 0) return -1;
        p += n;
        len -= (size_t)n;
    }
    return 0;
}

static uint64_t translate_in(uint64_t host_handle)
{
    if ((host_handle & 0xFFFFFFFF00000000ull) != 0) return 0;
    uint64_t slot = (host_handle & 0xFFFFFFFFull) - RT_HOST_HANDLE_BASE;
    if (slot < 1 || slot > RT_MAX_HANDLES) return 0;
    return g_guest_handles[slot - 1]; /* 0 if closed/never issued */
}

static uint64_t translate_out(uint64_t guest_handle)
{
    for (int i = 0; i < RT_MAX_HANDLES; i++) {
        if (g_guest_handles[i] == 0) {
            g_guest_handles[i] = guest_handle;
            return RT_HOST_HANDLE_BASE | (uint64_t)(i + 1);
        }
    }
    return 0;
}

static void translate_drop(uint64_t host_handle)
{
    uint64_t slot = (host_handle & 0xFFFFFFFFull) - RT_HOST_HANDLE_BASE;
    if (slot >= 1 && slot <= RT_MAX_HANDLES)
        g_guest_handles[slot - 1] = 0;
}

/* Send one guest route over the channel. Returns NTSTATUS for the
 * caller; on channel failure the status is STATUS_PIPE_DISCONNECTED
 * and nothing is faked locally. resp_data/resp_len receive copy-out
 * bytes when non-NULL. */
static int64_t guest_call(uint32_t ssn, uint64_t guest_handle,
                          const char *name, const uint8_t *data,
                          uint32_t data_len, uint64_t *out_guest_handle,
                          uint8_t *resp_data, uint32_t resp_cap,
                          uint32_t *resp_len)
{
    if (g_channel_fd < 0) {
        g_counters.guest_failed++;
        return RT_STATUS_PIPE_DISCONNECTED;
    }
    static uint8_t wire[sizeof(rt_appsplit_req) + RT_APPSPLIT_MAX_NAME +
                        RT_APPSPLIT_MAX_DATA];
    uint32_t name_len = name ? (uint32_t)strlen(name) : 0;
    if (name_len > RT_APPSPLIT_MAX_NAME || data_len > RT_APPSPLIT_MAX_DATA)
        return RT_STATUS_INVALID_PARAMETER;
    rt_appsplit_req req;
    memset(&req, 0, sizeof req);
    req.magic = RT_APPSPLIT_MAGIC;
    req.ssn = ssn;
    req.guest_handle = guest_handle;
    req.name_len = name_len;
    req.data_len = data_len;
    memcpy(wire, &req, sizeof req);
    if (name_len) memcpy(wire + sizeof req, name, name_len);
    if (data_len) memcpy(wire + sizeof req + name_len, data, data_len);
    size_t total = sizeof req + name_len + data_len;
    if (write_all(g_channel_fd, wire, total) != 0) {
        rt_appsplit_channel_close();
        g_counters.guest_failed++;
        return RT_STATUS_PIPE_DISCONNECTED;
    }
    rt_appsplit_resp resp;
    if (read_all(g_channel_fd, &resp, sizeof resp) != 0 ||
        resp.magic != RT_APPSPLIT_MAGIC ||
        resp.data_len > RT_APPSPLIT_MAX_DATA) {
        rt_appsplit_channel_close();
        g_counters.guest_failed++;
        return RT_STATUS_PIPE_DISCONNECTED;
    }
    static uint8_t rdata[RT_APPSPLIT_MAX_DATA];
    if (resp.data_len &&
        read_all(g_channel_fd, rdata, resp.data_len) != 0) {
        rt_appsplit_channel_close();
        g_counters.guest_failed++;
        return RT_STATUS_PIPE_DISCONNECTED;
    }
    g_counters.guest++;
    if (out_guest_handle) *out_guest_handle = resp.guest_handle;
    if (resp_len) *resp_len = resp.data_len;
    if (resp_data && resp.data_len) {
        if (resp.data_len > resp_cap) return RT_STATUS_BUFFER_TOO_SMALL;
        memcpy(resp_data, rdata, resp.data_len); /* copy-out remerge */
    }
    return resp.status;
}

int64_t rt_appsplit_route(const rt_trap_frame *tf, void *user)
{
    (void)user;
    switch (tf->ssn) {

    /* ---- LOCAL: Linux can do these, answered in-process ---- */
    case RT_SSN_QUERY_SYSTEM_TIME: {
        int64_t *out = (int64_t *)tf->arg[0];
        if (!out) return RT_STATUS_INVALID_PARAMETER;
        struct timespec ts;
        clock_gettime(CLOCK_REALTIME, &ts);
        /* FILETIME shape: 100ns ticks since 1601-01-01. */
        *out = ((int64_t)ts.tv_sec + 11644473600ll) * 10000000ll +
               ts.tv_nsec / 100;
        g_counters.local++;
        return RT_STATUS_SUCCESS;
    }
    case RT_SSN_QUERY_PROCESS_ID:
        g_counters.local++;
        return (int64_t)getpid();

    /* ---- GUEST: registry truth Linux would only fake ---- */
    case RT_SSN_CREATE_KEY: {
        const char *name = (const char *)tf->arg[0];
        uint64_t *out_host = (uint64_t *)tf->arg[1];
        if (!name || !out_host) return RT_STATUS_INVALID_PARAMETER;
        uint64_t guest_handle = 0;
        int64_t st = guest_call(tf->ssn, 0, name, NULL, 0,
                                &guest_handle, NULL, 0, NULL);
        if (st != RT_STATUS_SUCCESS) return st;
        uint64_t host_handle = translate_out(guest_handle);
        if (!host_handle) return RT_STATUS_INVALID_HANDLE;
        *out_host = host_handle; /* translated only, never raw */
        return RT_STATUS_SUCCESS;
    }
    case RT_SSN_SET_VALUE_KEY: {
        uint64_t guest_handle = translate_in(tf->arg[0]);
        const rt_set_value_params *p =
            (const rt_set_value_params *)tf->arg[1];
        if (!guest_handle || !p) {
            g_counters.refused++;
            return RT_STATUS_INVALID_HANDLE;
        }
        return guest_call(tf->ssn, guest_handle, p->value_name,
                          p->data, p->data_len, NULL, NULL, 0, NULL);
    }
    case RT_SSN_QUERY_VALUE_KEY: {
        uint64_t guest_handle = translate_in(tf->arg[0]);
        const rt_query_value_params *p =
            (const rt_query_value_params *)tf->arg[1];
        if (!guest_handle || !p) {
            g_counters.refused++;
            return RT_STATUS_INVALID_HANDLE;
        }
        uint32_t len = 0;
        int64_t st = guest_call(tf->ssn, guest_handle, p->value_name,
                                NULL, 0, NULL, p->out_buf, p->out_cap,
                                &len);
        if (st == RT_STATUS_SUCCESS && p->out_len) *p->out_len = len;
        return st;
    }
    case RT_SSN_CLOSE_KEY: {
        uint64_t guest_handle = translate_in(tf->arg[0]);
        if (!guest_handle) {
            g_counters.refused++;
            return RT_STATUS_INVALID_HANDLE;
        }
        int64_t st = guest_call(tf->ssn, guest_handle, NULL, NULL, 0,
                                NULL, NULL, 0, NULL);
        if (st == RT_STATUS_SUCCESS) translate_drop(tf->arg[0]);
        return st;
    }

    default:
        g_counters.unknown++;
        return RT_STATUS_NOT_IMPLEMENTED; /* fail closed, no fake */
    }
}
