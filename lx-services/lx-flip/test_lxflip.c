/* Membrane test: dispatch core vs in-process seat STUB.
 * Stub is labelled stub: it implements vmci-seat service ids
 * 1/2/3/4/5/70/80 with minimal in-memory semantics so marshalling
 * round-trips are real. It is NOT the host seat, NOT NK, NOT guest.
 * PC/guest proof pending Mikal go-ahead. */
#include <stdio.h>
#include <string.h>
#include <pthread.h>
#include <sched.h>
#include "rt_lxflip.h"
#include "rt_lxring.h"

struct stub {
    uint32_t next_pid;
    int event_signaled;
    char reg_path[128];
    uint8_t reg_val[64];
    uint32_t reg_len;
};

static rt_status stub_send(void *ctx, uint32_t service,
                           const uint8_t *payload, uint32_t payload_len,
                           uint8_t *resp, uint32_t resp_cap, uint32_t *resp_len)
{
    struct stub *s = ctx;
    const uint8_t *data = payload + 48;
    uint32_t data_len = payload_len - 48;
    rt_status st = RT_STATUS_SUCCESS;
    int64_t result = 0;
    uint32_t out_len = 0;
    (void)resp_cap;
    if (payload_len < 48)
        return RT_STATUS_INVALID_PARAMETER;

    switch (service) {
    case RT_SEAT_CREATE_PROC: /* 5 */
        result = (int64_t)(s->next_pid++);
        memcpy(resp + 12, "pid", 3);
        out_len = 3;
        break;
    case RT_SEAT_PING: /* 70 query-instance */
        result = 1;
        memcpy(resp + 12, "instance-1", 10);
        out_len = 10;
        break;
    case RT_SEAT_REG_SET: /* 2: payload path\0value */
        if (data_len > sizeof(s->reg_path) + sizeof(s->reg_val))
            return RT_STATUS_BUFFER_TOO_SMALL;
        {
            uint32_t plen = (uint32_t)strlen((const char *)data);
            memcpy(s->reg_path, data, plen + 1);
            s->reg_len = data_len - plen - 1;
            memcpy(s->reg_val, data + plen + 1, s->reg_len);
            result = (int64_t)s->reg_len;
        }
        break;
    case RT_SEAT_REG_QUERY: /* 1 */
        if (strcmp((const char *)data, s->reg_path) != 0) {
            st = (rt_status)0xC0000034; /* OBJECT_NAME_NOT_FOUND */
            break;
        }
        memcpy(resp + 12, s->reg_val, s->reg_len);
        out_len = s->reg_len;
        result = (int64_t)s->reg_len;
        break;
    case RT_SEAT_EVENT_SIGNAL: /* 3 */
        s->event_signaled = 1;
        result = 1;
        break;
    case RT_SEAT_EVENT_WAIT: /* 4 */
        if (!s->event_signaled)
            st = RT_STATUS_WAIT_TIMEOUT;
        result = s->event_signaled;
        break;
    case RT_SEAT_REG_ENUM: /* 80 */
        memcpy(resp + 12, s->reg_path, strlen(s->reg_path));
        out_len = (uint32_t)strlen(s->reg_path);
        result = 1;
        break;
    default:
        return RT_STATUS_NOT_IMPLEMENTED;
    }
    memcpy(resp, &st, 4);
    memcpy(resp + 4, &result, 8);
    *resp_len = 12 + out_len;
    return RT_STATUS_SUCCESS;
}

/* Guest STUB for reverse channel: labelled stub, in-memory.
 * Answers NT-only query / interop create / window input shapes.
 * NOT guest NT, NOT LiberNT, NOT PC. */
