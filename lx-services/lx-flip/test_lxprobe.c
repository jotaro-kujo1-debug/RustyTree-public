/* Membrane harness: probe core vs in-process STUB transport.
 * Stub is labelled stub: scripted open/IOCTL outcomes with
 * labelled Win32 errors and resp.status values, driver-side
 * shape only (dispatch status rides in resp). It is NOT the
 * driver, NOT a guest, NOT a ring. Probe logic under test is
 * identical to the mingw exe; CreateFile/DeviceIoControl are
 * the real providers in the Windows main. */
#include <stdio.h>
#include <string.h>
#include "rt_lxprobe.h"

struct probe_stub {
    int open_ok;
    uint32_t open_gle;
    /* per-IOCTL script, indexed by call order */
    int ioctl_ok[2];
    uint32_t ioctl_gle[2];
    uint32_t bytes[2];       /* 0 = full sizeof(resp) */
    rt_status resp_status[2];
    int64_t resp_result[2];
    uint32_t resp_out_len[2];
    uint32_t seen_fn[2];
    uint32_t seen_number[2];
    uint32_t open_calls, ioctl_calls, close_calls;
};
static int stub_open(void *ctx, uint32_t *win32_err)
{
    struct probe_stub *s = ctx;
    s->open_calls++;
    if (!s->open_ok) {
        *win32_err = s->open_gle;
        return 0;
    }
    return 1;
}
static int stub_ioctl(void *ctx, uint32_t fn,
                      const struct rt_dispatch_req *req,
                      struct rt_dispatch_resp *resp,
                      uint32_t *bytes_returned, uint32_t *win32_err)
{
    struct probe_stub *s = ctx;
    uint32_t i = s->ioctl_calls++;
    if (i >= 2)
        return 0;
    s->seen_fn[i] = fn;
    s->seen_number[i] = req->number;
    if (!s->ioctl_ok[i]) {
        *win32_err = s->ioctl_gle[i];
        return 0;
    }
    memset(resp, 0, sizeof(*resp));
    resp->status = s->resp_status[i];
    resp->result = s->resp_result[i];
    resp->out_len = s->resp_out_len[i];
    *bytes_returned = s->bytes[i] ? s->bytes[i]
                                  : (uint32_t)sizeof(*resp);
    return 1;
}
static void stub_close(void *ctx)
{
    ((struct probe_stub *)ctx)->close_calls++;
}

#define LINES_MAX 8
struct capture {
    char lines[LINES_MAX][192];
    uint32_t count;
};
static void capture_emit(void *ctx, const char *line)
{
    struct capture *c = ctx;
    if (c->count < LINES_MAX)
        snprintf(c->lines[c->count], sizeof(c->lines[0]),
                 "%s", line);
    c->count++;
}
static int has_line(const struct capture *c, const char *want)
{
    uint32_t i;
    for (i = 0; i < c->count && i < LINES_MAX; i++)
        if (!strcmp(c->lines[i], want))
            return 1;
    return 0;
}

static int fails;
#define CHECK(cond, name) do { \
    if (cond) printf("ok %s\n", name); \
    else { printf("FAIL %s\n", name); fails++; } \
} while (0)

static int run_stub(struct probe_stub *s, struct capture *cap)
{
    struct rt_lxprobe_transport t;
    memset(cap, 0, sizeof(*cap));
    memset(&t, 0, sizeof(t));
    t.ctx = s;
    t.open = stub_open;
    t.ioctl = stub_ioctl;
    t.close = stub_close;
    return rt_lxprobe_run(&t, capture_emit, cap);
}
static void stub_ok(struct probe_stub *s)
{
    memset(s, 0, sizeof(*s));
    s->open_ok = 1;
    s->ioctl_ok[0] = s->ioctl_ok[1] = 1;
    s->resp_result[0] = s->resp_result[1] = 1;
}

