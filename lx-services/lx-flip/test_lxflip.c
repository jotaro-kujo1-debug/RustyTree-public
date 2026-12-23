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

    printf("dispatches=%llu unknown=%llu threads=%llu/%llu process_exits=%llu\n",
           (unsigned long long)flip.dispatches,
           (unsigned long long)flip.unknown,
           (unsigned long long)flip.thread_starts,
           (unsigned long long)flip.thread_exits,
           (unsigned long long)flip.process_exits);
    printf(fails ? "FAIL lx-flip membrane (%d)\n" : "PASS lx-flip membrane stub-seat\n", fails);
    return fails ? 1 : 0;
}
