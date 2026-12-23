/* rt_lxflip.c - dispatch core. Compiles Linux + mingw + kernel-ish
 * (no libc beyond memcpy/memset, which kernel provides). Own code. */
#include "rt_lxflip.h"

#if defined(__KERNEL__) || defined(RT_LXFLIP_KERNEL)
extern void *memcpy(void *, const void *, size_t);
extern void *memset(void *, int, size_t);
#else
#include <string.h>
#endif

uint32_t rt_lxflip_seat_service(uint32_t number)
{
    switch (number) {
    case RT_LX_CREATE_PROCESS:   return RT_SEAT_CREATE_PROC;
    case RT_LX_QUERY_INSTANCE:   return RT_SEAT_PING;
    case RT_LX_REG_QUERY:        return RT_SEAT_REG_QUERY;
    case RT_LX_REG_SET:          return RT_SEAT_REG_SET;
    case RT_LX_EVENT_SIGNAL:     return RT_SEAT_EVENT_SIGNAL;
    case RT_LX_EVENT_WAIT_CHECK: return RT_SEAT_EVENT_WAIT;
    case RT_LX_REG_ENUM:         return RT_SEAT_REG_ENUM;
    default:                     return 0;
    }
}

/* Wire payload: args[6] as 6x u64 LE, then caller payload bytes.
 * Response: status i32 LE, result i64 LE, then data bytes.
 * Seat stub / real seat both speak this inside vmci-seat framing. */
#define RT_HDR_ARGS 48u
#define RT_HDR_RESP 12u
#define RT_MAX_PAYLOAD 4096u

rt_status rt_lxflip_dispatch(struct rt_lxflip *self, uint32_t number,
                             const uint64_t args[6],
                             const uint8_t *in, uint32_t in_len,
                             uint8_t *out, uint32_t out_cap,
                             uint32_t *out_len, int64_t *result)
{
    uint8_t req[RT_HDR_ARGS + RT_MAX_PAYLOAD];
    uint8_t resp[RT_HDR_RESP + RT_MAX_PAYLOAD];
    uint32_t service, resp_len = 0, data_len;
    rt_status st;
    int i;

    if (!self || !self->seat_send || !args || !out_len || !result)
        return RT_STATUS_INVALID_PARAMETER;
    if (in_len > RT_MAX_PAYLOAD || (in_len && !in))
        return RT_STATUS_INVALID_PARAMETER;
    *out_len = 0;
    *result = 0;
    self->dispatches++;

    service = rt_lxflip_seat_service(number);
    if (!service) {
        self->unknown++;
        return RT_STATUS_NOT_IMPLEMENTED; /* fail closed, no fake success */
    }
    if (rt_lxflip_plane(number, 0) == RT_PLANE_CONTROL)
        self->fwd_control++;
    else
        self->fwd_data++;

    for (i = 0; i < 6; i++) {
        uint64_t v = args[i];
        int b;
        for (b = 0; b < 8; b++)
            req[i * 8 + b] = (uint8_t)(v >> (8 * b));
    }
    if (in_len)
        memcpy(req + RT_HDR_ARGS, in, in_len);

    st = self->seat_send(self->seat_ctx, service, req, RT_HDR_ARGS + in_len,
                         resp, sizeof(resp), &resp_len);
    if (st != RT_STATUS_SUCCESS)
        return st;
    if (resp_len < RT_HDR_RESP)
        return RT_STATUS_BUFFER_TOO_SMALL;

    memcpy(&st, resp, 4);
    memcpy(result, resp + 4, 8);
    data_len = resp_len - RT_HDR_RESP;
    if (data_len > out_cap)
        return RT_STATUS_BUFFER_TOO_SMALL;
    if (data_len) {
        if (!out)
            return RT_STATUS_INVALID_PARAMETER;
        memcpy(out, resp + RT_HDR_RESP, data_len);
    }
    *out_len = data_len;
    return st;
}

static rt_status rt_dispatch_exception(struct rt_lxflip *self, uint32_t code)
{
    (void)code;
    if (self)
        self->exceptions++;
    return RT_STATUS_NOT_IMPLEMENTED; /* guest exception path not wired */
}
static void rt_thread_start(struct rt_lxflip *self) { if (self) self->thread_starts++; }
static void rt_thread_exit(struct rt_lxflip *self)  { if (self) self->thread_exits++; }
static void rt_process_exit(struct rt_lxflip *self, int64_t s)
{
    (void)s;
    if (self) self->process_exits++;
}

