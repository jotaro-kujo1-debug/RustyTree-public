/* rt_lxcore_drv.c - guest-side LXCore-shaped wrapper driver skeleton.
 * Own code. Presents \\.\lxcore to the guest; dispatch forwards to
 * host seat via ivshmem ring. Guest thinks host is its LXCore.
 *
 * MEMBRANE LABEL, exact: this cross-compiles with mingw DDK headers
 * and links as rt_lxcore.sys in the container (build.sh, /tmp only,
 * check_sys.py 45/45: native subsystem, entry DriverEntry, imports
 * ntoskrnl.exe 18 + HAL.dll 1, unsigned, no catalog).
 * It has NEVER loaded in any guest. BAR2 mapping is now wired:
 * PnP AddDevice attaches to the ivshmem PDO, IRP_MN_START_DEVICE
 * picks the one shared-memory memory resource (rt_lxbar.c, fail
 * closed on none/ambiguous) and MmMapIoSpace maps the ring window
 * at BAR2 offset 0; stop/surprise-remove/remove unmap it. Until a
 * PnP start actually runs in a guest, g_ivshmem_bar stays NULL and
 * ring send fails closed NOT_IMPLEMENTED. Legacy service-load
 * (LiberNT in-tree lxcore shape) gets the control device and
 * mailbox only, no BAR, same fail-closed send. INF rt_lxcore.inf
 * matches PCI VEN_1AF4 DEV_1110 (service rt_lxcore, binary
 * rt_lxcore.sys, container-validated only, catalog not generated).
 * Remaining: test-signed package + guest PnP start, pico
 * registration, Mikal go-ahead PC run. Guest agent exe speaks
 * the mailbox; still never run.
 */
#define RT_LXFLIP_KERNEL 1
#include <ntddk.h>
#include "rt_lxflip.h"
#include "rt_lxring.h"
#include "rt_lxbar.h"
#include "rt_lxmailbox.h"

/* IOCTLs: function codes 0x800/0x802 from spec, METHOD_BUFFERED. */
#define RT_IOCTL_LX_CREATE_PROCESS \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x800, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_QUERY_INSTANCE \
    CTL_CODE(FILE_DEVICE_UNKNOWN, RT_LX_FN_QUERY_INSTANCE, \
             METHOD_BUFFERED, FILE_ANY_ACCESS)
#define RT_IOCTL_LX_DISPATCH \
    CTL_CODE(FILE_DEVICE_UNKNOWN, RT_LX_FN_DISPATCH, \
             METHOD_BUFFERED, FILE_ANY_ACCESS)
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
static volatile void *g_ivshmem_bar; /* BAR2 ring window, NULL until PnP start maps it */
static PDEVICE_OBJECT g_control_dev; /* \Device\lxcore, agent opens this */
static PDEVICE_OBJECT g_fdo;         /* PnP FDO on the ivshmem PDO, one seat only */

struct rt_dev_ext {
    PDEVICE_OBJECT lower;      /* PDO stack below the FDO */
    volatile void *bar;        /* mapped BAR2 ring window */
    ULONG bar_mapped_size;     /* bytes mapped, for MmUnmapIoSpace */
};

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
 * offset 0). No PnP start yet: BAR unmapped, fails closed. Once
 * mapped, attach validates magic/version/ready before any frame;
 * a failed attach clears ring base so a later send retries once
 * the host seat has published the header. */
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

/* Unmap the BAR2 ring window. Global cleared first so a racing
 * send sees NULL and fails closed instead of touching unmapped
 * memory; ring state zeroed so no stale attach survives. */
static void RtUnmapBar(struct rt_dev_ext *ext)
{
    g_ivshmem_bar = NULL;
    RtlZeroMemory(&g_ring, sizeof(g_ring));
    if (ext->bar) {
        MmUnmapIoSpace((PVOID)ext->bar, ext->bar_mapped_size);
        ext->bar = NULL;
        ext->bar_mapped_size = 0;
    }
}

