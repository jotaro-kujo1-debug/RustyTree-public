/* rt_lxprobe.c - guest probe exe + portable core. Own code.
 * Windows build (mingw): main() opens \\.\lxcore and issues
 * query-instance (0x802) + dispatch (0x803, number 0x802)
 * DeviceIoControls. Linux build: core only, membrane harness
 * (test_lxprobe.c) drives it vs a labelled in-process stub.
 * Never run in a guest yet; driver skeleton never loaded. */
#include "rt_lxprobe.h"
#include <stdio.h>
#include <string.h>

/* One IOCTL stage. Returns RT_PROBE_EXIT_*; emits exactly one
 * stage line. req is fully built by the caller. */
static int probe_ioctl(const struct rt_lxprobe_transport *transport,
                       rt_probe_emit_fn emit, void *emit_ctx,
                       const char *stage, uint32_t fn,
                       const struct rt_dispatch_req *req)
{
    struct rt_dispatch_resp resp;
    uint32_t bytes = 0, gle = 0;
    char line[192];

    memset(&resp, 0, sizeof(resp));
    if (!transport->ioctl(transport->ctx, fn, req, &resp,
                          &bytes, &gle)) {
        snprintf(line, sizeof(line),
                 "RT_LXPROBE_IOCTL_FAIL stage=%s fn=0x%03x gle=%u",
                 stage, fn, gle);
        emit(emit_ctx, line);
        return RT_PROBE_EXIT_IOCTL_FAIL;
    }
    if (bytes != sizeof(resp)) {
        snprintf(line, sizeof(line),
                 "RT_LXPROBE_IOCTL_FAIL stage=%s fn=0x%03x "
                 "bytes=%u expected=%u",
                 stage, fn, bytes, (uint32_t)sizeof(resp));
        emit(emit_ctx, line);
        return RT_PROBE_EXIT_IOCTL_FAIL;
    }
    if (resp.out_len > RT_LX_MAILBOX_PAYLOAD) {
        snprintf(line, sizeof(line),
                 "RT_LXPROBE_MALFORMED stage=%s fn=0x%03x "
                 "out_len=%u cap=%u",
                 stage, fn, resp.out_len, RT_LX_MAILBOX_PAYLOAD);
        emit(emit_ctx, line);
        return RT_PROBE_EXIT_MALFORMED;
    }
    if (resp.status == RT_STATUS_WAIT_TIMEOUT) {
        /* Ring/host never answered inside the driver's bounded
         * poll; distinct from a fail-closed refusal. */
        snprintf(line, sizeof(line),
                 "RT_LXPROBE_RING_TIMEOUT stage=%s fn=0x%03x "
                 "status=0x%08x",
                 stage, fn, (uint32_t)resp.status);
        emit(emit_ctx, line);
        return RT_PROBE_EXIT_RING_TIMEOUT;
    }
    if (resp.status != RT_STATUS_SUCCESS) {
        /* e.g. NOT_IMPLEMENTED while BAR2 is unmapped: the
         * driver answered and refused, no fake success. */
        snprintf(line, sizeof(line),
                 "RT_LXPROBE_FAIL_CLOSED stage=%s fn=0x%03x "
                 "status=0x%08x",
                 stage, fn, (uint32_t)resp.status);
        emit(emit_ctx, line);
        return RT_PROBE_EXIT_FAIL_CLOSED;
    }
    snprintf(line, sizeof(line),
             "RT_LXPROBE_%s_OK fn=0x%03x number=0x%03x "
             "status=0x%08x result=%lld out_len=%u",
             stage, fn, req->number, (uint32_t)resp.status,
             (long long)resp.result, resp.out_len);
    emit(emit_ctx, line);
    return RT_PROBE_EXIT_OK;
}

