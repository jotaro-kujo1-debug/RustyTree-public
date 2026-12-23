/* Membrane harness: agent core vs in-process mailbox STUB.
 * Stub is labelled stub: queue of reverse requests + captured
 * responses, driver-side semantics only (register once, pending
 * one at a time, complete captures). It is NOT the driver, NOT
 * a guest, NOT LiberNT. Agent logic under test is identical to
 * the mingw exe; build/spawn providers are labelled stubs here,
 * real RtlGetVersion/CreateProcess in the Windows main. */
#include <stdio.h>
#include <string.h>
#include "rt_lxagent.h"

#define QUEUE_MAX 8
struct mailbox_stub {
    int registered;
    struct rt_dispatch_req queue[QUEUE_MAX];
    uint32_t q_head, q_count;
    struct rt_dispatch_resp captured[QUEUE_MAX];
    uint32_t captured_count;
    int fail_register, fail_get, fail_complete, fail_unregister;
    uint32_t register_calls, unregister_calls, get_calls;
};
static rt_status stub_register(void *ctx)
{
    struct mailbox_stub *m = ctx;
    m->register_calls++;
    if (m->fail_register || m->registered)
        return RT_STATUS_INVALID_PARAMETER; /* one agent only */
    m->registered = 1;
    return RT_STATUS_SUCCESS;
}
static rt_status stub_get(void *ctx, struct rt_dispatch_req *req)
{
    struct mailbox_stub *m = ctx;
    m->get_calls++;
    if (!m->registered)
        return RT_STATUS_NOT_IMPLEMENTED;
    if (m->fail_get)
        return RT_STATUS_NOT_IMPLEMENTED;
    if (!m->q_count)
        return RT_STATUS_WAIT_TIMEOUT;
    *req = m->queue[m->q_head];
    m->q_head = (m->q_head + 1) % QUEUE_MAX;
    m->q_count--;
    return RT_STATUS_SUCCESS;
}
static rt_status stub_complete(void *ctx,
                               const struct rt_dispatch_resp *resp)
{
    struct mailbox_stub *m = ctx;
    if (!m->registered || m->fail_complete ||
        m->captured_count >= QUEUE_MAX)
        return RT_STATUS_INVALID_PARAMETER;
    m->captured[m->captured_count++] = *resp;
    return RT_STATUS_SUCCESS;
}
static rt_status stub_unregister(void *ctx)
{
    struct mailbox_stub *m = ctx;
    m->unregister_calls++;
    if (m->fail_unregister || !m->registered)
        return RT_STATUS_INVALID_PARAMETER;
    m->registered = 0;
    return RT_STATUS_SUCCESS;
}
static void stub_idle(void *ctx) { (void)ctx; }

static uint32_t stub_build(void *ctx) { (void)ctx; return 26300; }
static rt_status stub_spawn(void *ctx, const char *path, uint32_t *pid)
{
    uint32_t *next = ctx;
    if (strcmp(path, "notepad.exe") != 0)
        return (rt_status)0xC0000034; /* OBJECT_NAME_NOT_FOUND */
    *pid = (*next)++;
    return RT_STATUS_SUCCESS;
}

static int fails;
#define CHECK(cond, name) do { \
    if (cond) printf("ok %s\n", name); \
    else { printf("FAIL %s\n", name); fails++; } \
} while (0)

static void queue_req(struct mailbox_stub *m, uint32_t number,
                      const void *payload, uint32_t len)
{
    struct rt_dispatch_req *r = &m->queue[(m->q_head + m->q_count) %
                                          QUEUE_MAX];
    memset(r, 0, sizeof(*r));
    r->number = number;
    r->in_len = len;
    if (len)
        memcpy(r->payload, payload, len);
    m->q_count++;
}

