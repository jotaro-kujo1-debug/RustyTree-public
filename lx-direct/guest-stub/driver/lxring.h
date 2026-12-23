/*
 * lxring.h - ring protocol v2 client core, shared by the kernel
 * driver form (lxdrv.c, Windows/LiberNT guest) and its Linux
 * same-source dispatch test harness.
 *
 * Layout is lx-direct/src/lib.rs byte for byte: header 4096
 * (magic "LXDIRECT", version 2, req/reply/seat_ready/rev heads),
 * 64+64+64+64 fixed 256-byte slots, 240-byte inline payload,
 * total 69632 bytes at ivshmem BAR offset 0 in the pod.
 *
 * Platform hooks the includer provides before including:
 *   rt_lx_memcpy(dst, src, n)   - RtlCopyMemory / memcpy
 *   rt_lx_sleep_ms(ms)          - KeDelayExecutionThread / nanosleep
 *   rt_lx_doorbell(ring)        - BAR0 doorbell write / futex wake
 * Bounded waits everywhere, fail closed. No GPL code; protocol is
 * ours (lx-direct), shape credited in donors/libernt-lx.md.
 */
#ifndef RT_LXRING_H
#define RT_LXRING_H

#include <stdint.h>

#define RT_LX_MAGIC 0x4c58444952454354ULL /* "LXDIRECT" */
#define RT_LX_VERSION 2u
#define RT_LX_SLOT_COUNT 64u
#define RT_LX_SLOT_SIZE 256u
#define RT_LX_DATA_MAX 240u
#define RT_LX_HEADER_SIZE 4096u
#define RT_LX_SHM_SIZE (RT_LX_HEADER_SIZE + 4u * RT_LX_SLOT_COUNT * RT_LX_SLOT_SIZE)

#define RT_LX_OFF_MAGIC 0u
#define RT_LX_OFF_VERSION 8u
#define RT_LX_OFF_REQ_HEAD 16u
#define RT_LX_OFF_REPLY_HEAD 20u
#define RT_LX_OFF_SEAT_READY 24u
#define RT_LX_OFF_REV_REQ_HEAD 28u
#define RT_LX_OFF_REV_REPLY_HEAD 32u
/* Header 40..56 reserved: doorbell peer publish (seat peer id
 * @40, guest peer id @44, vector count @48, reserved @52).
 * Zero until ivshmem-doorbell lands; polling never touches. */
#define RT_LX_OFF_PEER_ID_SEAT 40u
#define RT_LX_OFF_PEER_ID_GUEST 44u
#define RT_LX_OFF_DOORBELL_VECTORS 48u
#define RT_LX_OFF_HEADER_RESERVED_END 56u
#define RT_LX_OFF_REQ_SLOTS RT_LX_HEADER_SIZE
#define RT_LX_OFF_REPLY_SLOTS (RT_LX_HEADER_SIZE + RT_LX_SLOT_COUNT * RT_LX_SLOT_SIZE)

#define RT_SVC_REG_QUERY 1u
#define RT_SVC_REG_SET 2u
#define RT_SVC_EVENT_SIGNAL 3u
#define RT_SVC_EVENT_WAIT_CHECK 4u
/* Create-process control plane (WSL-interop shape flipped):
 * payload exe NUL cwd NUL arg NUL...; seat validates root +
 * allowlist, spawns real child, replies "pid=<n>". Unconfigured
 * seat denies STATUS_ACCESS_DENIED; pid never faked. */
#define RT_SVC_CREATE_PROCESS 5u
#define RT_SVC_FILE_LIST 24u
#define RT_SVC_FILE_DELETE 25u
#define RT_SVC_FILE_RENAME 26u
#define RT_SVC_FILE_STAT 27u
#define RT_SVC_STDIO_POLL 40u
#define RT_SVC_STDIN_WRITE 41u
#define RT_SVC_STDIN_CLOSE 42u
#define RT_SVC_STDIO_WAIT 43u
#define RT_SVC_REG_ENUM_KEYS 50u
#define RT_SVC_REG_ENUM_VALUES 51u
#define RT_SVC_REG_QUERY_VALUE 52u
#define RT_SVC_REG_SET_VALUE 53u
#define RT_SVC_REG_DELETE_VALUE 54u
#define RT_SVC_REG_DELETE_KEY 55u
#define RT_SVC_REG_NOTIFY_REGISTER 56u
#define RT_SVC_REG_NOTIFY_POLL 57u
#define RT_SVC_REG_CREATE_KEY 58u
#define RT_REV_NT_QUERY_VERSION 101u

