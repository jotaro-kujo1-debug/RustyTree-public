/* rt_lxring.h - lx-flip transport over the existing lx-direct
 * ring v2 shape. Own code, layout reused, not a new protocol:
 * lx-direct/src/lib.rs MAGIC "LXDIRECT" VERSION 2, header 4096,
 * 64 slots x 256, DATA_MAX 240, SHM 69632; header req_head@16
 * reply_head@20 seat_ready@24 rev_req_head@28 rev_reply_head@32;
 * slot seq u64@0 kind u32@8 len u32@12 data@16; four slot banks
 * req/reply/rev-req/rev-reply. pod/lx-doorbell: ring head in
 * shared memory is truth, doorbell/interrupt is only a hint.
 *
 * Membrane: base is a caller-owned shared-memory buffer (test
 * buffer here, ivshmem BAR2 in guest later). Driver never loaded,
 * BAR never mapped by this lane. Bad magic/version/seq/len and
 * unknown service/number fail closed, no fake success. */
#ifndef RT_LXRING_H
#define RT_LXRING_H

#include "rt_lxflip.h"

#define RT_LXRING_MAGIC   0x4c58444952454354ULL /* "LXDIRECT" */
#define RT_LXRING_VERSION 2u
#define RT_LXRING_HEADER_SIZE 4096u
#define RT_LXRING_SLOT_COUNT  64u
#define RT_LXRING_SLOT_SIZE   256u
#define RT_LXRING_DATA_MAX    240u
#define RT_LXRING_SHM_SIZE \
    (RT_LXRING_HEADER_SIZE + 4u * RT_LXRING_SLOT_COUNT * RT_LXRING_SLOT_SIZE)

struct rt_lxring {
    uint8_t *base;
    uint32_t size;
    uint32_t max_polls;
    uint32_t fwd_done; /* host serve cursor */
    uint32_t rev_done; /* guest reverse-serve cursor */
    uint64_t sent_control, sent_data;
    uint64_t served_control, served_data;
    uint64_t bad_frames;
};

/* Seat handler hosted behind the ring (host endpoint serve). */
typedef rt_status (*rt_ring_seat_fn)(void *ctx, uint32_t service,
                                     const uint8_t *payload, uint32_t payload_len,
                                     uint8_t *resp, uint32_t resp_cap,
                                     uint32_t *resp_len);

/* Host/seat side: zero + header, seat_ready published last. */
rt_status rt_lxring_init_header(uint8_t *base, uint32_t size);
/* Either endpoint: validate magic/version/ready, fail closed. */
rt_status rt_lxring_attach(struct rt_lxring *ring, uint8_t *base,
                           uint32_t size, uint32_t max_polls);

uint32_t rt_lxring_req_head(const struct rt_lxring *ring);
uint32_t rt_lxring_reply_head(const struct rt_lxring *ring);
uint32_t rt_lxring_rev_req_head(const struct rt_lxring *ring);
uint32_t rt_lxring_rev_reply_head(const struct rt_lxring *ring);

/* Guest -> host forward send. Signature matches rt_seat_send_fn,
 * ctx is struct rt_lxring*. Payload over DATA_MAX: BUFFER_TOO_SMALL,
 * no frame published, never truncated. */
rt_status rt_lxring_guest_send(void *ctx, uint32_t service,
                               const uint8_t *payload, uint32_t payload_len,
                               uint8_t *resp, uint32_t resp_cap,
                               uint32_t *resp_len);

/* Host serve one forward frame if present. Returns 1 served
 * (error replies count: bad frames get a fail-closed reply so the
 * guest never hangs on garbage), 0 no frame, -1 ring invalid. */
int rt_lxring_host_serve_once(struct rt_lxring *ring,
                              rt_ring_seat_fn seat, void *seat_ctx);

/* Host -> guest reverse send (control/data plane by number).
 * Frame payload args[6] + in; reply status+result+out. */
rt_status rt_lxring_reverse_send(struct rt_lxring *ring, uint32_t number,
                                 const uint64_t args[6],
                                 const uint8_t *in, uint32_t in_len,
                                 uint8_t *out, uint32_t out_cap,
                                 uint32_t *out_len, int64_t *result);

/* Guest serve one reverse frame via the flip core (registered
 * guest handler answers; none registered = NOT_IMPLEMENTED reply).
 * Returns 1 served, 0 no frame, -1 ring invalid. */
int rt_lxring_guest_serve_reverse_once(struct rt_lxring *ring,
                                       struct rt_lxflip *flip);

#endif
