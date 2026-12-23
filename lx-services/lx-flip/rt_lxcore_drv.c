/* rt_lxcore_drv.c - guest-side LXCore-shaped wrapper driver skeleton.
 * Own code. Presents \\.\lxcore to the guest; dispatch forwards to
 * host seat via ivshmem ring. Guest thinks host is its LXCore.
 *
 * MEMBRANE LABEL, exact: this cross-compiles with mingw DDK headers.
 * It has NEVER loaded in any guest. ivshmem BAR2 is never mapped
 * here, so ring send fails closed NOT_IMPLEMENTED. LiberNT guest
 * route per code check: in-tree lxcore is a service-load driver
 * registering PsPicoRegisterProvider, no INF/test-signing in the
 * subsystem tree; that gate is stock Windows only, not a LiberNT
 * gap. Remaining: BAR2 mapping in the LiberNT guest, pico
 * registration, Mikal go-ahead PC run. Guest agent exe
 * (rt_lxagent.c) now speaks the mailbox; still never run.
 */
#define RT_LXFLIP_KERNEL 1
#include <ntddk.h>
#include "rt_lxflip.h"
#include "rt_lxring.h"
#include "rt_lxmailbox.h"

/* IOCTLs: function codes 0x800/0x802 from spec, METHOD_BUFFERED. */
#define RT_IOCTL_LX_CREATE_PROCESS \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x800, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_QUERY_INSTANCE \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x802, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_DISPATCH \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x803, METHOD_BUFFERED, FILE_ANY_ACCESS)
/* Reverse channel seat->guest (symbiosis): NT query, interop
 * create, window input. Guest agent registers (0x805), polls the
 * pending reverse request (0x806), completes it (0x807),
 * unregisters (0x808). No agent registered: handler fails closed
 * NOT_IMPLEMENTED, no fake answer. Direct reverse dispatch IOCTL
 * 0x804 stays for the agent/driver path into the same core. */
