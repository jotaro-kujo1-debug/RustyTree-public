/* rt_lxagent.h - guest agent for lx-flip reverse mailbox. Own code.
 *
 * Relevance: lx-flip ring transport + handler registration exist
 * membrane, but reverse channel had no real guest-side speaker.
 * This agent is that speaker: registers mailbox 0x805, polls
 * get-pending 0x806, answers reverse 0x900 NT query / 0x901
 * interop create / 0x902 window input, completes 0x807,
 * unregisters 0x808 on exit. Fail closed every error, bounded
 * poll waits, exact exit codes, no fake success.
 *
 * Portable core (handle + loop over transport vtable) so Linux
 * membrane harness drives identical logic against a labelled
 * in-process mailbox stub. Windows main in rt_lxagent.c opens
 * \\.\lxcore and speaks DeviceIoControl. Membrane label exact:
 * agent exe cross-compiles mingw in container, never run in a
 * guest, driver never loaded. PC run = Mikal go-ahead only. */
#ifndef RT_LXAGENT_H
#define RT_LXAGENT_H

#include "rt_lxflip.h"
#include "rt_lxmailbox.h"

/* Exact exit codes. */
#define RT_AGENT_EXIT_OK            0
#define RT_AGENT_EXIT_OPEN_FAIL     2
#define RT_AGENT_EXIT_REGISTER_FAIL 3
#define RT_AGENT_EXIT_GET_FAIL      4
#define RT_AGENT_EXIT_COMPLETE_FAIL 5
#define RT_AGENT_EXIT_UNREGISTER_FAIL 6
#define RT_AGENT_EXIT_BAD_ARGS      7

/* Guest-truth providers. Windows main wires real ones
 * (RtlGetVersion build, CreateProcess pid); membrane harness
 * wires labelled stubs. NULL provider = fail closed. */
typedef uint32_t (*rt_agent_build_fn)(void *ctx); /* 0 = unknown */
typedef rt_status (*rt_agent_spawn_fn)(void *ctx, const char *path,
                                       uint32_t *pid_out);

struct rt_lxagent_state {
    rt_agent_build_fn build_fn;
    void *build_ctx;
    rt_agent_spawn_fn spawn_fn;
    void *spawn_ctx;
    uint64_t handled;
    uint64_t failed;       /* answered with fail-closed status */
    uint64_t last_window;
    uint32_t last_win_type;
    int32_t last_x, last_y;
    uint32_t last_key_code;
    uint32_t last_key_state;
};

/* Answer one reverse request. Resp always fully set; unknown
 * number / bad payload / missing provider fail closed. */
void rt_lxagent_handle(struct rt_lxagent_state *state,
                       const struct rt_dispatch_req *req,
                       struct rt_dispatch_resp *resp);

/* Mailbox transport. get_pending returns RT_STATUS_WAIT_TIMEOUT
 * when nothing pending (bounded poll), SUCCESS with req filled,
 * anything else is a hard error. */
struct rt_lxagent_transport {
    void *ctx;
    rt_status (*register_agent)(void *ctx);
    rt_status (*get_pending)(void *ctx, struct rt_dispatch_req *req);
    rt_status (*complete_pending)(void *ctx,
                                  const struct rt_dispatch_resp *resp);
    rt_status (*unregister_agent)(void *ctx);
    void (*idle_wait)(void *ctx); /* bounded sleep between polls */
};

/* Register -> loop get/handle/complete -> unregister.
 * max_requests 0 = no request cap; max_idle_polls 0 = no idle cap.
 * Returns RT_AGENT_EXIT_* exactly. Unregister always attempted
 * after successful register, even on get/complete failure. */
int rt_lxagent_run(struct rt_lxagent_state *state,
                   const struct rt_lxagent_transport *transport,
                   uint64_t max_requests, uint64_t max_idle_polls);

#endif
