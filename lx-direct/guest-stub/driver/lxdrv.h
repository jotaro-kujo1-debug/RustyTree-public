/*
 * lxdrv.h - RustyTreeLX driver control plane, user/kernel shared.
 *
 * Shape credited to LiberNT lxioctl.h interface facts
 * (donors/libernt-lx.md): a named device, create-process and
 * query-instance IOCTLs, offsets into the input buffer instead of
 * embedded pointers. Codes and structs are ours: function codes
 * 0x900+ under FILE_DEVICE_UNKNOWN, not LiberNT's 0x800 range.
 * No GPL code copied.
 *
 * Device: \Device\RustyTreeLX, user name \\.\RustyTreeLX.
 * Guest thinks this driver is its LXCore provider seat; every
 * dispatch marshals over the ivshmem ring to the Linux host seat.
 */
#ifndef RT_LXDRV_H
#define RT_LXDRV_H

#include <stdint.h>

#define RT_LX_DEVICE_TYPE 0x00000022u /* FILE_DEVICE_UNKNOWN */
#define RT_LX_CTL_CODE(fn) \
    ((RT_LX_DEVICE_TYPE << 16) | (0u << 14) | ((fn) << 2) | 0u) /* METHOD_BUFFERED, FILE_ANY_ACCESS */

#define IOCTL_RT_LX_CREATE_PROCESS RT_LX_CTL_CODE(0x900u)
#define IOCTL_RT_LX_QUERY_INSTANCE RT_LX_CTL_CODE(0x901u)
#define IOCTL_RT_LX_DISPATCH       RT_LX_CTL_CODE(0x902u)

#define RT_LX_CREATE_VERSION 1u
#define RT_LX_CREATE_FLAG_BOOT 0x00000001u
#define RT_LX_CREATE_FLAG_NEW_INSTANCE 0x00000002u

/* Create-process input: fixed header + offset-addressed strings in
 * the same buffer (image path, argv blob), lxioctl shape. */
typedef struct _RT_LX_CREATE_PROCESS_IN {
    uint32_t version;      /* RT_LX_CREATE_VERSION */
    uint32_t flags;        /* RT_LX_CREATE_FLAG_* */
    uint32_t image_offset; /* bytes from struct start */
    uint32_t image_len;
    uint32_t argv_offset;
    uint32_t argv_len;
    uint32_t uid;
    uint32_t gid;
} RT_LX_CREATE_PROCESS_IN;

typedef struct _RT_LX_CREATE_PROCESS_OUT {
    int32_t status;     /* seat status; ACCESS_DENIED if seat unconfigured */
    uint32_t pid;       /* real seat pid on success; 0 otherwise, never faked */
    uint64_t handle_token;
} RT_LX_CREATE_PROCESS_OUT;

typedef struct _RT_LX_QUERY_INSTANCE_OUT {
    uint32_t ring_version;
    uint32_t seat_ready;
    uint32_t bar_mapped;
    uint32_t req_head;
    uint32_t reply_head;
    uint32_t rev_req_head;
    uint32_t rev_reply_head;
    uint32_t provider_registered; /* PsPicoRegisterProvider took us (LiberNT guest) */
} RT_LX_QUERY_INSTANCE_OUT;

/* Dispatch-marshal input: provider dispatch number + args bytes
 * inline after the header. Args capped at ring payload 240. */
typedef struct _RT_LX_DISPATCH_IN {
    uint32_t number;   /* ring service number (1-5 today) */
    uint32_t args_len; /* bytes following this header, <= 240 */
} RT_LX_DISPATCH_IN;

typedef struct _RT_LX_DISPATCH_OUT {
    int32_t status;
    uint32_t payload_len; /* bytes following this header */
} RT_LX_DISPATCH_OUT;

#endif /* RT_LXDRV_H */
