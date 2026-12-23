/* rt_lxprobe.h - guest probe exe for lx-flip gate step (4).
 * Own code.
 *
 * Relevance: UE-V + NK arms + Wine Mono + fences, one root /
 * session / shell / profile. The guest agent/driver ring BAR is
 * the flipped LXCore seat transport, and gate step (4) needs an
 * in-guest way to prove device open + IOCTL + ring reply vs
 * fail-closed; verify.ps1 PnP checks alone cannot prove that.
 * Arms off NK, NK upstream untouched, LiberNT ISO untouched.
 *
 * Probe sequence, one bounded attempt each, no retries:
 *   open \\.\lxcore
 *   IOCTL query-instance (fn 0x802, rt_lxcore_drv.c)
 *   IOCTL dispatch (fn 0x803) carrying number 0x802, the same
 *     seat-ping through the generic dispatch path
 * Both IOCTLs are METHOD_BUFFERED rt_dispatch_req/resp
 * (rt_lxmailbox.h); the driver completes the IRP SUCCESS and
 * the dispatch status rides in resp.status, so a Win32 IOCTL
 * failure, a ring/host timeout status, another fail-closed
 * status, a malformed reply, and a real reply are five
 * distinct machine-checkable outcomes with exact exit codes.
 * The wait itself is bounded inside the driver (ring attach /
 * guest-send poll caps); the probe never polls or retries.
 *
 * Portable core over an injected transport vtable, same pattern
 * as rt_lxagent: Windows main wires CreateFile/DeviceIoControl,
 * membrane harness (test_lxprobe.c) wires a labelled in-process
 * stub. Membrane label exact: probe cross-compiles mingw in
 * container, harness runs vs stub only, never run in a guest,
 * driver never loaded, gate steps (3)-(4) NOT done, driver NOT
 * ready to test. */
#ifndef RT_LXPROBE_H
#define RT_LXPROBE_H

#include "rt_lxflip.h"
#include "rt_lxmailbox.h"

/* Exact exit codes. */
#define RT_PROBE_EXIT_OK            0
#define RT_PROBE_EXIT_OPEN_FAIL     2
#define RT_PROBE_EXIT_IOCTL_FAIL    3 /* DeviceIoControl FALSE / short */
#define RT_PROBE_EXIT_RING_TIMEOUT  4 /* resp.status WAIT_TIMEOUT */
#define RT_PROBE_EXIT_FAIL_CLOSED   5 /* resp.status other non-success */
#define RT_PROBE_EXIT_MALFORMED     6 /* resp.out_len over payload cap */
#define RT_PROBE_EXIT_BAD_ARGS      7

/* Transport providers. open/ioctl return 1 on success, 0 on
 * failure with *win32_err set to the Win32 error (GetLastError
 * in the Windows main, labelled value in the harness stub).
 * ioctl also reports bytes returned so a short reply fails
 * closed instead of reading a half-filled resp. */
struct rt_lxprobe_transport {
    void *ctx;
    int (*open)(void *ctx, uint32_t *win32_err);
    int (*ioctl)(void *ctx, uint32_t fn,
                 const struct rt_dispatch_req *req,
                 struct rt_dispatch_resp *resp,
                 uint32_t *bytes_returned, uint32_t *win32_err);
    void (*close)(void *ctx);
};

/* Line sink: one machine-checkable line per call, no newline.
 * Windows main prints to stdout; harness captures and asserts. */
typedef void (*rt_probe_emit_fn)(void *ctx, const char *line);

/* Run open -> query-instance -> dispatch, emitting exact
 * RT_LXPROBE_* lines. Close is attempted after a successful
 * open on every path. Returns RT_PROBE_EXIT_* exactly. */
int rt_lxprobe_run(const struct rt_lxprobe_transport *transport,
                   rt_probe_emit_fn emit, void *emit_ctx);

#endif