void rt_lxflip_init(struct rt_lxflip *self, rt_seat_send_fn send, void *ctx,
                    struct rt_provider_routines *routines_out)
{
    memset(self, 0, sizeof(*self));
    self->seat_send = send;
    self->seat_ctx = ctx;
    if (routines_out) {
        memset(routines_out, 0, sizeof(*routines_out));
        routines_out->size = (uint32_t)sizeof(*routines_out);
        routines_out->system_call_dispatch = rt_lxflip_dispatch;
        routines_out->dispatch_exception = rt_dispatch_exception;
        routines_out->thread_start = rt_thread_start;
        routines_out->thread_exit = rt_thread_exit;
        routines_out->process_exit = rt_process_exit;
    }
}

uint32_t rt_lxflip_plane(uint32_t number, int reverse)
{
    if (reverse) {
        switch (number) {
        case RT_REV_NT_QUERY:
        case RT_REV_CREATE_PROCESS: return RT_PLANE_CONTROL;
        case RT_REV_WINDOW_INPUT:   return RT_PLANE_DATA;
        default:                    return RT_PLANE_UNKNOWN;
        }
    }
    switch (number) {
    case RT_LX_CREATE_PROCESS:
    case RT_LX_QUERY_INSTANCE: return RT_PLANE_CONTROL;
    case RT_LX_REG_QUERY:
    case RT_LX_REG_SET:
    case RT_LX_EVENT_SIGNAL:
    case RT_LX_EVENT_WAIT_CHECK:
    case RT_LX_REG_ENUM:       return RT_PLANE_DATA;
    default:                   return RT_PLANE_UNKNOWN;
    }
}

void rt_lxflip_set_guest_handler(struct rt_lxflip *self,
                                 rt_guest_handle_fn handle, void *ctx)
{
    if (!self)
        return;
    self->guest_handle = handle;
    self->guest_ctx = ctx;
}

rt_status rt_lxflip_register_guest_handler(struct rt_lxflip *self,
                                           rt_guest_handle_fn handle,
                                           void *ctx)
{
    if (!self || !handle || self->guest_handle)
        return RT_STATUS_INVALID_PARAMETER; /* one handler, no replace */
    self->guest_handle = handle;
    self->guest_ctx = ctx;
    return RT_STATUS_SUCCESS;
}

rt_status rt_lxflip_unregister_guest_handler(struct rt_lxflip *self)
{
    if (!self || !self->guest_handle)
        return RT_STATUS_INVALID_PARAMETER;
    self->guest_handle = NULL;
    self->guest_ctx = NULL;
    return RT_STATUS_SUCCESS;
}

int rt_lxflip_guest_handler_registered(const struct rt_lxflip *self)
{
    return self && self->guest_handle ? 1 : 0;
}

/* Reverse channel seat->guest: symbiosis NT-facing half.
 * Control plane (NT query, interop create-process) and data
 * plane (window input) dispatch through separate plane counts;
 * unknown numbers and unregistered guest handler fail closed. */
rt_status rt_lxflip_reverse_dispatch(struct rt_lxflip *self, uint32_t number,
                                     const uint64_t args[6],
                                     const uint8_t *in, uint32_t in_len,
                                     uint8_t *out, uint32_t out_cap,
                                     uint32_t *out_len, int64_t *result)
{
    uint32_t plane;
    rt_status st;

    if (!self || !args || !out_len || !result)
        return RT_STATUS_INVALID_PARAMETER;
    if (in_len > RT_MAX_PAYLOAD || (in_len && !in))
        return RT_STATUS_INVALID_PARAMETER;
    if (number == RT_REV_WINDOW_INPUT &&
        in_len != sizeof(struct rt_window_input))
        return RT_STATUS_INVALID_PARAMETER;
    *out_len = 0;
    *result = 0;
    self->rev_dispatches++;

    plane = rt_lxflip_plane(number, 1);
    if (plane == RT_PLANE_UNKNOWN) {
        self->rev_unknown++;
        return RT_STATUS_NOT_IMPLEMENTED; /* fail closed */
    }
    if (!self->guest_handle)
        return RT_STATUS_NOT_IMPLEMENTED; /* no guest agent yet, honest */
    if (plane == RT_PLANE_CONTROL)
        self->rev_control++;
    else
        self->rev_data++;

    st = self->guest_handle(self->guest_ctx, number, args, in, in_len,
                            out, out_cap, out_len, result);
    if (*out_len > out_cap) { /* handler lied about length */
        *out_len = 0;
        *result = 0;
        return RT_STATUS_BUFFER_TOO_SMALL;
    }
    return st;
}