struct guest_stub {
    uint32_t next_pid;
    uint64_t last_window;
    uint32_t last_win_type;
    int32_t last_x, last_y;
};
static rt_status guest_handle(void *ctx, uint32_t number,
                              const uint64_t args[6],
                              const uint8_t *in, uint32_t in_len,
                              uint8_t *out, uint32_t out_cap,
                              uint32_t *out_len, int64_t *result)
{
    struct guest_stub *g = ctx;
    (void)args;
    *out_len = 0;
    *result = 0;
    switch (number) {
    case RT_REV_NT_QUERY: /* payload query name, answer build */
        if (in_len < 5 || memcmp(in, "build", 5) != 0)
            return RT_STATUS_NOT_IMPLEMENTED;
        if (out_cap < 4)
            return RT_STATUS_BUFFER_TOO_SMALL;
        { uint32_t build = 26300; memcpy(out, &build, 4); }
        *out_len = 4;
        *result = 26300;
        return RT_STATUS_SUCCESS;
    case RT_REV_CREATE_PROCESS: /* interop: payload exe path */
        if (!in_len)
            return RT_STATUS_INVALID_PARAMETER;
        *result = (int64_t)(g->next_pid++);
        return RT_STATUS_SUCCESS;
    case RT_REV_WINDOW_INPUT: {
        struct rt_window_input ev;
        if (in_len != sizeof(ev))
            return RT_STATUS_INVALID_PARAMETER;
        memcpy(&ev, in, sizeof(ev));
        if (ev.type < RT_WIN_CONFIGURE || ev.type > RT_WIN_KEY)
            return RT_STATUS_INVALID_PARAMETER;
        g->last_window = ev.window;
        g->last_win_type = ev.type;
        g->last_x = ev.x;
        g->last_y = ev.y;
        *result = (int64_t)ev.type;
        return RT_STATUS_SUCCESS;
    }
    default:
        return RT_STATUS_NOT_IMPLEMENTED;
    }
}

/* Ring membrane endpoints: host thread serves forward frames to
 * the labelled seat stub, guest-agent thread serves reverse frames
 * through the flip core. Transport is the real lx-direct ring v2
 * layout in a shared buffer; semantics at both ends stay stubs. */
static volatile int ring_stop;
struct host_ep { struct rt_lxring *ring; struct stub *stub; };
struct guest_ep { struct rt_lxring *ring; struct rt_lxflip *flip; };
static void *host_loop(void *arg)
{
    struct host_ep *ep = arg;
    while (!ring_stop) {
        if (!rt_lxring_host_serve_once(ep->ring, stub_send, ep->stub))
            sched_yield();
    }
    return NULL;
}
static void *guest_loop(void *arg)
{
    struct guest_ep *ep = arg;
    while (!ring_stop) {
        if (!rt_lxring_guest_serve_reverse_once(ep->ring, ep->flip))
            sched_yield();
    }
    return NULL;
}

static int fails;
#define CHECK(cond, name) do { \
    if (cond) printf("ok %s\n", name); \
    else { printf("FAIL %s\n", name); fails++; } \
} while (0)