int rt_lxprobe_run(const struct rt_lxprobe_transport *transport,
                   rt_probe_emit_fn emit, void *emit_ctx)
{
    struct rt_dispatch_req req;
    uint32_t gle = 0;
    char line[192];
    int rc;

    if (!transport || !transport->open || !transport->ioctl ||
        !transport->close || !emit)
        return RT_PROBE_EXIT_BAD_ARGS;

    if (!transport->open(transport->ctx, &gle)) {
        snprintf(line, sizeof(line),
                 "RT_LXPROBE_OPEN_FAIL device=\\\\.\\lxcore gle=%u",
                 gle);
        emit(emit_ctx, line);
        return RT_PROBE_EXIT_OPEN_FAIL;
    }
    emit(emit_ctx, "RT_LXPROBE_OPEN_OK device=\\\\.\\lxcore");

    memset(&req, 0, sizeof(req));
    req.number = RT_LX_QUERY_INSTANCE;
    rc = probe_ioctl(transport, emit, emit_ctx, "QUERY",
                     RT_LX_FN_QUERY_INSTANCE, &req);
    if (rc == RT_PROBE_EXIT_OK)
        rc = probe_ioctl(transport, emit, emit_ctx, "DISPATCH",
                         RT_LX_FN_DISPATCH, &req);

    transport->close(transport->ctx);
    if (rc == RT_PROBE_EXIT_OK)
        emit(emit_ctx, "RT_LXPROBE_OK");
    else {
        snprintf(line, sizeof(line),
                 "RT_LXPROBE_FAIL exit=%d", rc);
        emit(emit_ctx, line);
    }
    return rc;
}

#ifdef _WIN32
#include <windows.h>

/* Device transport over \\.\lxcore DeviceIoControl. Function
 * codes from rt_lxmailbox.h, METHOD_BUFFERED wrapping as in
 * rt_lxcore_drv.c / rt_lxagent.c. Synchronous handle: the wait
 * is the driver's bounded ring poll, probe adds no retry. */
#define RT_IOCTL(fn) CTL_CODE(FILE_DEVICE_UNKNOWN, (fn), \
                              METHOD_BUFFERED, FILE_ANY_ACCESS)
struct win_probe { HANDLE dev; };
static int win_open(void *ctx, uint32_t *win32_err)
{
    struct win_probe *p = ctx;
    p->dev = CreateFileA("\\\\.\\lxcore",
                         GENERIC_READ | GENERIC_WRITE, 0, NULL,
                         OPEN_EXISTING, 0, NULL);
    if (p->dev == INVALID_HANDLE_VALUE) {
        *win32_err = (uint32_t)GetLastError();
        return 0;
    }
    return 1;
}
static int win_ioctl(void *ctx, uint32_t fn,
                     const struct rt_dispatch_req *req,
                     struct rt_dispatch_resp *resp,
                     uint32_t *bytes_returned, uint32_t *win32_err)
{
    struct win_probe *p = ctx;
    DWORD got = 0;
    if (!DeviceIoControl(p->dev, RT_IOCTL(fn), (LPVOID)req,
                         sizeof(*req), resp, sizeof(*resp),
                         &got, NULL)) {
        *win32_err = (uint32_t)GetLastError();
        return 0;
    }
    *bytes_returned = (uint32_t)got;
    return 1;
}
static void win_close(void *ctx)
{
    struct win_probe *p = ctx;
    CloseHandle(p->dev);
}
static void stdout_emit(void *ctx, const char *line)
{
    (void)ctx;
    printf("%s\n", line);
    fflush(stdout);
}

int main(int argc, char **argv)
{
    struct win_probe probe;
    struct rt_lxprobe_transport transport;

    if (argc != 1) {
        fprintf(stderr, "usage: rt_lxprobe (no arguments)\n");
        (void)argv;
        return RT_PROBE_EXIT_BAD_ARGS;
    }
    memset(&probe, 0, sizeof(probe));
    memset(&transport, 0, sizeof(transport));
    transport.ctx = &probe;
    transport.open = win_open;
    transport.ioctl = win_ioctl;
    transport.close = win_close;
    return rt_lxprobe_run(&transport, stdout_emit, NULL);
}
#endif /* _WIN32 */
