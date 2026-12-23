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

/* Reverse channel: seat -> guest (symbiosis, NT-facing half).
 * Spec shapes: LXSS Manager broker / interop reverse-launch
 * (host asks guest to create an NT process), reverse NT-only
 * query (vmci-seat REV 101 shape), lxwin host->guest window
 * input (configure/close/focus/pointer/key). Own numbers. */
#define RT_REV_NT_QUERY        0x900u /* control plane */
#define RT_REV_CREATE_PROCESS  0x901u /* control plane, interop */
#define RT_REV_WINDOW_INPUT    0x902u /* data plane, lxwin-shaped */

/* Window input event types (own, lxwin host->guest shape). */
#define RT_WIN_CONFIGURE 1u
#define RT_WIN_CLOSE     2u
#define RT_WIN_FOCUS     3u
#define RT_WIN_POINTER   4u
#define RT_WIN_KEY       5u
struct rt_window_input {
    uint32_t type;      /* RT_WIN_* */
    uint32_t reserved;
    uint64_t window;    /* guest HWND-shaped id */
    int32_t x, y;       /* pointer / configure geometry */
    uint32_t code;      /* keycode / button */
    uint32_t state;     /* pressed/focused flags */
};

/* Planes: control = lifecycle/query/create, data = reg/event/
 * window traffic. Separate counters, separate dispatch tables. */
#define RT_PLANE_UNKNOWN 0u
#define RT_PLANE_CONTROL 1u
#define RT_PLANE_DATA    2u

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

/* Guest-side handler for reverse dispatch: guest agent/driver
 * answers NT-only questions seat cannot. NULL = not registered,
 * reverse dispatch fails closed NOT_IMPLEMENTED. */
typedef rt_status (*rt_guest_handle_fn)(void *ctx, uint32_t number,
                                        const uint64_t args[6],
                                        const uint8_t *in, uint32_t in_len,
                                        uint8_t *out, uint32_t out_cap,
                                        uint32_t *out_len, int64_t *result);

struct rt_lxflip {
    rt_seat_send_fn seat_send;
    void *seat_ctx;
    rt_guest_handle_fn guest_handle;
    void *guest_ctx;
    uint64_t dispatches;
    uint64_t unknown;
    uint64_t rev_dispatches;
    uint64_t rev_unknown;
    uint64_t fwd_control, fwd_data;
    uint64_t rev_control, rev_data;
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

/* Plane of a dispatch number; reverse=1 for seat->guest numbers. */
uint32_t rt_lxflip_plane(uint32_t number, int reverse);

void rt_lxflip_set_guest_handler(struct rt_lxflip *self,
                                 rt_guest_handle_fn handle, void *ctx);

/* Guest agent handler registration: one handler only, no silent
 * replace. Register NULL or double-register fails closed
 * INVALID_PARAMETER; unregister with none registered fails too.
 * Reverse dispatch with none registered: NOT_IMPLEMENTED. */
rt_status rt_lxflip_register_guest_handler(struct rt_lxflip *self,
                                           rt_guest_handle_fn handle,
                                           void *ctx);
rt_status rt_lxflip_unregister_guest_handler(struct rt_lxflip *self);
int rt_lxflip_guest_handler_registered(const struct rt_lxflip *self);

/* Reverse dispatch seat->guest. Unknown number, or no guest
 * handler registered: fail closed NOT_IMPLEMENTED, no fake success. */
rt_status rt_lxflip_reverse_dispatch(struct rt_lxflip *self, uint32_t number,
                                     const uint64_t args[6],
                                     const uint8_t *in, uint32_t in_len,
                                     uint8_t *out, uint32_t out_cap,
                                     uint32_t *out_len, int64_t *result);

#endif