#define RT_IOCTL_LX_REVERSE_DISPATCH \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x804, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_REGISTER_AGENT \
    CTL_CODE(FILE_DEVICE_UNKNOWN, RT_LX_FN_REGISTER_AGENT, \
             METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_GET_PENDING \
    CTL_CODE(FILE_DEVICE_UNKNOWN, RT_LX_FN_GET_PENDING, \
             METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_COMPLETE_PENDING \
    CTL_CODE(FILE_DEVICE_UNKNOWN, RT_LX_FN_COMPLETE_PENDING, \
             METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_UNREGISTER_AGENT \
    CTL_CODE(FILE_DEVICE_UNKNOWN, RT_LX_FN_UNREGISTER_AGENT, \
             METHOD_BUFFERED, FILE_ANY_ACCESS)
/* rt_dispatch_req/resp wire structs: rt_lxmailbox.h, shared
 * verbatim with guest agent exe rt_lxagent.c. */

static struct rt_lxflip g_flip;
static struct rt_provider_routines g_routines;
static struct rt_lxring g_ring;
static volatile void *g_ivshmem_bar; /* BAR2: never mapped yet */

/* Guest agent mailbox: one pending reverse request at a time.
 * state 0 none, 1 pending for agent, 2 completed by agent. */
static volatile LONG g_agent_registered;
static volatile LONG g_pending_state;
static struct rt_dispatch_req g_pending_req;
static struct rt_dispatch_resp g_pending_resp;

static rt_status rt_guest_agent_handle(void *ctx, uint32_t number,
                                       const uint64_t args[6],
                                       const uint8_t *in, uint32_t in_len,
                                       uint8_t *out, uint32_t out_cap,
                                       uint32_t *out_len, int64_t *result)
{
    uint32_t i;
    (void)ctx;
    *out_len = 0;
    *result = 0;
    if (!g_agent_registered)
        return RT_STATUS_NOT_IMPLEMENTED; /* no agent, fail closed */
    if (in_len > sizeof(g_pending_req.payload))
        return RT_STATUS_BUFFER_TOO_SMALL;
    if (InterlockedCompareExchange(&g_pending_state, 1, 0) != 0)
        return RT_STATUS_WAIT_TIMEOUT; /* mailbox busy, no overwrite */
    g_pending_req.number = number;
    g_pending_req.in_len = in_len;
    for (i = 0; i < 6; i++)
        g_pending_req.args[i] = args[i];
    if (in_len)
        RtlCopyMemory(g_pending_req.payload, in, in_len);
    for (i = 0; i < 1000000u; i++) {
        if (g_pending_state == 2)
            break;
        KeStallExecutionProcessor(1);
    }
    if (g_pending_state != 2) {
        InterlockedExchange(&g_pending_state, 0);
        return RT_STATUS_WAIT_TIMEOUT; /* agent never answered */
    }
    if (g_pending_resp.out_len > out_cap) {
        InterlockedExchange(&g_pending_state, 0);
        return RT_STATUS_BUFFER_TOO_SMALL;
    }
    if (g_pending_resp.out_len)
        RtlCopyMemory(out, g_pending_resp.payload,
                      g_pending_resp.out_len);
    *out_len = g_pending_resp.out_len;
    *result = g_pending_resp.result;
    InterlockedExchange(&g_pending_state, 0);
    return g_pending_resp.status;
}

/* Seat transport over ivshmem ring v2 (lx-direct layout, BAR2
 * offset 0). BAR never mapped in skeleton: fails closed. Once
 * mapped, attach validates magic/version/ready before any frame. */
static rt_status rt_seat_send_ivshmem(void *ctx, uint32_t service,
                                      const uint8_t *payload, uint32_t payload_len,
                                      uint8_t *resp, uint32_t resp_cap,
                                      uint32_t *resp_len)
{
    (void)ctx;
    if (!g_ivshmem_bar)
        return RT_STATUS_NOT_IMPLEMENTED; /* honest: BAR not mapped */
    if (!g_ring.base &&
        rt_lxring_attach(&g_ring, (uint8_t *)g_ivshmem_bar,
                         RT_LXRING_SHM_SIZE, 1000000u) != RT_STATUS_SUCCESS)
        return RT_STATUS_INVALID_PARAMETER;
    return rt_lxring_guest_send(&g_ring, service, payload, payload_len,
                                resp, resp_cap, resp_len);
}

static NTSTATUS RtDispatch(PDEVICE_OBJECT dev, PIRP irp)
{
    PIO_STACK_LOCATION stack = IoGetCurrentIrpStackLocation(irp);
    NTSTATUS status = STATUS_NOT_IMPLEMENTED;
    ULONG_PTR info = 0;
    (void)dev;

    if (stack->MajorFunction == IRP_MJ_CREATE ||
        stack->MajorFunction == IRP_MJ_CLOSE) {
        status = STATUS_SUCCESS;
    } else if (stack->MajorFunction == IRP_MJ_DEVICE_CONTROL) {
        ULONG code = stack->Parameters.DeviceIoControl.IoControlCode;
        ULONG in_len = stack->Parameters.DeviceIoControl.InputBufferLength;
        ULONG out_len = stack->Parameters.DeviceIoControl.OutputBufferLength;
        struct rt_dispatch_req *req = irp->AssociatedIrp.SystemBuffer;
        struct rt_dispatch_resp *resp = irp->AssociatedIrp.SystemBuffer;
        uint32_t number = 0;

        if (code == RT_IOCTL_LX_REGISTER_AGENT) {
            status = InterlockedCompareExchange(&g_agent_registered, 1, 0)
                         ? STATUS_INVALID_PARAMETER : STATUS_SUCCESS;
        } else if (code == RT_IOCTL_LX_UNREGISTER_AGENT) {
            InterlockedExchange(&g_agent_registered, 0);
            InterlockedExchange(&g_pending_state, 0);
            status = STATUS_SUCCESS;
        } else if (code == RT_IOCTL_LX_GET_PENDING) {
            if (!g_agent_registered)
                status = STATUS_NOT_IMPLEMENTED;
            else if (g_pending_state != 1)
                status = STATUS_TIMEOUT;
            else if (out_len < sizeof(*req))
                status = STATUS_BUFFER_TOO_SMALL;
            else {
                *req = g_pending_req;
                info = sizeof(*req);
                status = STATUS_SUCCESS;
            }
        } else if (code == RT_IOCTL_LX_COMPLETE_PENDING) {
            if (!g_agent_registered || g_pending_state != 1 ||
                in_len < sizeof(*resp))
                status = STATUS_INVALID_PARAMETER;
            else {
                g_pending_resp = *resp;
                InterlockedExchange(&g_pending_state, 2);
                status = STATUS_SUCCESS;
            }
        } else if (code == RT_IOCTL_LX_CREATE_PROCESS) number = RT_LX_CREATE_PROCESS;
        else if (code == RT_IOCTL_LX_QUERY_INSTANCE) number = RT_LX_QUERY_INSTANCE;
        else if ((code == RT_IOCTL_LX_DISPATCH ||
                  code == RT_IOCTL_LX_REVERSE_DISPATCH) &&
                 in_len >= sizeof(*req))
            number = req->number;

        if (!number && code >= RT_IOCTL_LX_REGISTER_AGENT &&
            code <= RT_IOCTL_LX_UNREGISTER_AGENT) {
            /* agent mailbox IOCTL handled above */
        } else if (number && in_len >= sizeof(*req) && out_len >= sizeof(*resp)) {
            /* copy req out first: in/out share SystemBuffer */
            struct rt_dispatch_req local = *req;
            uint32_t olen = 0;
            int64_t result = 0;
            rt_status st = (code == RT_IOCTL_LX_REVERSE_DISPATCH)
                ? rt_lxflip_reverse_dispatch(
                      &g_flip, number, local.args, local.payload,
                      local.in_len <= sizeof(local.payload) ? local.in_len : 0,
                      resp->payload, sizeof(resp->payload), &olen, &result)
                : g_routines.system_call_dispatch(
                      &g_flip, number, local.args, local.payload,
                      local.in_len <= sizeof(local.payload) ? local.in_len : 0,
                      resp->payload, sizeof(resp->payload), &olen, &result);
            resp->status = st;
            resp->result = result;
            resp->out_len = olen;
            info = sizeof(*resp);
            status = STATUS_SUCCESS; /* dispatch status rides in resp */
        } else {
            status = STATUS_INVALID_PARAMETER;
        }
    }

    irp->IoStatus.Status = status;
    irp->IoStatus.Information = info;
    IoCompleteRequest(irp, IO_NO_INCREMENT);
    return status;
}

static void RtUnload(PDRIVER_OBJECT driver)
{
    UNICODE_STRING link;
    RtlInitUnicodeString(&link, L"\\DosDevices\\lxcore");
    IoDeleteSymbolicLink(&link);
    if (driver->DeviceObject)
        IoDeleteDevice(driver->DeviceObject);
}

NTSTATUS DriverEntry(PDRIVER_OBJECT driver, PUNICODE_STRING reg_path)
{
    UNICODE_STRING name, link;
    PDEVICE_OBJECT dev = NULL;
    NTSTATUS status;
    (void)reg_path;

    rt_lxflip_init(&g_flip, rt_seat_send_ivshmem, NULL, &g_routines);
    /* Core handler is the agent mailbox; it fails closed until a
     * guest agent registers via RT_IOCTL_LX_REGISTER_AGENT. */
    rt_lxflip_register_guest_handler(&g_flip, rt_guest_agent_handle, NULL);

    RtlInitUnicodeString(&name, L"\\Device\\lxcore");
    status = IoCreateDevice(driver, 0, &name, FILE_DEVICE_UNKNOWN,
                            0, FALSE, &dev);
    if (!NT_SUCCESS(status))
        return status;
    RtlInitUnicodeString(&link, L"\\DosDevices\\lxcore"); /* \\.\lxcore */
    status = IoCreateSymbolicLink(&link, &name);
    if (!NT_SUCCESS(status)) {
        IoDeleteDevice(dev);
        return status;
    }
    driver->MajorFunction[IRP_MJ_CREATE] = RtDispatch;
    driver->MajorFunction[IRP_MJ_CLOSE] = RtDispatch;
    driver->MajorFunction[IRP_MJ_DEVICE_CONTROL] = RtDispatch;
    driver->DriverUnload = RtUnload;
    dev->Flags &= ~DO_DEVICE_INITIALIZING;
    return STATUS_SUCCESS;
}
