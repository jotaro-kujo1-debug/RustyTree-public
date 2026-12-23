/* rt_lxring.c - ring v2 transport arm. See rt_lxring.h.
 * Compiles Linux + mingw + kernel-ish (memcpy/memset only). */
#include "rt_lxring.h"

#if defined(__KERNEL__) || defined(RT_LXFLIP_KERNEL)
extern void *memcpy(void *, const void *, size_t);
extern void *memset(void *, int, size_t);
#else
#include <string.h>
#endif

#define OFF_MAGIC 0u
#define OFF_VERSION 8u
#define OFF_REQ_HEAD 16u
#define OFF_REPLY_HEAD 20u
#define OFF_SEAT_READY 24u
#define OFF_REV_REQ_HEAD 28u
#define OFF_REV_REPLY_HEAD 32u
#define OFF_REQ_SLOTS RT_LXRING_HEADER_SIZE
#define OFF_REPLY_SLOTS (RT_LXRING_HEADER_SIZE + \
    RT_LXRING_SLOT_COUNT * RT_LXRING_SLOT_SIZE)
#define OFF_REV_REQ_SLOTS (RT_LXRING_HEADER_SIZE + \
    2u * RT_LXRING_SLOT_COUNT * RT_LXRING_SLOT_SIZE)
#define OFF_REV_REPLY_SLOTS (RT_LXRING_HEADER_SIZE + \
    3u * RT_LXRING_SLOT_COUNT * RT_LXRING_SLOT_SIZE)

static void barrier(void) { __sync_synchronize(); }

static uint32_t rd32(const uint8_t *base, uint32_t off)
{
    uint32_t v;
    memcpy(&v, base + off, 4);
    return v;
}
static void wr32(uint8_t *base, uint32_t off, uint32_t v)
{
    memcpy(base + off, &v, 4);
}
static uint64_t rd64(const uint8_t *base, uint32_t off)
{
    uint64_t v;
    memcpy(&v, base + off, 8);
    return v;
}
static void wr64(uint8_t *base, uint32_t off, uint64_t v)
{
    memcpy(base + off, &v, 8);
}
/* Head words are the shared truth: volatile access + barrier. */
static uint32_t head_rd(const uint8_t *base, uint32_t off)
{
    return *(const volatile uint32_t *)(base + off);
}
static void head_wr(uint8_t *base, uint32_t off, uint32_t v)
{
    barrier();
    *(volatile uint32_t *)(base + off) = v;
    barrier();
}

static uint8_t *slot_ptr(uint8_t *base, uint32_t bank, uint32_t seq)
{
    return base + bank + (seq % RT_LXRING_SLOT_COUNT) * RT_LXRING_SLOT_SIZE;
}

static void write_slot(uint8_t *base, uint32_t bank, uint32_t seq,
                       uint32_t kind, const uint8_t *data, uint32_t len)
{
    uint8_t *p = slot_ptr(base, bank, seq);
    wr64(p, 0, seq);
    wr32(p, 8, kind);
    wr32(p, 12, len);
    if (len)
        memcpy(p + 16, data, len);
}

/* Validate one slot. 0 ok; else fail-closed status. */
static rt_status read_slot(uint8_t *base, uint32_t bank, uint32_t seq,
                           uint32_t *kind, uint8_t *data, uint32_t *len)
{
    uint8_t *p = slot_ptr(base, bank, seq);
    uint32_t n;
    if (rd64(p, 0) != seq)
        return RT_STATUS_INVALID_PARAMETER; /* stale/corrupt frame */
    n = rd32(p, 12);
    if (n > RT_LXRING_DATA_MAX)
        return RT_STATUS_INVALID_PARAMETER; /* never clamp garbage */
    *kind = rd32(p, 8);
    *len = n;
    if (n)
        memcpy(data, p + 16, n);
    return RT_STATUS_SUCCESS;
}

static int ring_valid(const struct rt_lxring *ring)
{
    return ring && ring->base && ring->size >= RT_LXRING_SHM_SIZE &&
           rd64(ring->base, OFF_MAGIC) == RT_LXRING_MAGIC &&
           rd32(ring->base, OFF_VERSION) == RT_LXRING_VERSION &&
           head_rd(ring->base, OFF_SEAT_READY) == 1;
}

