/* rt_lxcore_drv.c - guest-side LXCore-shaped wrapper driver skeleton.
 * Own code. Presents \\.\lxcore to the guest; dispatch forwards to
 * host seat via ivshmem ring. Guest thinks host is its LXCore.
 *
 * MEMBRANE LABEL, exact: this cross-compiles with mingw DDK headers.
 * It has NEVER loaded in any guest. ivshmem BAR mapping is a stub
 * (named, returns NOT_IMPLEMENTED) - PnP AddDevice/START_DEVICE
 * resource parse + INF + test-signing are the remaining gap to
 * guest load, on Mikal's PC only with his go-ahead. No module was
 * loaded anywhere by this lane.
 *
 * Stock Windows gate (spec fact): one pico provider only,
 * core-driver/Microsoft-signing gate on PsRegisterPicoProvider;
 * in LiberNT guest the provider seat is open per pico.h shape.
 * This driver therefore occupies the seat via device+IOCTL shape
 * first; pico registration is a later, labelled step.
 */
#define RT_LXFLIP_KERNEL 1
#include <ntddk.h>
#include "rt_lxflip.h"

/* IOCTLs: function codes 0x800/0x802 from spec, METHOD_BUFFERED. */
#define RT_IOCTL_LX_CREATE_PROCESS \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x800, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_QUERY_INSTANCE \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x802, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_DISPATCH \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x803, METHOD_BUFFERED, FILE_ANY_ACCESS)
/* Reverse channel seat->guest (symbiosis): guest agent polls /
 * receives NT query, interop create, window input via this IOCTL.
 * No guest handler registered yet in skeleton: core fails closed. */
#define RT_IOCTL_LX_REVERSE_DISPATCH \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x804, METHOD_BUFFERED, FILE_ANY_ACCESS)

struct rt_dispatch_req {
    uint32_t number;
    uint32_t in_len;
    uint64_t args[6];
    uint8_t payload[512];
};
struct rt_dispatch_resp {
    int32_t status;
    int64_t result;
    uint32_t out_len;
    uint8_t payload[512];
};

static struct rt_lxflip g_flip;
static struct rt_provider_routines g_routines;
static volatile void *g_ivshmem_bar; /* stub: never mapped yet */

/* Seat transport over ivshmem ring: STUB, unproven.
 * Real form: write ring slot (service,payload), doorbell BAR0,
 * wait reply_head. Until PnP BAR mapping lands this fails closed. */
static rt_status rt_seat_send_ivshmem(void *ctx, uint32_t service,
                                      const uint8_t *payload, uint32_t payload_len,
                                      uint8_t *resp, uint32_t resp_cap,
                                      uint32_t *resp_len)
{
    (void)ctx; (void)service; (void)payload; (void)payload_len;
    (void)resp; (void)resp_cap; (void)resp_len;
    if (!g_ivshmem_bar)
        return RT_STATUS_NOT_IMPLEMENTED; /* honest: BAR not mapped */
    return RT_STATUS_NOT_IMPLEMENTED;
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

        if (code == RT_IOCTL_LX_CREATE_PROCESS) number = RT_LX_CREATE_PROCESS;
        else if (code == RT_IOCTL_LX_QUERY_INSTANCE) number = RT_LX_QUERY_INSTANCE;
        else if ((code == RT_IOCTL_LX_DISPATCH ||
                  code == RT_IOCTL_LX_REVERSE_DISPATCH) &&
                 in_len >= sizeof(*req))
            number = req->number;

        if (number && in_len >= sizeof(*req) && out_len >= sizeof(*resp)) {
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