int main(void)
{
    struct mailbox_stub m;
    struct rt_lxagent_state state;
    struct rt_lxagent_transport t;
    struct rt_window_input ev;
    uint32_t next_pid = 7000, build = 0;
    int rc;

    memset(&m, 0, sizeof(m));
    memset(&state, 0, sizeof(state));
    state.build_fn = stub_build;
    state.spawn_fn = stub_spawn;
    state.spawn_ctx = &next_pid;
    memset(&t, 0, sizeof(t));
    t.ctx = &m;
    t.register_agent = stub_register;
    t.get_pending = stub_get;
    t.complete_pending = stub_complete;
    t.unregister_agent = stub_unregister;
    t.idle_wait = stub_idle;

    queue_req(&m, RT_REV_NT_QUERY, "build", 6);
    queue_req(&m, RT_REV_CREATE_PROCESS, "notepad.exe", 11);
    memset(&ev, 0, sizeof(ev));
    ev.type = RT_WIN_POINTER; ev.window = 0x10002;
    ev.x = 640; ev.y = 480; ev.code = 1; ev.state = 1;
    queue_req(&m, RT_REV_WINDOW_INPUT, &ev, sizeof(ev));
    queue_req(&m, 0x9FF, NULL, 0); /* unknown: fail closed */

    rc = rt_lxagent_run(&state, &t, 4, 100);
    CHECK(rc == RT_AGENT_EXIT_OK && m.register_calls == 1 &&
          m.unregister_calls == 1 && !m.registered,
          "agent register 0x805 + unregister 0x808, exit 0");
    CHECK(m.captured_count == 4 && state.handled == 4,
          "agent get-pending 0x806 + complete 0x807 x4");
    if (m.captured[0].out_len == 4)
        memcpy(&build, m.captured[0].payload, 4);
    CHECK(m.captured[0].status == 0 && m.captured[0].result == 26300 &&
          build == 26300,
          "agent rev NT query 0x900 -> build 26300");
    CHECK(m.captured[1].status == 0 && m.captured[1].result == 7000,
          "agent rev interop create 0x901 -> pid 7000");
    CHECK(m.captured[2].status == 0 &&
          m.captured[2].result == RT_WIN_POINTER &&
          state.last_window == 0x10002 && state.last_x == 640 &&
          state.last_y == 480,
          "agent rev window input 0x902 -> pointer 640,480");
    CHECK(m.captured[3].status == RT_STATUS_NOT_IMPLEMENTED &&
          m.captured[3].result == 0 && m.captured[3].out_len == 0 &&
          state.failed == 1,
          "agent unknown 0x9ff fails closed NOT_IMPLEMENTED");

    /* Bad window type + unknown query + missing exe: fail closed. */
    {
        struct rt_dispatch_req req;
        struct rt_dispatch_resp resp;
        memset(&req, 0, sizeof(req));
        req.number = RT_REV_WINDOW_INPUT;
        ev.type = 99;
        req.in_len = sizeof(ev);
        memcpy(req.payload, &ev, sizeof(ev));
        rt_lxagent_handle(&state, &req, &resp);
        CHECK(resp.status == RT_STATUS_INVALID_PARAMETER,
              "agent bad window type rejected");
        memset(&req, 0, sizeof(req));
        req.number = RT_REV_NT_QUERY;
        req.in_len = 5;
        memcpy(req.payload, "bogus", 5);
        rt_lxagent_handle(&state, &req, &resp);
        CHECK(resp.status == RT_STATUS_NOT_IMPLEMENTED,
              "agent unknown NT query fails closed");
        memset(&req, 0, sizeof(req));
        req.number = RT_REV_CREATE_PROCESS;
        req.in_len = 8;
        memcpy(req.payload, "nope.exe", 8);
        rt_lxagent_handle(&state, &req, &resp);
        CHECK(resp.status == (rt_status)0xC0000034 && resp.result == 0,
              "agent spawn missing exe fails closed, no fake pid");
        memset(&req, 0, sizeof(req));
        req.number = RT_REV_CREATE_PROCESS;
        req.in_len = RT_LX_MAILBOX_PAYLOAD + 1;
        rt_lxagent_handle(&state, &req, &resp);
        CHECK(resp.status == RT_STATUS_BUFFER_TOO_SMALL,
              "agent oversize in_len rejected BUFFER_TOO_SMALL");
    }

    /* Exact exit codes on transport failure, unregister attempted. */
    {
        struct mailbox_stub m2;
        struct rt_lxagent_state s2;
        struct rt_lxagent_transport t2 = t;
        memset(&s2, 0, sizeof(s2));
        s2.build_fn = stub_build;
        s2.spawn_fn = stub_spawn;
        s2.spawn_ctx = &next_pid;

        memset(&m2, 0, sizeof(m2));
        m2.fail_register = 1;
        t2.ctx = &m2;
        CHECK(rt_lxagent_run(&s2, &t2, 1, 10) ==
                  RT_AGENT_EXIT_REGISTER_FAIL && !m2.registered,
              "agent register failure exit 3");

        memset(&m2, 0, sizeof(m2));
        m2.fail_get = 1;
        CHECK(rt_lxagent_run(&s2, &t2, 1, 10) ==
                  RT_AGENT_EXIT_GET_FAIL && m2.unregister_calls == 1 &&
                  !m2.registered,
              "agent get-pending failure exit 4, unregister attempted");

        memset(&m2, 0, sizeof(m2));
        queue_req(&m2, RT_REV_NT_QUERY, "build", 6);
        m2.fail_complete = 1;
        CHECK(rt_lxagent_run(&s2, &t2, 1, 10) ==
                  RT_AGENT_EXIT_COMPLETE_FAIL &&
                  m2.unregister_calls == 1,
              "agent complete failure exit 5, unregister attempted");

        memset(&m2, 0, sizeof(m2));
        m2.fail_unregister = 1;
        CHECK(rt_lxagent_run(&s2, &t2, 0, 2) ==
                  RT_AGENT_EXIT_UNREGISTER_FAIL,
              "agent unregister failure exit 6");

        memset(&m2, 0, sizeof(m2));
        {
            uint64_t handled_before = s2.handled;
            CHECK(rt_lxagent_run(&s2, &t2, 0, 3) == RT_AGENT_EXIT_OK &&
                  m2.get_calls == 4 && s2.handled == handled_before,
                  "agent idle polls bounded, empty mailbox exit 0");
        }
    }

    printf("agent handled=%llu failed=%llu captured=%u "
           "register=%u unregister=%u\n",
           (unsigned long long)state.handled,
           (unsigned long long)state.failed, m.captured_count,
           m.register_calls, m.unregister_calls);
    printf(fails ? "FAIL lx-agent membrane (%d)\n"
                 : "PASS lx-agent membrane stub-mailbox\n", fails);
    return fails ? 1 : 0;
}