rt_status rt_lxring_init_header(uint8_t *base, uint32_t size)
{
    if (!base || size < RT_LXRING_SHM_SIZE)
        return RT_STATUS_BUFFER_TOO_SMALL;
    memset(base, 0, RT_LXRING_SHM_SIZE);
    wr64(base, OFF_MAGIC, RT_LXRING_MAGIC);
    wr32(base, OFF_VERSION, RT_LXRING_VERSION);
    head_wr(base, OFF_SEAT_READY, 1); /* published last */
    return RT_STATUS_SUCCESS;
}

rt_status rt_lxring_attach(struct rt_lxring *ring, uint8_t *base,
                           uint32_t size, uint32_t max_polls)
{
    if (!ring || !base)
        return RT_STATUS_INVALID_PARAMETER;
    if (size < RT_LXRING_SHM_SIZE)
        return RT_STATUS_BUFFER_TOO_SMALL;
    memset(ring, 0, sizeof(*ring));
    ring->base = base;
    ring->size = size;
    ring->max_polls = max_polls ? max_polls : 1000000u;
    if (!ring_valid(ring)) {
        ring->base = NULL;
        return RT_STATUS_INVALID_PARAMETER; /* bad magic/version/ready */
    }
    return RT_STATUS_SUCCESS;
}

uint32_t rt_lxring_req_head(const struct rt_lxring *ring)
{ return ring && ring->base ? head_rd(ring->base, OFF_REQ_HEAD) : 0; }
uint32_t rt_lxring_reply_head(const struct rt_lxring *ring)
{ return ring && ring->base ? head_rd(ring->base, OFF_REPLY_HEAD) : 0; }
uint32_t rt_lxring_rev_req_head(const struct rt_lxring *ring)
{ return ring && ring->base ? head_rd(ring->base, OFF_REV_REQ_HEAD) : 0; }
uint32_t rt_lxring_rev_reply_head(const struct rt_lxring *ring)
{ return ring && ring->base ? head_rd(ring->base, OFF_REV_REPLY_HEAD) : 0; }

/* Forward service -> plane. Unknown service = UNKNOWN, fail closed. */
static uint32_t service_plane(uint32_t service)
{
    switch (service) {
    case RT_SEAT_CREATE_PROC:
    case RT_SEAT_PING: return RT_PLANE_CONTROL;
    case RT_SEAT_REG_QUERY:
    case RT_SEAT_REG_SET:
    case RT_SEAT_EVENT_SIGNAL:
    case RT_SEAT_EVENT_WAIT:
    case RT_SEAT_REG_ENUM: return RT_PLANE_DATA;
    default: return RT_PLANE_UNKNOWN;
    }
}

static rt_status wait_reply(struct rt_lxring *ring, uint32_t head_off,
                            uint32_t seq)
{
    uint32_t i;
    for (i = 0; i < ring->max_polls; i++) {
        if (head_rd(ring->base, head_off) > seq) {
            barrier();
            return RT_STATUS_SUCCESS;
        }
    }
    return RT_STATUS_WAIT_TIMEOUT; /* bounded, fail closed */
}

