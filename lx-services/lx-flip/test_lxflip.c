/* Membrane test: dispatch core vs in-process seat STUB.
 * Stub is labelled stub: it implements vmci-seat service ids
 * 1/2/3/4/5/70/80 with minimal in-memory semantics so marshalling
 * round-trips are real. It is NOT the host seat, NOT NK, NOT guest.
 * PC/guest proof pending Mikal go-ahead. */
#include <stdio.h>
#include <string.h>
#include "rt_lxflip.h"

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