int main(void)
{
    struct stub stub = { .next_pid = 4242 };
    struct rt_lxflip flip;
    struct rt_provider_routines routines;
    uint64_t args[6] = {0};
    uint8_t out[256];
    uint32_t out_len;
    int64_t result;
    rt_status st;

    rt_lxflip_init(&flip, stub_send, &stub, &routines);
    CHECK(routines.size == sizeof(routines) && routines.system_call_dispatch,
          "provider routines table shape");

    st = routines.system_call_dispatch(&flip, RT_LX_CREATE_PROCESS, args,
                                       (const uint8_t *)"oldgame.exe", 11,
                                       out, sizeof(out), &out_len, &result);
    CHECK(st == 0 && result == 4242, "create-process 0x800 -> seat 5 pid");

    st = routines.system_call_dispatch(&flip, RT_LX_QUERY_INSTANCE, args,
                                       NULL, 0, out, sizeof(out), &out_len, &result);
    CHECK(st == 0 && out_len == 10 && memcmp(out, "instance-1", 10) == 0,
          "query-instance 0x802 -> seat 70");

    {
        const char *setp = "HKCU\\Software\\RustyTree\\Width";
        uint8_t buf[128];
        uint32_t plen = (uint32_t)strlen(setp);
        uint32_t val = 1920;
        memcpy(buf, setp, plen + 1);
        memcpy(buf + plen + 1, &val, 4);
        st = routines.system_call_dispatch(&flip, RT_LX_REG_SET, args, buf,
                                           plen + 1 + 4, out, sizeof(out),
                                           &out_len, &result);
        CHECK(st == 0 && result == 4, "reg-set -> seat 2");
        st = routines.system_call_dispatch(&flip, RT_LX_REG_QUERY, args,
                                           (const uint8_t *)setp, plen + 1,
                                           out, sizeof(out), &out_len, &result);
        CHECK(st == 0 && out_len == 4 && memcmp(out, &val, 4) == 0,
              "reg-query -> seat 1 round-trip 1920");
        st = routines.system_call_dispatch(&flip, RT_LX_REG_ENUM, args, NULL, 0,
                                           out, sizeof(out), &out_len, &result);
        CHECK(st == 0 && result == 1 && out_len == plen, "reg-enum -> seat 80");
    }

    st = routines.system_call_dispatch(&flip, RT_LX_EVENT_WAIT_CHECK, args,
                                       (const uint8_t *)"Global\\RtReady", 15,
                                       out, sizeof(out), &out_len, &result);
    CHECK(st == RT_STATUS_WAIT_TIMEOUT, "event wait before signal = timeout");
    st = routines.system_call_dispatch(&flip, RT_LX_EVENT_SIGNAL, args,
                                       (const uint8_t *)"Global\\RtReady", 15,
                                       out, sizeof(out), &out_len, &result);
    CHECK(st == 0, "event-signal -> seat 3");
    st = routines.system_call_dispatch(&flip, RT_LX_EVENT_WAIT_CHECK, args,
                                       (const uint8_t *)"Global\\RtReady", 15,
                                       out, sizeof(out), &out_len, &result);
    CHECK(st == 0 && result == 1, "event wait after signal -> seat 4");

    st = routines.system_call_dispatch(&flip, 0x8FF, args, NULL, 0,
                                       out, sizeof(out), &out_len, &result);
    CHECK(st == RT_STATUS_NOT_IMPLEMENTED && result == 0 && out_len == 0,
          "unknown 0x8ff fails closed NOT_IMPLEMENTED");

    routines.thread_start(&flip);
    routines.thread_exit(&flip);
    routines.process_exit(&flip, 0);
    st = routines.dispatch_exception(&flip, 0xC0000005);
    CHECK(st == RT_STATUS_NOT_IMPLEMENTED, "exception dispatch not wired, honest");

    /* Reverse channel seat->guest, both planes, fail-closed. */
    {
        struct guest_stub guest = { .next_pid = 7000 };
        struct rt_window_input ev;
        uint32_t build = 0;

        st = rt_lxflip_reverse_dispatch(&flip, RT_REV_NT_QUERY, args,
                                        (const uint8_t *)"build", 6,
                                        out, sizeof(out), &out_len, &result);
        CHECK(st == RT_STATUS_NOT_IMPLEMENTED,
              "reverse no guest handler fails closed");

        rt_lxflip_set_guest_handler(&flip, guest_handle, &guest);

        st = rt_lxflip_reverse_dispatch(&flip, RT_REV_NT_QUERY, args,
                                        (const uint8_t *)"build", 6,
                                        out, sizeof(out), &out_len, &result);
        if (out_len == 4) memcpy(&build, out, 4);
        CHECK(st == 0 && result == 26300 && build == 26300,
              "reverse NT query control -> guest build 26300");

        st = rt_lxflip_reverse_dispatch(&flip, RT_REV_CREATE_PROCESS, args,
                                        (const uint8_t *)"notepad.exe", 11,
                                        out, sizeof(out), &out_len, &result);
        CHECK(st == 0 && result == 7000,
              "reverse interop create-process control -> guest pid");

        memset(&ev, 0, sizeof(ev));
        ev.type = RT_WIN_POINTER;
        ev.window = 0x10002;
        ev.x = 640; ev.y = 480; ev.code = 1; ev.state = 1;
        st = rt_lxflip_reverse_dispatch(&flip, RT_REV_WINDOW_INPUT, args,
                                        (const uint8_t *)&ev, sizeof(ev),
                                        out, sizeof(out), &out_len, &result);
        CHECK(st == 0 && guest.last_window == 0x10002 &&
              guest.last_win_type == RT_WIN_POINTER &&
              guest.last_x == 640 && guest.last_y == 480,
              "reverse window input data -> guest pointer 640,480");

        ev.type = 99;
        st = rt_lxflip_reverse_dispatch(&flip, RT_REV_WINDOW_INPUT, args,
                                        (const uint8_t *)&ev, sizeof(ev),
                                        out, sizeof(out), &out_len, &result);
        CHECK(st == RT_STATUS_INVALID_PARAMETER,
              "reverse bad window type rejected by guest stub");

        st = rt_lxflip_reverse_dispatch(&flip, RT_REV_WINDOW_INPUT, args,
                                        (const uint8_t *)&ev, 8,
                                        out, sizeof(out), &out_len, &result);
        CHECK(st == RT_STATUS_INVALID_PARAMETER,
              "reverse short window payload rejected core-side");

        st = rt_lxflip_reverse_dispatch(&flip, 0x9FF, args, NULL, 0,
                                        out, sizeof(out), &out_len, &result);
        CHECK(st == RT_STATUS_NOT_IMPLEMENTED && result == 0 && out_len == 0,
              "reverse unknown 0x9ff fails closed NOT_IMPLEMENTED");

        CHECK(rt_lxflip_plane(RT_LX_CREATE_PROCESS, 0) == RT_PLANE_CONTROL &&
              rt_lxflip_plane(RT_LX_REG_QUERY, 0) == RT_PLANE_DATA &&
              rt_lxflip_plane(RT_REV_CREATE_PROCESS, 1) == RT_PLANE_CONTROL &&
              rt_lxflip_plane(RT_REV_WINDOW_INPUT, 1) == RT_PLANE_DATA &&
              rt_lxflip_plane(0x8FF, 0) == RT_PLANE_UNKNOWN &&
              rt_lxflip_plane(RT_LX_CREATE_PROCESS, 1) == RT_PLANE_UNKNOWN,
              "planes separate control/data, direction-scoped");
    }

    /* Ring transport phase: dispatch frames over lx-direct ring v2
     * shared buffer, forward + reverse, planes separate. */
    {
        static uint8_t ring_mem[RT_LXRING_SHM_SIZE];
        struct rt_lxring ring_guest, ring_host, ring_agent, ring_bad;
        struct stub stub2 = { .next_pid = 4242 };
        struct guest_stub guest2 = { .next_pid = 7000 };
        struct rt_lxflip flip2;
        struct host_ep hep;
        struct guest_ep gep;
        pthread_t host_th, guest_th;
        uint32_t build = 0, head_before;
        struct rt_window_input ev;

        memset(ring_mem, 0, sizeof(ring_mem));
        st = rt_lxring_attach(&ring_bad, ring_mem, sizeof(ring_mem), 1000);
        CHECK(st == RT_STATUS_INVALID_PARAMETER,
              "ring attach zeroed buffer fails closed bad magic");
        CHECK(rt_lxring_init_header(ring_mem, sizeof(ring_mem)) == 0 &&
              rt_lxring_attach(&ring_guest, ring_mem, sizeof(ring_mem),
                               5000000) == 0 &&
              rt_lxring_attach(&ring_host, ring_mem, sizeof(ring_mem),
                               5000000) == 0 &&
              rt_lxring_attach(&ring_agent, ring_mem, sizeof(ring_mem),
                               5000000) == 0 &&
              sizeof(ring_mem) == 69632,
              "ring v2 header init+attach 69632 magic/version/ready");

        rt_lxflip_init(&flip2, rt_lxring_guest_send, &ring_guest, NULL);
        hep.ring = &ring_host; hep.stub = &stub2;
        gep.ring = &ring_agent; gep.flip = &flip2;
        ring_stop = 0;
        pthread_create(&host_th, NULL, host_loop, &hep);
        pthread_create(&guest_th, NULL, guest_loop, &gep);

        st = rt_lxflip_dispatch(&flip2, RT_LX_CREATE_PROCESS, args,
                                (const uint8_t *)"oldgame.exe", 11,
                                out, sizeof(out), &out_len, &result);
        CHECK(st == 0 && result == 4242,
              "ring fwd create-process control -> seat 5 pid");
        st = rt_lxflip_dispatch(&flip2, RT_LX_QUERY_INSTANCE, args, NULL, 0,
                                out, sizeof(out), &out_len, &result);
        CHECK(st == 0 && out_len == 10 &&
              memcmp(out, "instance-1", 10) == 0,
              "ring fwd query-instance control -> seat 70");
        {
            const char *setp = "HKCU\\Software\\RustyTree\\Width";
            uint8_t buf[128];
            uint32_t plen = (uint32_t)strlen(setp), val = 1920;
            memcpy(buf, setp, plen + 1);
            memcpy(buf + plen + 1, &val, 4);
            st = rt_lxflip_dispatch(&flip2, RT_LX_REG_SET, args, buf,
                                    plen + 1 + 4, out, sizeof(out),
                                    &out_len, &result);
            CHECK(st == 0 && result == 4, "ring fwd reg-set data -> seat 2");
            st = rt_lxflip_dispatch(&flip2, RT_LX_REG_QUERY, args,
                                    (const uint8_t *)setp, plen + 1,
                                    out, sizeof(out), &out_len, &result);
            CHECK(st == 0 && out_len == 4 && memcmp(out, &val, 4) == 0,
                  "ring fwd reg-query data round-trip 1920");
            st = rt_lxflip_dispatch(&flip2, RT_LX_REG_ENUM, args, NULL, 0,
                                    out, sizeof(out), &out_len, &result);
            CHECK(st == 0 && result == 1 && out_len == plen,
                  "ring fwd reg-enum data -> seat 80");
        }
        st = rt_lxflip_dispatch(&flip2, RT_LX_EVENT_SIGNAL, args,
                                (const uint8_t *)"Global\\RtReady", 15,
                                out, sizeof(out), &out_len, &result);
        CHECK(st == 0, "ring fwd event-signal data -> seat 3");
        st = rt_lxflip_dispatch(&flip2, RT_LX_EVENT_WAIT_CHECK, args,
                                (const uint8_t *)"Global\\RtReady", 15,
                                out, sizeof(out), &out_len, &result);
        CHECK(st == 0 && result == 1, "ring fwd event-wait data -> seat 4");

        /* Bad frames fail closed over the wire, never fake success. */
        {
            uint8_t frame[48] = {0};
            st = rt_lxring_guest_send(&ring_guest, 999, frame, sizeof(frame),
                                      out, sizeof(out), &out_len);
            CHECK(st == RT_STATUS_NOT_IMPLEMENTED && out_len == 0,
                  "ring unknown service 999 fails closed NOT_IMPLEMENTED");
            head_before = rt_lxring_req_head(&ring_guest);
            {
                uint8_t big[RT_LXRING_DATA_MAX + 1];
                memset(big, 1, sizeof(big));
                st = rt_lxring_guest_send(&ring_guest, RT_SEAT_REG_SET,
                                          big, sizeof(big),
                                          out, sizeof(out), &out_len);
            }
            CHECK(st == RT_STATUS_BUFFER_TOO_SMALL &&
                  rt_lxring_req_head(&ring_guest) == head_before,
                  "ring oversize payload rejected, no frame published");
        }

        /* Reverse over ring: no agent handler first. */
        st = rt_lxring_reverse_send(&ring_host, RT_REV_NT_QUERY, args,
                                    (const uint8_t *)"build", 6,
                                    out, sizeof(out), &out_len, &result);
        CHECK(st == RT_STATUS_NOT_IMPLEMENTED && result == 0,
              "ring rev no guest handler fails closed");
        CHECK(rt_lxflip_register_guest_handler(&flip2, guest_handle,
                                               &guest2) == 0 &&
              rt_lxflip_guest_handler_registered(&flip2) == 1 &&
              rt_lxflip_register_guest_handler(&flip2, guest_handle,
                                               &guest2) ==
                  RT_STATUS_INVALID_PARAMETER,
              "guest handler register once, double-register rejected");

        st = rt_lxring_reverse_send(&ring_host, RT_REV_NT_QUERY, args,
                                    (const uint8_t *)"build", 6,
                                    out, sizeof(out), &out_len, &result);
        if (out_len == 4) memcpy(&build, out, 4);
        CHECK(st == 0 && result == 26300 && build == 26300,
              "ring rev NT query control -> guest build 26300");
        st = rt_lxring_reverse_send(&ring_host, RT_REV_CREATE_PROCESS, args,
                                    (const uint8_t *)"notepad.exe", 11,
                                    out, sizeof(out), &out_len, &result);
        CHECK(st == 0 && result == 7000,
              "ring rev interop create control -> guest pid");
        memset(&ev, 0, sizeof(ev));
        ev.type = RT_WIN_POINTER; ev.window = 0x10002;
        ev.x = 640; ev.y = 480; ev.code = 1; ev.state = 1;
        st = rt_lxring_reverse_send(&ring_host, RT_REV_WINDOW_INPUT, args,
                                    (const uint8_t *)&ev, sizeof(ev),
                                    out, sizeof(out), &out_len, &result);
        CHECK(st == 0 && guest2.last_x == 640 && guest2.last_y == 480,
              "ring rev window input data -> guest pointer 640,480");
        ev.type = 99;
        st = rt_lxring_reverse_send(&ring_host, RT_REV_WINDOW_INPUT, args,
                                    (const uint8_t *)&ev, sizeof(ev),
                                    out, sizeof(out), &out_len, &result);
        CHECK(st == RT_STATUS_INVALID_PARAMETER,
              "ring rev bad window type rejected by guest");
        st = rt_lxring_reverse_send(&ring_host, 0x9FF, args, NULL, 0,
                                    out, sizeof(out), &out_len, &result);
        CHECK(st == RT_STATUS_NOT_IMPLEMENTED && result == 0,
              "ring rev unknown 0x9ff fails closed NOT_IMPLEMENTED");

        CHECK(rt_lxflip_unregister_guest_handler(&flip2) == 0 &&
              rt_lxflip_guest_handler_registered(&flip2) == 0 &&
              rt_lxflip_unregister_guest_handler(&flip2) ==
                  RT_STATUS_INVALID_PARAMETER,
              "guest handler unregister, second unregister rejected");
        st = rt_lxring_reverse_send(&ring_host, RT_REV_NT_QUERY, args,
                                    (const uint8_t *)"build", 6,
                                    out, sizeof(out), &out_len, &result);
        CHECK(st == RT_STATUS_NOT_IMPLEMENTED,
              "ring rev after unregister fails closed again");

        ring_stop = 1;
        pthread_join(host_th, NULL);
        pthread_join(guest_th, NULL);
        CHECK(rt_lxring_req_head(&ring_guest) ==
                  rt_lxring_reply_head(&ring_guest) &&
              rt_lxring_rev_req_head(&ring_guest) ==
                  rt_lxring_rev_reply_head(&ring_guest) &&
              ring_guest.sent_control == 2 && ring_guest.sent_data == 5 &&
              ring_host.served_control == 2 &&
              ring_host.served_data == 5 && ring_host.bad_frames == 1,
              "ring heads drained, fwd planes control2/data5, bad1");
        printf("ring fwd req=%u reply=%u rev req=%u reply=%u "
               "host bad=%llu agent bad=%llu\n",
               rt_lxring_req_head(&ring_guest),
               rt_lxring_reply_head(&ring_guest),
               rt_lxring_rev_req_head(&ring_guest),
               rt_lxring_rev_reply_head(&ring_guest),
               (unsigned long long)ring_host.bad_frames,
               (unsigned long long)ring_agent.bad_frames);
        printf("ring planes guest sent c=%llu d=%llu host served c=%llu "
               "d=%llu rev sent c=%llu d=%llu agent served c=%llu d=%llu\n",
               (unsigned long long)ring_guest.sent_control,
               (unsigned long long)ring_guest.sent_data,
               (unsigned long long)ring_host.served_control,
               (unsigned long long)ring_host.served_data,
               (unsigned long long)ring_host.sent_control,
               (unsigned long long)ring_host.sent_data,
               (unsigned long long)ring_agent.served_control,
               (unsigned long long)ring_agent.served_data);
    }

    printf("fwd dispatches=%llu unknown=%llu control=%llu data=%llu\n",
           (unsigned long long)flip.dispatches,
           (unsigned long long)flip.unknown,
           (unsigned long long)flip.fwd_control,
           (unsigned long long)flip.fwd_data);
    printf("rev dispatches=%llu unknown=%llu control=%llu data=%llu\n",
           (unsigned long long)flip.rev_dispatches,
           (unsigned long long)flip.rev_unknown,
           (unsigned long long)flip.rev_control,
           (unsigned long long)flip.rev_data);
    printf("dispatches=%llu unknown=%llu threads=%llu/%llu process_exits=%llu\n",
           (unsigned long long)flip.dispatches,
           (unsigned long long)flip.unknown,
           (unsigned long long)flip.thread_starts,
           (unsigned long long)flip.thread_exits,
           (unsigned long long)flip.process_exits);
    printf(fails ? "FAIL lx-flip membrane (%d)\n" : "PASS lx-flip membrane stub-seat\n", fails);
    return fails ? 1 : 0;
}