int main(void)
{
    struct probe_stub s;
    struct capture cap;
    int rc;

    /* Real reply both stages: fn 0x802 then 0x803/number 0x802. */
    stub_ok(&s);
    rc = run_stub(&s, &cap);
    CHECK(rc == RT_PROBE_EXIT_OK && s.ioctl_calls == 2 &&
          s.seen_fn[0] == 0x802 && s.seen_fn[1] == 0x803 &&
          s.seen_number[0] == 0x802 && s.seen_number[1] == 0x802 &&
          s.close_calls == 1,
          "probe query 0x802 + dispatch 0x803 number 0x802, exit 0");
    CHECK(has_line(&cap, "RT_LXPROBE_OPEN_OK device=\\\\.\\lxcore") &&
          has_line(&cap, "RT_LXPROBE_QUERY_OK fn=0x802 "
                         "number=0x802 status=0x00000000 "
                         "result=1 out_len=0") &&
          has_line(&cap, "RT_LXPROBE_DISPATCH_OK fn=0x803 "
                         "number=0x802 status=0x00000000 "
                         "result=1 out_len=0") &&
          has_line(&cap, "RT_LXPROBE_OK"),
          "probe real-reply lines exact");

    /* Open fail: gle carried, no IOCTL, no close, exit 2. */
    stub_ok(&s);
    s.open_ok = 0;
    s.open_gle = 2; /* ERROR_FILE_NOT_FOUND, labelled */
    rc = run_stub(&s, &cap);
    CHECK(rc == RT_PROBE_EXIT_OPEN_FAIL && s.ioctl_calls == 0 &&
          s.close_calls == 0 &&
          has_line(&cap, "RT_LXPROBE_OPEN_FAIL "
                         "device=\\\\.\\lxcore gle=2"),
          "probe open fail gle=2 exit 2, no ioctl/close");

    /* IOCTL Win32 fail at query: dispatch not attempted, exit 3. */
    stub_ok(&s);
    s.ioctl_ok[0] = 0;
    s.ioctl_gle[0] = 87; /* ERROR_INVALID_PARAMETER, labelled */
    rc = run_stub(&s, &cap);
    CHECK(rc == RT_PROBE_EXIT_IOCTL_FAIL && s.ioctl_calls == 1 &&
          s.close_calls == 1 &&
          has_line(&cap, "RT_LXPROBE_IOCTL_FAIL stage=QUERY "
                         "fn=0x802 gle=87") &&
          has_line(&cap, "RT_LXPROBE_FAIL exit=3"),
          "probe ioctl fail gle=87 exit 3, close attempted");

    /* Short reply: fail closed, never read half-filled resp. */
    stub_ok(&s);
    s.bytes[0] = 8;
    rc = run_stub(&s, &cap);
    CHECK(rc == RT_PROBE_EXIT_IOCTL_FAIL &&
          has_line(&cap, "RT_LXPROBE_IOCTL_FAIL stage=QUERY "
                         "fn=0x802 bytes=8 expected=536"),
          "probe short reply bytes=8 exit 3");

    /* Ring/host timeout status: distinct exit 4. */
    stub_ok(&s);
    s.resp_status[0] = RT_STATUS_WAIT_TIMEOUT;
    rc = run_stub(&s, &cap);
    CHECK(rc == RT_PROBE_EXIT_RING_TIMEOUT && s.ioctl_calls == 1 &&
          has_line(&cap, "RT_LXPROBE_RING_TIMEOUT stage=QUERY "
                         "fn=0x802 status=0x00000102"),
          "probe ring timeout status=0x102 exit 4");

    /* Fail-closed status at dispatch (BAR unmapped shape):
     * query real reply, dispatch NOT_IMPLEMENTED, exit 5. */
    stub_ok(&s);
    s.resp_status[1] = RT_STATUS_NOT_IMPLEMENTED;
    rc = run_stub(&s, &cap);
    CHECK(rc == RT_PROBE_EXIT_FAIL_CLOSED && s.ioctl_calls == 2 &&
          has_line(&cap, "RT_LXPROBE_FAIL_CLOSED stage=DISPATCH "
                         "fn=0x803 status=0xc0000002") &&
          !has_line(&cap, "RT_LXPROBE_OK"),
          "probe fail-closed NOT_IMPLEMENTED exit 5, no fake ok");

    /* Malformed out_len over cap: exit 6. */
    stub_ok(&s);
    s.resp_out_len[0] = RT_LX_MAILBOX_PAYLOAD + 1;
    rc = run_stub(&s, &cap);
    CHECK(rc == RT_PROBE_EXIT_MALFORMED &&
          has_line(&cap, "RT_LXPROBE_MALFORMED stage=QUERY "
                         "fn=0x802 out_len=513 cap=512"),
          "probe malformed out_len=513 exit 6");

    /* Bad args: exit 7, nothing emitted. */
    memset(&cap, 0, sizeof(cap));
    CHECK(rt_lxprobe_run(NULL, capture_emit, &cap) ==
              RT_PROBE_EXIT_BAD_ARGS && cap.count == 0,
          "probe bad args exit 7");

    printf(fails ? "FAIL lx-probe membrane (%d)\n"
                 : "PASS lx-probe membrane stub-transport\n", fails);
    return fails ? 1 : 0;
}