/* IRP_MN_START_DEVICE: pick the shared-memory BAR from the
 * translated resources and map only the ring window at its base
 * (BAR2 offset 0), not the whole BAR. No candidate or ambiguous:
 * start fails closed, device does not pretend the seat exists. */
static NTSTATUS RtMapBar(struct rt_dev_ext *ext,
                         PCM_RESOURCE_LIST translated)
{
    struct rt_lxbar_resource res[64];
    struct rt_lxbar_pick pick;
    uint32_t n = 0;
    ULONG i, j;
    PHYSICAL_ADDRESS phys;
    PVOID mapped;

    if (!translated)
        return STATUS_DEVICE_CONFIGURATION_ERROR;
    if (ext->bar)
        RtUnmapBar(ext); /* restart with new resources */
    for (i = 0; i < translated->Count; i++) {
        PCM_PARTIAL_RESOURCE_LIST partial =
            &translated->List[i].PartialResourceList;
        for (j = 0; j < partial->Count; j++) {
            PCM_PARTIAL_RESOURCE_DESCRIPTOR d =
                &partial->PartialDescriptors[j];
            if (n >= 64)
                return STATUS_DEVICE_CONFIGURATION_ERROR;
            res[n].type = d->Type;
            res[n].flags = d->Flags;
            res[n].start = (uint64_t)d->u.Memory.Start.QuadPart;
            res[n].length = rt_lxbar_memory_length(
                d->Type, d->Flags, d->u.Memory.Length);
            n++;
        }
    }
    if (rt_lxbar_select(res, n, &pick) != RT_STATUS_SUCCESS)
        return STATUS_DEVICE_CONFIGURATION_ERROR;
    phys.QuadPart = (LONGLONG)pick.start;
    mapped = MmMapIoSpace(phys, RT_LXRING_SHM_SIZE, MmNonCached);
    if (!mapped)
        return STATUS_INSUFFICIENT_RESOURCES;
    ext->bar = mapped;
    ext->bar_mapped_size = RT_LXRING_SHM_SIZE;
    RtlZeroMemory(&g_ring, sizeof(g_ring));
    g_ivshmem_bar = mapped; /* published last */
    return STATUS_SUCCESS;
}

static NTSTATUS RtPnpComplete(PDEVICE_OBJECT dev, PIRP irp, PVOID ctx)
{
    (void)dev;
    (void)irp;
    KeSetEvent((PKEVENT)ctx, IO_NO_INCREMENT, FALSE);
    return STATUS_MORE_PROCESSING_REQUIRED;
}

/* Forward a PnP IRP down and wait, so start maps BAR only after
 * the bus driver has started the PDO. */
static NTSTATUS RtForwardAndWait(struct rt_dev_ext *ext, PIRP irp)
{
    KEVENT event;
    NTSTATUS status;
    KeInitializeEvent(&event, SynchronizationEvent, FALSE);
    IoCopyCurrentIrpStackLocationToNext(irp);
    IoSetCompletionRoutine(irp, RtPnpComplete, &event, TRUE, TRUE, TRUE);
    status = IoCallDriver(ext->lower, irp);
    if (status == STATUS_PENDING) {
        KeWaitForSingleObject(&event, Executive, KernelMode, FALSE, NULL);
        status = irp->IoStatus.Status;
    }
    return status;
}