rt_status rt_lxring_guest_send(void *ctx, uint32_t service,
                               const uint8_t *payload, uint32_t payload_len,
                               uint8_t *resp, uint32_t resp_cap,
                               uint32_t *resp_len)
{
    struct rt_lxring *ring = ctx;
    uint8_t data[RT_LXRING_DATA_MAX];
    uint32_t seq, kind = 0, len = 0, plane;
    rt_status st;

    if (!ring_valid(ring) || !resp_len || (payload_len && !payload))
        return RT_STATUS_INVALID_PARAMETER;
    *resp_len = 0;
    if (payload_len > RT_LXRING_DATA_MAX)
        return RT_STATUS_BUFFER_TOO_SMALL; /* no frame, no truncation */
    plane = service_plane(service);
    seq = head_rd(ring->base, OFF_REQ_HEAD);
    write_slot(ring->base, OFF_REQ_SLOTS, seq, service, payload, payload_len);
    head_wr(ring->base, OFF_REQ_HEAD, seq + 1);
    if (plane == RT_PLANE_CONTROL) ring->sent_control++;
    else if (plane == RT_PLANE_DATA) ring->sent_data++;

    st = wait_reply(ring, OFF_REPLY_HEAD, seq);
    if (st != RT_STATUS_SUCCESS)
        return st;
    st = read_slot(ring->base, OFF_REPLY_SLOTS, seq, &kind, data, &len);
    if (st != RT_STATUS_SUCCESS) {
        ring->bad_frames++;
        return st;
    }
    if (kind != (uint32_t)RT_STATUS_SUCCESS)
        return (rt_status)kind; /* host fail-closed reply status */
    if (len > resp_cap)
        return RT_STATUS_BUFFER_TOO_SMALL;
    if (len) {
        if (!resp)
            return RT_STATUS_INVALID_PARAMETER;
        memcpy(resp, data, len);
    }
    *resp_len = len;
    return RT_STATUS_SUCCESS;
}

int rt_lxring_host_serve_once(struct rt_lxring *ring,
                              rt_ring_seat_fn seat, void *seat_ctx)
{
    uint8_t payload[RT_LXRING_DATA_MAX];
    uint8_t resp[RT_LXRING_DATA_MAX];
    uint32_t seq, service = 0, len = 0, resp_len = 0, plane;
    rt_status st;

    if (!ring_valid(ring) || !seat)
        return -1;
    seq = ring->fwd_done;
    if (head_rd(ring->base, OFF_REQ_HEAD) <= seq)
        return 0;
    barrier();
    st = read_slot(ring->base, OFF_REQ_SLOTS, seq, &service, payload, &len);
    plane = (st == RT_STATUS_SUCCESS) ? service_plane(service)
                                      : RT_PLANE_UNKNOWN;
    if (st == RT_STATUS_SUCCESS && plane == RT_PLANE_UNKNOWN)
        st = RT_STATUS_NOT_IMPLEMENTED; /* unknown service, fail closed */
    if (st == RT_STATUS_SUCCESS && len < 48u)
        st = RT_STATUS_INVALID_PARAMETER; /* core frame: args[6] + payload */
    if (st == RT_STATUS_SUCCESS) {
        st = seat(seat_ctx, service, payload, len,
                  resp, sizeof(resp), &resp_len);
        if (st == RT_STATUS_SUCCESS && resp_len > RT_LXRING_DATA_MAX)
            st = RT_STATUS_BUFFER_TOO_SMALL;
    }
    if (st != RT_STATUS_SUCCESS) {
        ring->bad_frames++;
        resp_len = 0;
    } else if (plane == RT_PLANE_CONTROL) {
        ring->served_control++;
    } else {
        ring->served_data++;
    }
    write_slot(ring->base, OFF_REPLY_SLOTS, seq, (uint32_t)st,
               resp, resp_len);
    head_wr(ring->base, OFF_REPLY_HEAD, seq + 1);
    ring->fwd_done = seq + 1;
    return 1;
}

