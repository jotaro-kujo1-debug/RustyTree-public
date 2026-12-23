/* rt_appsplit - application splitter membrane.
 *
 * Mikal order 2026-12-23: one process, split into two pieces and
 * remerged. Execution stays Linux side; the parts Linux always fakes
 * are sent over a little channel to the Windows-kernel side, which
 * finishes that part and hands the result back; stuff Linux can do
 * stays Linux. Same process identity throughout.
 *
 * Shape here: genuine-shape Nt stubs trap through the existing
 * windroid-seam inverted-seccomp trap (../windroid-seam, own code,
 * winDroid MIT pattern credit there). The router below decides per
 * SSN: LOCAL routes are answered on the Linux side in-process;
 * GUEST routes are marshalled copy-in/copy-out over a real TCP
 * loopback channel to a separate guest-answerer process. That guest
 * process is a membrane stand-in for the VM Windows kernel - it is
 * NOT a VM and NOT NK, and nothing here claims otherwise.
 *
 * Guest handles are never exposed raw to the host caller: the router
 * translates guest handle <-> host handle (0xA5000000|slot) and the
 * caller only ever sees the translated value.
 *
 * Membrane SSNs below are chosen for this seam, not claimed to be
 * real Windows syscall numbers. No genuine DLL yet.
 */
#ifndef RT_APPSPLIT_H
#define RT_APPSPLIT_H

#include <stdint.h>
#include "../windroid-seam/rt_wdtrap.h"

/* NTSTATUS (sign-extended in RAX), exact, no zero placeholders. */
#define RT_STATUS_INVALID_HANDLE        ((int64_t)(int32_t)0xC0000008)
#define RT_STATUS_OBJECT_NAME_NOT_FOUND ((int64_t)(int32_t)0xC0000034)
#define RT_STATUS_PIPE_DISCONNECTED     ((int64_t)(int32_t)0xC00000B0)
#define RT_STATUS_BUFFER_TOO_SMALL      ((int64_t)(int32_t)0xC0000023)

/* Membrane SSNs. Route is a property of the SSN, decided by table. */
#define RT_SSN_QUERY_SYSTEM_TIME 0x0100u /* LOCAL: Linux can do this   */
#define RT_SSN_QUERY_PROCESS_ID  0x0101u /* LOCAL: Linux can do this   */
#define RT_SSN_CREATE_KEY        0x0102u /* GUEST: registry truth      */
#define RT_SSN_SET_VALUE_KEY     0x0103u /* GUEST: registry truth      */
#define RT_SSN_QUERY_VALUE_KEY   0x0104u /* GUEST: registry truth      */
#define RT_SSN_CLOSE_KEY         0x0105u /* GUEST: registry truth      */

/* Param structs for guest routes (host pointers; router copies the
 * pointed-to bytes over the channel, never sends raw pointers). */
typedef struct rt_set_value_params {
    const char *value_name;      /* NUL-terminated */
    const uint8_t *data;
    uint32_t data_len;
} rt_set_value_params;

typedef struct rt_query_value_params {
    const char *value_name;      /* NUL-terminated */
    uint8_t *out_buf;
    uint32_t out_cap;
    uint32_t *out_len;           /* receives exact byte length */
} rt_query_value_params;

/* Channel wire format (both ends own code, this header is the
 * contract). Request: header + name bytes + data bytes.
 * Response: header + data bytes. All integers native endian -
 * membrane loopback only, named limit. */
#define RT_APPSPLIT_MAGIC 0x52544153u /* 'RTAS' */
#define RT_APPSPLIT_MAX_NAME 256
#define RT_APPSPLIT_MAX_DATA 1024

typedef struct rt_appsplit_req {
    uint32_t magic;
    uint32_t ssn;
    uint64_t guest_handle; /* guest-side handle, 0 when none */
    uint32_t name_len;
    uint32_t data_len;
} rt_appsplit_req;

typedef struct rt_appsplit_resp {
    uint32_t magic;
    uint32_t data_len;
    int64_t status;
    uint64_t guest_handle; /* raw guest handle, router translates */
} rt_appsplit_resp;

/* Router state counters, exact. */
typedef struct rt_appsplit_counters {
    uint64_t local;        /* answered Linux side            */
    uint64_t guest;        /* sent over channel, answered    */
    uint64_t guest_failed; /* guest route, channel down      */
    uint64_t refused;      /* bad translated handle, unsent  */
    uint64_t unknown;      /* SSN not in route table         */
} rt_appsplit_counters;

/* Connect the channel to the guest answerer on 127.0.0.1:port.
 * Returns 0 on success, -1 on failure (router stays channel-down;
 * guest routes then fail closed, never faked locally). */
int rt_appsplit_connect(uint16_t port);

/* Close the channel. Guest routes after this fail closed with
 * STATUS_PIPE_DISCONNECTED; no silent local fallback, no reconnect
 * magic in the membrane. */
void rt_appsplit_channel_close(void);

/* Trap handler for rt_wdtrap_install: routes one trapped Nt call. */
int64_t rt_appsplit_route(const rt_trap_frame *tf, void *user);

void rt_appsplit_get_counters(rt_appsplit_counters *out);

#endif