#define RT_STATUS_OK 0
#define RT_STATUS_NOT_IMPLEMENTED ((int32_t)0xC0000002u)
#define RT_STATUS_INVALID_PARAMETER ((int32_t)0xC000000Du)
#define RT_STATUS_ACCESS_DENIED ((int32_t)0xC0000022u)
#define RT_STATUS_DEVICE_NOT_READY ((int32_t)0xC00000A3u)
#define RT_STATUS_IO_TIMEOUT ((int32_t)0xC00000B5u)
#define RT_WAIT_TIMEOUT_STATUS 258

#define RT_LX_CALL_TIMEOUT_MS 2000u

static volatile uint32_t *rt_lx_word(uint8_t *ring, uint32_t off)
{
    return (volatile uint32_t *)(ring + off);
}

static uint32_t rt_lx_load(uint8_t *ring, uint32_t off)
{
    return *rt_lx_word(ring, off);
}

static void rt_lx_store(uint8_t *ring, uint32_t off, uint32_t v)
{
    *rt_lx_word(ring, off) = v;
}

/* 1 when magic/version/seat-ready all check out. Fail closed else. */
static int rt_lx_ring_ready(uint8_t *ring)
{
    uint64_t magic;
    uint32_t version;
    if (!ring)
        return 0;
    rt_lx_memcpy(&magic, ring + RT_LX_OFF_MAGIC, 8);
    rt_lx_memcpy(&version, ring + RT_LX_OFF_VERSION, 4);
    return magic == RT_LX_MAGIC && version == RT_LX_VERSION &&
           rt_lx_load(ring, RT_LX_OFF_SEAT_READY) == 1;
}

static void rt_lx_write_slot(uint8_t *ring, uint32_t base, uint32_t seq,
                             uint32_t kind, const void *data, uint32_t len)
{
    uint8_t *p = ring + base + (seq % RT_LX_SLOT_COUNT) * RT_LX_SLOT_SIZE;
    uint64_t s = seq;
    uint32_t n = len > RT_LX_DATA_MAX ? RT_LX_DATA_MAX : len;
    rt_lx_memcpy(p, &s, 8);
    rt_lx_memcpy(p + 8, &kind, 4);
    rt_lx_memcpy(p + 12, &n, 4);
    if (n)
        rt_lx_memcpy(p + 16, data, n);
}

static uint32_t rt_lx_read_slot(uint8_t *ring, uint32_t base, uint32_t seq,
                                uint8_t *out, uint32_t *len_out)
{
    uint8_t *p = ring + base + (seq % RT_LX_SLOT_COUNT) * RT_LX_SLOT_SIZE;
    uint32_t kind, n;
    rt_lx_memcpy(&kind, p + 8, 4);
    rt_lx_memcpy(&n, p + 12, 4);
    if (n > RT_LX_DATA_MAX)
        n = RT_LX_DATA_MAX;
    rt_lx_memcpy(out, p + 16, n);
    *len_out = n;
    return kind;
}

/*
 * Dispatch marshal: one (number, args) pair into one ring slot,
 * bounded wait for the seat reply, status/payload back out.
 * This is the provider-seat dispatch shape (number+args in,
 * result out) with the ring as transport instead of a ring-0
 * function call. Caller serializes: ring is SPSC, one client.
 * Oversize args are rejected, never truncated silently.
 */
static int32_t rt_lx_dispatch(uint8_t *ring, uint32_t number,
                              const void *args, uint32_t args_len,
                              uint8_t *payload, uint32_t *payload_len,
                              uint32_t timeout_ms)
{
    uint32_t seq, waited;
    if (!rt_lx_ring_ready(ring))
        return RT_STATUS_DEVICE_NOT_READY;
    if (args_len > RT_LX_DATA_MAX)
        return RT_STATUS_INVALID_PARAMETER;
    seq = rt_lx_load(ring, RT_LX_OFF_REQ_HEAD);
    rt_lx_write_slot(ring, RT_LX_OFF_REQ_SLOTS, seq, number, args, args_len);
    rt_lx_store(ring, RT_LX_OFF_REQ_HEAD, seq + 1);
    rt_lx_doorbell(ring);
    for (waited = 0;; waited++) {
        if (rt_lx_load(ring, RT_LX_OFF_REPLY_HEAD) > seq) {
            uint32_t kind = rt_lx_read_slot(ring, RT_LX_OFF_REPLY_SLOTS,
                                            seq, payload, payload_len);
            return (int32_t)kind;
        }
        if (waited >= timeout_ms)
            return RT_STATUS_IO_TIMEOUT;
        rt_lx_sleep_ms(1);
    }
}

#endif /* RT_LXRING_H */