rt_status rt_lxring_reverse_send(struct rt_lxring *ring, uint32_t number,
                                 const uint64_t args[6],
                                 const uint8_t *in, uint32_t in_len,
                                 uint8_t *out, uint32_t out_cap,
                                 uint32_t *out_len, int64_t *result)
{
    uint8_t frame[RT_LXRING_DATA_MAX];
    uint8_t data[RT_LXRING_DATA_MAX];
    uint32_t seq, kind = 0, len = 0, plane;
    rt_status st;
    int i;

    if (!ring_valid(ring) || !args || !out_len || !result ||
        (in_len && !in))
        return RT_STATUS_INVALID_PARAMETER;
    *out_len = 0;
    *result = 0;
    if (48u + in_len > RT_LXRING_DATA_MAX)
        return RT_STATUS_BUFFER_TOO_SMALL;
    for (i = 0; i < 6; i++) {
        uint64_t v = args[i];
        int b;
        for (b = 0; b < 8; b++)
            frame[i * 8 + b] = (uint8_t)(v >> (8 * b));
    }
    if (in_len)
        memcpy(frame + 48, in, in_len);
    plane = rt_lxflip_plane(number, 1);
    seq = head_rd(ring->base, OFF_REV_REQ_HEAD);
    write_slot(ring->base, OFF_REV_REQ_SLOTS, seq, number,
               frame, 48u + in_len);
    head_wr(ring->base, OFF_REV_REQ_HEAD, seq + 1);
    if (plane == RT_PLANE_CONTROL) ring->sent_control++;
    else if (plane == RT_PLANE_DATA) ring->sent_data++;

    st = wait_reply(ring, OFF_REV_REPLY_HEAD, seq);
    if (st != RT_STATUS_SUCCESS)
        return st;
    st = read_slot(ring->base, OFF_REV_REPLY_SLOTS, seq, &kind, data, &len);
    if (st != RT_STATUS_SUCCESS) {
        ring->bad_frames++;
        return st;
    }
    if (len < 12u)
        return kind ? (rt_status)kind : RT_STATUS_BUFFER_TOO_SMALL;
    memcpy(&st, data, 4);
    memcpy(result, data + 4, 8);
    if (len - 12u > out_cap) {
        *result = 0;
        return RT_STATUS_BUFFER_TOO_SMALL;
    }
    if (len > 12u) {
        if (!out)
            return RT_STATUS_INVALID_PARAMETER;
        memcpy(out, data + 12, len - 12u);
    }
    *out_len = len - 12u;
    if (st != RT_STATUS_SUCCESS) { /* error: no payload claim */
        *out_len = 0;
        *result = 0;
    }
    return st;
}

int rt_lxring_guest_serve_reverse_once(struct rt_lxring *ring,
                                       struct rt_lxflip *flip)
{
    uint8_t frame[RT_LXRING_DATA_MAX];
    uint8_t resp[RT_LXRING_DATA_MAX];
    uint8_t out[RT_LXRING_DATA_MAX];
    uint64_t args[6] = {0};
    uint32_t seq, number = 0, len = 0, out_len = 0, plane;
    int64_t result = 0;
    rt_status st;
    int i;

    if (!ring_valid(ring) || !flip)
        return -1;
    seq = ring->rev_done;
    if (head_rd(ring->base, OFF_REV_REQ_HEAD) <= seq)
        return 0;
    barrier();
    st = read_slot(ring->base, OFF_REV_REQ_SLOTS, seq, &number, frame, &len);
    plane = (st == RT_STATUS_SUCCESS) ? rt_lxflip_plane(number, 1)
                                      : RT_PLANE_UNKNOWN;
    if (st == RT_STATUS_SUCCESS && len < 48u)
        st = RT_STATUS_INVALID_PARAMETER;
    if (st == RT_STATUS_SUCCESS) {
        for (i = 0; i < 6; i++) {
            uint64_t v = 0;
            int b;
            for (b = 0; b < 8; b++)
                v |= (uint64_t)frame[i * 8 + b] << (8 * b);
            args[i] = v;
        }
        st = rt_lxflip_reverse_dispatch(flip, number, args, frame + 48,
                                        len - 48u, out, sizeof(out) - 12u,
                                        &out_len, &result);
        if (out_len > sizeof(out) - 12u) {
            st = RT_STATUS_BUFFER_TOO_SMALL;
            out_len = 0;
            result = 0;
        }
    }
    if (st != RT_STATUS_SUCCESS) {
        ring->bad_frames++;
        out_len = 0;
        result = 0;
    } else if (plane == RT_PLANE_CONTROL) {
        ring->served_control++;
    } else if (plane == RT_PLANE_DATA) {
        ring->served_data++;
    }
    memcpy(resp, &st, 4);
    memcpy(resp + 4, &result, 8);
    if (out_len)
        memcpy(resp + 12, out, out_len);
    write_slot(ring->base, OFF_REV_REPLY_SLOTS, seq, (uint32_t)st,
               resp, 12u + out_len);
    head_wr(ring->base, OFF_REV_REPLY_HEAD, seq + 1);
    ring->rev_done = seq + 1;
    return 1;
}
