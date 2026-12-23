/* rt_lxflip.h - LX flip dispatch core. Own code.
 *
 * Relevance: LiberNT LX is a pico provider inside an NT kernel
 * answering Linux syscalls. RustyTree flips it: guest NT/LiberNT
 * thinks the Linux host is its LXCore provider; this core sits in
 * the provider-shaped seat in the guest and forwards each dispatch
 * to the host seat (registry/events/objects/create-process),
 * Linux boss underneath, NK mediator inside the fence.
 *
 * Interface facts used as spec (donors/libernt-lx.md): provider
 * routines table shape {Size, SystemCallDispatch, DispatchException,
 * ThreadStart, ThreadExit, ProcessExit}, one provider only,
 * IOCTL_LX_CREATE_PROCESS 0x800 / QUERY_INSTANCE 0x802, device
 * \\.\lxcore. No LiberNT code copied.
 *
 * Seat service ids are the real vmci-seat table
 * (lx-services/vmci-seat/src/lib.rs): 1 reg-query, 2 reg-set,
 * 3 event-signal, 4 event-wait-check, 5 create-process,
 * 70 seat-ping (query-instance liveness), 80 reg-enum.
 * Unknown dispatch numbers fail closed STATUS_NOT_IMPLEMENTED.
 * No fake success anywhere.
 */
#ifndef RT_LXFLIP_H
#define RT_LXFLIP_H

#include <stdint.h>
#include <stddef.h>

typedef int32_t rt_status;
#define RT_STATUS_SUCCESS        ((rt_status)0x00000000)
#define RT_STATUS_NOT_IMPLEMENTED ((rt_status)0xC0000002)
#define RT_STATUS_INVALID_PARAMETER ((rt_status)0xC000000D)
#define RT_STATUS_BUFFER_TOO_SMALL  ((rt_status)0xC0000023)
#define RT_STATUS_WAIT_TIMEOUT   ((rt_status)258)

/* Dispatch numbers presented to the guest (LXCore-shaped).
 * 0x800/0x802 mirror the IOCTL function codes from the spec;
 * the rest are ours, in the same block. */
#define RT_LX_CREATE_PROCESS   0x800u
#define RT_LX_QUERY_INSTANCE   0x802u
#define RT_LX_REG_QUERY        0x810u
#define RT_LX_REG_SET          0x811u
#define RT_LX_EVENT_SIGNAL     0x812u
#define RT_LX_EVENT_WAIT_CHECK 0x813u
#define RT_LX_REG_ENUM         0x814u

/* Host seat service ids (vmci-seat, real table). */
#define RT_SEAT_REG_QUERY    1u
#define RT_SEAT_REG_SET      2u
#define RT_SEAT_EVENT_SIGNAL 3u
#define RT_SEAT_EVENT_WAIT   4u
#define RT_SEAT_CREATE_PROC  5u
#define RT_SEAT_PING         70u
#define RT_SEAT_REG_ENUM     80u

/* Transport to host seat: send one framed request, get response
 * payload (status i32 LE + data, vmci-seat framing). Implemented
 * by ivshmem ring in guest (unproven), stub in membrane test. */
typedef rt_status (*rt_seat_send_fn)(void *ctx, uint32_t service,
                                     const uint8_t *payload, uint32_t payload_len,
                                     uint8_t *resp, uint32_t resp_cap,
                                     uint32_t *resp_len);

struct rt_lxflip {
    rt_seat_send_fn seat_send;
    void *seat_ctx;
    uint64_t dispatches;
    uint64_t unknown;
    uint64_t thread_starts;
    uint64_t thread_exits;
    uint64_t process_exits;
    uint64_t exceptions;
};

/* Provider routines table, pico-shaped (spec shape, own names). */
struct rt_provider_routines {
    uint32_t size;
    rt_status (*system_call_dispatch)(struct rt_lxflip *self, uint32_t number,
                                      const uint64_t args[6],
                                      const uint8_t *in, uint32_t in_len,
                                      uint8_t *out, uint32_t out_cap,
                                      uint32_t *out_len, int64_t *result);
    rt_status (*dispatch_exception)(struct rt_lxflip *self, uint32_t code);
    void (*thread_start)(struct rt_lxflip *self);
    void (*thread_exit)(struct rt_lxflip *self);
    void (*process_exit)(struct rt_lxflip *self, int64_t status);
};

/* Map dispatch number -> seat service. 0 = unknown, fail closed. */
uint32_t rt_lxflip_seat_service(uint32_t number);

rt_status rt_lxflip_dispatch(struct rt_lxflip *self, uint32_t number,
                             const uint64_t args[6],
                             const uint8_t *in, uint32_t in_len,
                             uint8_t *out, uint32_t out_cap,
                             uint32_t *out_len, int64_t *result);

void rt_lxflip_init(struct rt_lxflip *self, rt_seat_send_fn send, void *ctx,
                    struct rt_provider_routines *routines_out);

#endif