static NTSTATUS RtPnp(PDEVICE_OBJECT dev, PIRP irp)
{
    PIO_STACK_LOCATION stack = IoGetCurrentIrpStackLocation(irp);
    struct rt_dev_ext *ext = dev->DeviceExtension;
    NTSTATUS status;

    if (!ext || !ext->lower) { /* control device: no PnP stack */
        irp->IoStatus.Status = STATUS_NOT_IMPLEMENTED;
        IoCompleteRequest(irp, IO_NO_INCREMENT);
        return STATUS_NOT_IMPLEMENTED;
    }
    switch (stack->MinorFunction) {
    case IRP_MN_START_DEVICE:
        status = RtForwardAndWait(ext, irp);
        if (NT_SUCCESS(status))
            status = RtMapBar(ext, stack->Parameters.StartDevice
                                       .AllocatedResourcesTranslated);
        irp->IoStatus.Status = status;
        IoCompleteRequest(irp, IO_NO_INCREMENT);
        return status;
    case IRP_MN_STOP_DEVICE:
    case IRP_MN_SURPRISE_REMOVAL:
        RtUnmapBar(ext);
        IoSkipCurrentIrpStackLocation(irp);
        return IoCallDriver(ext->lower, irp);
    case IRP_MN_REMOVE_DEVICE: {
        PDEVICE_OBJECT lower = ext->lower;
        RtUnmapBar(ext);
        IoSkipCurrentIrpStackLocation(irp);
        status = IoCallDriver(lower, irp);
        IoDetachDevice(lower);
        if (g_fdo == dev)
            g_fdo = NULL;
        IoDeleteDevice(dev);
        return status;
    }
    default:
        IoSkipCurrentIrpStackLocation(irp);
        return IoCallDriver(ext->lower, irp);
    }
}

static NTSTATUS RtPower(PDEVICE_OBJECT dev, PIRP irp)
{
    struct rt_dev_ext *ext = dev->DeviceExtension;
    PoStartNextPowerIrp(irp);
    if (!ext || !ext->lower) {
        irp->IoStatus.Status = STATUS_NOT_IMPLEMENTED;
        IoCompleteRequest(irp, IO_NO_INCREMENT);
        return STATUS_NOT_IMPLEMENTED;
    }
    IoSkipCurrentIrpStackLocation(irp);
    return PoCallDriver(ext->lower, irp);
}

/* PnP found the ivshmem PDO (INF match is the guest-side gate,
 * not yet done): one FDO, one seat. A second device fails closed
 * instead of silently replacing the ring BAR. */
static NTSTATUS RtAddDevice(PDRIVER_OBJECT driver, PDEVICE_OBJECT pdo)
{
    PDEVICE_OBJECT fdo = NULL;
    struct rt_dev_ext *ext;
    NTSTATUS status;

    if (g_fdo)
        return STATUS_DEVICE_ALREADY_ATTACHED;
    status = IoCreateDevice(driver, sizeof(struct rt_dev_ext), NULL,
                            FILE_DEVICE_UNKNOWN, 0, FALSE, &fdo);
    if (!NT_SUCCESS(status))
        return status;
    ext = fdo->DeviceExtension;
    RtlZeroMemory(ext, sizeof(*ext));
    ext->lower = IoAttachDeviceToDeviceStack(fdo, pdo);
    if (!ext->lower) {
        IoDeleteDevice(fdo);
        return STATUS_DEVICE_CONFIGURATION_ERROR;
    }
    fdo->Flags |= DO_BUFFERED_IO;
    fdo->Flags &= ~DO_DEVICE_INITIALIZING;
    g_fdo = fdo;
    return STATUS_SUCCESS;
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
    (void)driver;
    /* PnP FDO is detached/deleted on IRP_MN_REMOVE_DEVICE before
     * unload; only the control device is ours to delete here. */
    RtlInitUnicodeString(&link, L"\\DosDevices\\lxcore");
    IoDeleteSymbolicLink(&link);
    if (g_control_dev) {
        IoDeleteDevice(g_control_dev);
        g_control_dev = NULL;
    }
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
    driver->MajorFunction[IRP_MJ_PNP] = RtPnp;
    driver->MajorFunction[IRP_MJ_POWER] = RtPower;
    driver->DriverExtension->AddDevice = RtAddDevice;
    driver->DriverUnload = RtUnload;
    g_control_dev = dev;
    dev->Flags &= ~DO_DEVICE_INITIALIZING;
    return STATUS_SUCCESS;
}
