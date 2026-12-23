/* rt_lxmailbox.h - guest agent mailbox wire shape. Own code.
 * Shared by guest driver skeleton (rt_lxcore_drv.c) and guest
 * agent exe (rt_lxagent.c) so both sides speak identical structs.
 * Function codes in the LXCore-shaped 0x800 block; METHOD_BUFFERED
 * CTL_CODE wrapping happens at each side (kernel/user headers). */
#ifndef RT_LXMAILBOX_H
#define RT_LXMAILBOX_H

#include <stdint.h>

#define RT_LX_FN_QUERY_INSTANCE   0x802u
#define RT_LX_FN_DISPATCH         0x803u
#define RT_LX_FN_REGISTER_AGENT   0x805u
#define RT_LX_FN_GET_PENDING      0x806u
#define RT_LX_FN_COMPLETE_PENDING 0x807u
#define RT_LX_FN_UNREGISTER_AGENT 0x808u

#define RT_LX_MAILBOX_PAYLOAD 512u

struct rt_dispatch_req {
    uint32_t number;   /* RT_REV_* reverse dispatch number */
    uint32_t in_len;   /* valid bytes in payload, <= 512 */
    uint64_t args[6];
    uint8_t payload[RT_LX_MAILBOX_PAYLOAD];
};
struct rt_dispatch_resp {
    int32_t status;    /* rt_status, fail-closed values ride here */
    int64_t result;
    uint32_t out_len;  /* valid bytes in payload, <= 512 */
    uint8_t payload[RT_LX_MAILBOX_PAYLOAD];
};

#endif
