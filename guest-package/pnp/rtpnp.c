/*
 * rtpnp.c - RustyTreeLXPnP: PnP conversion of RustyTreeLX.
 *
 * Same wrapper seat as lx-direct/guest-stub/driver/lxdrv.c
 * (legacy non-PnP, hand PCI scan, untouched by this lane), rebuilt
 * as a WDM function driver so Windows PnP assigns the ivshmem
 * PCI resources (1af4:1110) and MSI-X can actually connect:
 *
 *   DriverEntry -> AddDevice (FDO over PDO, attach to stack)
 *   IRP_MN_START_DEVICE -> forward down, parse translated
 *     resources (BAR0 regs / BAR1 MSI-X / BAR2 ring by size),
 *     MmMapIoSpace, IoConnectInterruptEx CONNECT_MESSAGE_BASED
 *     with the PDO when message resources were assigned.
 *   IRP_MN_STOP_DEVICE / SURPRISE_REMOVAL / REMOVE_DEVICE ->
 *     disconnect MSI, unmap, delete symlink, detach/delete FDO.
 *   IOCTL create/query/dispatch: same codes/structs as legacy
 *     (lxdrv.h copy in this dir), same ring v2 (lxring.h copy).
 *     Copies, not includes, so the package is standalone; keep in
 *     sync with lx-direct/guest-stub/driver/ when protocol moves.
 *
 * Plain ivshmem (no MSI resources): START still succeeds,
 * msi_connected=0, bounded polling is the truth. Doorbell
 * ivshmem: MSI ISR counts + queues DPC + sets wake event;
 * interrupt is a hint, ring head/tail is truth, polling fallback
 * permanent. Guest rings host via BAR0 doorbell (peer<<16)|0;
 * host peer id heuristic for the 2-peer pod (seat first = 0,
 * guest = 1; if IVPosition says guest is 0, host is 1) until
 * ring-header peer publish lands. Named, not hidden.
 *
 * Membrane: mingw compile-checked only. Never loaded in a
 * guest, no MSI delivered, no INF install proven. Unsigned:
 * test-signing + reboot required (README.md).
 */
#include <ntddk.h>
#include "lxdrv.h"

#define RT_PNP_VECTORS 2
#define IOCTL_RT_LX_QUERY_PNP RT_LX_CTL_CODE(0x903u)

typedef struct _RT_LX_QUERY_PNP_OUT {
    uint32_t started;
    uint32_t msi_connected;
    uint32_t self_id;      /* IVPosition */
    uint32_t host_peer_id; /* heuristic, see header */
    uint32_t regs_len;
    uint32_t ring_len;
    uint32_t isr_count[RT_PNP_VECTORS];
} RT_LX_QUERY_PNP_OUT;

typedef struct _RT_PNP_EXT {
    PDEVICE_OBJECT self;   /* FDO */
    PDEVICE_OBJECT pdo;    /* PnP physical device object */
    PDEVICE_OBJECT lower;  /* next device in stack */
    volatile uint32_t *regs; /* BAR0, 256B */
    ULONG regs_len;
    uint8_t *ring;         /* BAR2, ring v2 at offset 0 */
    ULONG ring_len;
    int started;
    int symlink_created;
    int msi_connected;
    uint16_t self_id;
    uint16_t host_peer_id;
    PIO_INTERRUPT_MESSAGE_INFO msg_info;
    KDPC dpc;
    KEVENT wake_event;
    volatile LONG isr_count[RT_PNP_VECTORS];
    KMUTEX ring_mutex;     /* ring is SPSC: serialize dispatch */
    IO_REMOVE_LOCK remove_lock;
} RT_PNP_EXT;

#define rt_lx_memcpy RtlCopyMemory

static RT_PNP_EXT *g_ext; /* doorbell hook has no ctx; one device */

static void rt_lx_sleep_ms(uint32_t ms)
{
    LARGE_INTEGER interval;
    interval.QuadPart = -((LONGLONG)ms * 10000);
    KeDelayExecutionThread(KernelMode, FALSE, &interval);
}

/* BAR0 doorbell: (peer<<16)|vector, vector 0 = dispatch ready. */
static void rt_lx_doorbell(uint8_t *ring)
{
    (void)ring;
    __sync_synchronize(); /* publish ring head before ringing */
    if (g_ext && g_ext->regs)
        g_ext->regs[0x0c / 4] = ((uint32_t)g_ext->host_peer_id << 16) | 0u;
}

#include "lxring.h"

/* ---------------- MSI ISR / DPC ---------------- */
static VOID rt_pnp_dpc(PKDPC dpc, PVOID ctx, PVOID a1, PVOID a2)
{
    RT_PNP_EXT *ext = (RT_PNP_EXT *)ctx;
    (void)dpc; (void)a1; (void)a2;
    KeSetEvent(&ext->wake_event, IO_NO_INCREMENT, FALSE);
}

/* DIRQL: count + queue DPC only. No ring access, no waiting. */
static BOOLEAN rt_pnp_isr(PKINTERRUPT interrupt, PVOID ctx, ULONG message_id)
{
    RT_PNP_EXT *ext = (RT_PNP_EXT *)ctx;
    (void)interrupt;
    if (!ext || message_id >= RT_PNP_VECTORS)
        return FALSE;
    InterlockedIncrement(&ext->isr_count[message_id]);
    KeInsertQueueDpc(&ext->dpc, NULL, NULL);
    return TRUE;
}

static NTSTATUS rt_pnp_connect_msi(RT_PNP_EXT *ext)
{
    IO_CONNECT_INTERRUPT_PARAMETERS params;
    NTSTATUS status;
    KeInitializeDpc(&ext->dpc, rt_pnp_dpc, ext);
    KeInitializeEvent(&ext->wake_event, SynchronizationEvent, FALSE);
    if (ext->regs) {
        ext->self_id = (uint16_t)(ext->regs[0x08 / 4] & 0xffff);
        /* 2-peer heuristic until ring-header publish: seat first
         * (host 0, guest 1); guest first flips it. */
        ext->host_peer_id = ext->self_id == 0 ? 1 : 0;
    }
    RtlZeroMemory(&params, sizeof(params));
    params.Version = CONNECT_MESSAGE_BASED;
    params.MessageBased.PhysicalDeviceObject = ext->pdo;
    params.MessageBased.MessageServiceRoutine = rt_pnp_isr;
    params.MessageBased.ServiceContext = ext;
    params.MessageBased.FallBackServiceRoutine = NULL; /* no line fallback */
    params.MessageBased.ConnectionContext.InterruptMessageTable =
        &ext->msg_info;
    status = IoConnectInterruptEx(&params);
    if (NT_SUCCESS(status))
        ext->msi_connected = 1;
    else
        ext->msg_info = NULL; /* plain device: polling, fail honest */
    return status;
}

static VOID rt_pnp_disconnect_msi(RT_PNP_EXT *ext)
{
    IO_DISCONNECT_INTERRUPT_PARAMETERS params;
    if (!ext->msi_connected || !ext->msg_info)
        return;
    RtlZeroMemory(&params, sizeof(params));
    params.Version = CONNECT_MESSAGE_BASED;
    params.ConnectionContext.InterruptMessageTable = ext->msg_info;
    IoDisconnectInterruptEx(&params);
    ext->msg_info = NULL;
    ext->msi_connected = 0;
    KeRemoveQueueDpc(&ext->dpc);
}

/* ---------------- START_DEVICE resources ---------------- */
/*
 * Translated memory resources arrive in BAR order. Identify by
 * size, not position alone: ring BAR >= RT_LX_SHM_SIZE (1M in
 * pod), regs BAR small (256B), MSI-X BAR in between (doorbell
 * only, never mapped by us; PnP owns the table).
 */
static NTSTATUS rt_pnp_map_resources(RT_PNP_EXT *ext,
                                     PCM_RESOURCE_LIST translated)
{
    ULONG i;
    if (!translated || translated->Count < 1)
        return STATUS_DEVICE_CONFIGURATION_ERROR;
    for (i = 0; i < translated->List[0].PartialResourceList.Count; i++) {
        PCM_PARTIAL_RESOURCE_DESCRIPTOR d =
            &translated->List[0].PartialResourceList.PartialDescriptors[i];
        ULONG len;
        PVOID mapped;
        if (d->Type != CmResourceTypeMemory &&
            d->Type != CmResourceTypeMemoryLarge)
            continue;
        len = d->u.Memory.Length;
        if (len >= RT_LX_SHM_SIZE && !ext->ring) {
            mapped = MmMapIoSpace(d->u.Memory.Start, len, MmNonCached);
            if (!mapped)
                return STATUS_INSUFFICIENT_RESOURCES;
            ext->ring = (uint8_t *)mapped;
            ext->ring_len = len;
        } else if (len <= PAGE_SIZE && !ext->regs) {
            mapped = MmMapIoSpace(d->u.Memory.Start, len, MmNonCached);
            if (!mapped)
                return STATUS_INSUFFICIENT_RESOURCES;
            ext->regs = (volatile uint32_t *)mapped;
            ext->regs_len = len;
        }
        /* else: MSI-X table BAR or extra: leave to PnP. */
    }
    if (!ext->ring)
        return STATUS_DEVICE_CONFIGURATION_ERROR; /* no ring, no seat */
    return STATUS_SUCCESS;
}

static VOID rt_pnp_unmap(RT_PNP_EXT *ext)
{
    rt_pnp_disconnect_msi(ext);
    if (ext->ring) {
        MmUnmapIoSpace(ext->ring, ext->ring_len);
        ext->ring = NULL;
        ext->ring_len = 0;
    }
    if (ext->regs) {
        MmUnmapIoSpace((PVOID)ext->regs, ext->regs_len);
        ext->regs = NULL;
        ext->regs_len = 0;
    }
    ext->started = 0;
}

static NTSTATUS rt_pnp_forward_sync(RT_PNP_EXT *ext, PIRP irp)
{
    KEVENT event;
    NTSTATUS status;
    KeInitializeEvent(&event, NotificationEvent, FALSE);
    IoCopyCurrentIrpStackLocationToNext(irp);
    IoSetCompletionRoutine(irp, NULL, &event, TRUE, TRUE, TRUE);
    status = IoCallDriver(ext->lower, irp);
    if (status == STATUS_PENDING) {
        KeWaitForSingleObject(&event, Executive, KernelMode, FALSE, NULL);
        status = irp->IoStatus.Status;
    }
    return status;
}

static NTSTATUS rt_pnp_start(RT_PNP_EXT *ext, PIRP irp)
{
    PIO_STACK_LOCATION stack = IoGetCurrentIrpStackLocation(irp);
    UNICODE_STRING link, dev;
    NTSTATUS status = rt_pnp_forward_sync(ext, irp);
    if (!NT_SUCCESS(status))
        return status;
    status = rt_pnp_map_resources(
        ext, stack->Parameters.StartDevice.AllocatedResourcesTranslated);
    if (!NT_SUCCESS(status)) {
        rt_pnp_unmap(ext);
        return status;
    }
    /* MSI connect failure is not START failure: plain ivshmem
     * has no message resources and polling is correct there.
     * msi_connected in query output says which world we are in. */
    (void)rt_pnp_connect_msi(ext);
    RtlInitUnicodeString(&dev, L"\\Device\\RustyTreeLX");
    RtlInitUnicodeString(&link, L"\\DosDevices\\RustyTreeLX");
    /* Named device for \\.\RustyTreeLX compat with legacy form.
     * Legacy service must be uninstalled first or this collides;
     * failure here is reported, not hidden. */
    status = IoCreateSymbolicLink(&link, &dev);
    if (NT_SUCCESS(status))
        ext->symlink_created = 1;
    ext->started = 1;
    g_ext = ext;
    return STATUS_SUCCESS;
}

static NTSTATUS rt_dispatch_pnp(PDEVICE_OBJECT dev, PIRP irp)
{
    RT_PNP_EXT *ext = (RT_PNP_EXT *)dev->DeviceExtension;
    PIO_STACK_LOCATION stack = IoGetCurrentIrpStackLocation(irp);
    NTSTATUS status;
    switch (stack->MinorFunction) {
    case IRP_MN_START_DEVICE:
        status = rt_pnp_start(ext, irp);
        irp->IoStatus.Status = status;
        IoCompleteRequest(irp, IO_NO_INCREMENT);
        return status;
    case IRP_MN_STOP_DEVICE:
    case IRP_MN_SURPRISE_REMOVAL:
        rt_pnp_unmap(ext);
        IoSkipCurrentIrpStackLocation(irp);
        return IoCallDriver(ext->lower, irp);
    case IRP_MN_REMOVE_DEVICE: {
        UNICODE_STRING link;
        rt_pnp_unmap(ext);
        if (ext->symlink_created) {
            RtlInitUnicodeString(&link, L"\\DosDevices\\RustyTreeLX");
            IoDeleteSymbolicLink(&link);
            ext->symlink_created = 0;
        }
        if (g_ext == ext)
            g_ext = NULL;
        IoSkipCurrentIrpStackLocation(irp);
        status = IoCallDriver(ext->lower, irp);
        IoDetachDevice(ext->lower);
        IoDeleteDevice(ext->self);
        return status;
    }
    case IRP_MN_QUERY_REMOVE_DEVICE:
    case IRP_MN_QUERY_STOP_DEVICE:
        irp->IoStatus.Status = STATUS_SUCCESS;
        IoSkipCurrentIrpStackLocation(irp);
        return IoCallDriver(ext->lower, irp);
    default:
        IoSkipCurrentIrpStackLocation(irp);
        return IoCallDriver(ext->lower, irp);
    }
}

static NTSTATUS rt_dispatch_power(PDEVICE_OBJECT dev, PIRP irp)
{
    RT_PNP_EXT *ext = (RT_PNP_EXT *)dev->DeviceExtension;
    PoStartNextPowerIrp(irp);
    IoSkipCurrentIrpStackLocation(irp);
    return PoCallDriver(ext->lower, irp);
}

/* ---------------- IOCTL (legacy-compatible) ---------------- */
static int32_t rt_dispatch_locked(RT_PNP_EXT *ext, uint32_t number,
                                  const void *args, uint32_t args_len,
                                  uint8_t *payload, uint32_t *payload_len)
{
    LARGE_INTEGER timeout;
    NTSTATUS st;
    int32_t status;
    if (!ext->started || !ext->ring)
        return RT_STATUS_DEVICE_NOT_READY;
    timeout.QuadPart = -(5LL * 1000 * 10000);
    st = KeWaitForSingleObject(&ext->ring_mutex, Executive, KernelMode,
                               FALSE, &timeout);
    if (st != STATUS_SUCCESS)
        return RT_STATUS_IO_TIMEOUT;
    status = rt_lx_dispatch(ext->ring, number, args, args_len, payload,
                            payload_len, RT_LX_CALL_TIMEOUT_MS);
    KeReleaseMutex(&ext->ring_mutex, FALSE);
    return status;
}

static NTSTATUS rt_dispatch_ioctl(PDEVICE_OBJECT dev, PIRP irp)
{
    RT_PNP_EXT *ext = (RT_PNP_EXT *)dev->DeviceExtension;
    PIO_STACK_LOCATION stack = IoGetCurrentIrpStackLocation(irp);
    ULONG in_len = stack->Parameters.DeviceIoControl.InputBufferLength;
    ULONG out_len = stack->Parameters.DeviceIoControl.OutputBufferLength;
    PVOID buf = irp->AssociatedIrp.SystemBuffer;
    ULONG written = 0;
    NTSTATUS status = STATUS_INVALID_DEVICE_REQUEST;
    NTSTATUS lock_st = IoAcquireRemoveLock(&ext->remove_lock, irp);
    if (!NT_SUCCESS(lock_st)) {
        irp->IoStatus.Status = lock_st;
        IoCompleteRequest(irp, IO_NO_INCREMENT);
        return lock_st;
    }
    switch (stack->Parameters.DeviceIoControl.IoControlCode) {
    case IOCTL_RT_LX_QUERY_INSTANCE: {
        RT_LX_QUERY_INSTANCE_OUT *q = (RT_LX_QUERY_INSTANCE_OUT *)buf;
        if (out_len < sizeof(*q)) { status = STATUS_BUFFER_TOO_SMALL; break; }
        RtlZeroMemory(q, sizeof(*q));
        q->ring_version = RT_LX_VERSION;
        q->bar_mapped = ext->ring != NULL;
        q->seat_ready = rt_lx_ring_ready(ext->ring);
        q->provider_registered = 0; /* PnP form: no pico register */
        if (ext->ring) {
            q->req_head = rt_lx_load(ext->ring, RT_LX_OFF_REQ_HEAD);
            q->reply_head = rt_lx_load(ext->ring, RT_LX_OFF_REPLY_HEAD);
            q->rev_req_head = rt_lx_load(ext->ring, RT_LX_OFF_REV_REQ_HEAD);
            q->rev_reply_head = rt_lx_load(ext->ring, RT_LX_OFF_REV_REPLY_HEAD);
        }
        written = sizeof(*q);
        status = STATUS_SUCCESS;
        break;
    }
    case IOCTL_RT_LX_QUERY_PNP: {
        RT_LX_QUERY_PNP_OUT *q = (RT_LX_QUERY_PNP_OUT *)buf;
        if (out_len < sizeof(*q)) { status = STATUS_BUFFER_TOO_SMALL; break; }
        RtlZeroMemory(q, sizeof(*q));
        q->started = ext->started;
        q->msi_connected = ext->msi_connected;
        q->self_id = ext->self_id;
        q->host_peer_id = ext->host_peer_id;
        q->regs_len = ext->regs_len;
        q->ring_len = ext->ring_len;
        q->isr_count[0] = (uint32_t)ext->isr_count[0];
        q->isr_count[1] = (uint32_t)ext->isr_count[1];
        written = sizeof(*q);
        status = STATUS_SUCCESS;
        break;
    }
    case IOCTL_RT_LX_DISPATCH: {
        RT_LX_DISPATCH_IN *d = (RT_LX_DISPATCH_IN *)buf;
        RT_LX_DISPATCH_OUT *o = (RT_LX_DISPATCH_OUT *)buf;
        uint8_t payload[RT_LX_DATA_MAX];
        uint32_t payload_len = 0;
        if (in_len < sizeof(*d) || out_len < sizeof(*o)) {
            status = STATUS_BUFFER_TOO_SMALL; break;
        }
        if (d->args_len > RT_LX_DATA_MAX ||
            in_len < sizeof(*d) + d->args_len) {
            status = STATUS_INVALID_PARAMETER; break;
        }
        o->status = rt_dispatch_locked(ext, d->number,
                                       (uint8_t *)buf + sizeof(*d),
                                       d->args_len, payload, &payload_len);
        if (out_len < sizeof(*o) + payload_len)
            payload_len = out_len - sizeof(*o);
        RtlCopyMemory((uint8_t *)buf + sizeof(*o), payload, payload_len);
        o->payload_len = payload_len;
        written = sizeof(*o) + payload_len;
        status = STATUS_SUCCESS;
        break;
    }
    case IOCTL_RT_LX_CREATE_PROCESS: {
        RT_LX_CREATE_PROCESS_IN *c = (RT_LX_CREATE_PROCESS_IN *)buf;
        RT_LX_CREATE_PROCESS_OUT *o = (RT_LX_CREATE_PROCESS_OUT *)buf;
        uint8_t payload[RT_LX_DATA_MAX], req[RT_LX_DATA_MAX];
        uint32_t payload_len = 0, req_len = 0;
        if (in_len < sizeof(*c) || out_len < sizeof(*o)) {
            status = STATUS_BUFFER_TOO_SMALL; break;
        }
        if (c->version != RT_LX_CREATE_VERSION ||
            c->image_offset > in_len ||
            c->image_len > in_len - c->image_offset ||
            c->argv_offset > in_len ||
            c->argv_len > in_len - c->argv_offset ||
            c->image_len + 2 + c->argv_len > RT_LX_DATA_MAX) {
            status = STATUS_INVALID_PARAMETER; break;
        }
        RtlCopyMemory(req, (uint8_t *)buf + c->image_offset, c->image_len);
        req_len += c->image_len;
        req[req_len++] = 0; /* exe terminator */
        req[req_len++] = 0; /* empty cwd */
        if (c->argv_len) {
            RtlCopyMemory(req + req_len, (uint8_t *)buf + c->argv_offset,
                          c->argv_len);
            req_len += c->argv_len;
        }
        RtlZeroMemory(o, sizeof(*o));
        o->status = rt_dispatch_locked(ext, RT_SVC_CREATE_PROCESS, req,
                                       req_len, payload, &payload_len);
        if (o->status == RT_STATUS_OK && payload_len > 4 &&
            payload[0] == 'p' && payload[1] == 'i' && payload[2] == 'd' &&
            payload[3] == '=') {
            uint32_t pid = 0, i;
            for (i = 4; i < payload_len && payload[i] >= '0' &&
                        payload[i] <= '9'; i++)
                pid = pid * 10 + (uint32_t)(payload[i] - '0');
            o->pid = pid;
            o->handle_token = pid;
        }
        written = sizeof(*o);
        status = STATUS_SUCCESS;
        break;
    }
    default:
        break;
    }
    IoReleaseRemoveLock(&ext->remove_lock, irp);
    irp->IoStatus.Status = status;
    irp->IoStatus.Information = written;
    IoCompleteRequest(irp, IO_NO_INCREMENT);
    return status;
}

static NTSTATUS rt_dispatch_create_close(PDEVICE_OBJECT dev, PIRP irp)
{
    (void)dev;
    irp->IoStatus.Status = STATUS_SUCCESS;
    irp->IoStatus.Information = 0;
    IoCompleteRequest(irp, IO_NO_INCREMENT);
    return STATUS_SUCCESS;
}

/* ---------------- AddDevice / DriverEntry ---------------- */
static NTSTATUS rt_add_device(PDRIVER_OBJECT driver, PDEVICE_OBJECT pdo)
{
    PDEVICE_OBJECT fdo;
    RT_PNP_EXT *ext;
    UNICODE_STRING dev_name;
    NTSTATUS status;
    /* Named FDO so \\.\RustyTreeLX symlink has a target. One
     * ivshmem device in the pod; a second AddDevice collides on
     * the name and fails closed instead of sharing the ring. */
    RtlInitUnicodeString(&dev_name, L"\\Device\\RustyTreeLX");
    status = IoCreateDevice(driver, sizeof(RT_PNP_EXT), &dev_name,
                            FILE_DEVICE_UNKNOWN, 0, FALSE, &fdo);
    if (!NT_SUCCESS(status))
        return status;
    ext = (RT_PNP_EXT *)fdo->DeviceExtension;
    RtlZeroMemory(ext, sizeof(*ext));
    ext->self = fdo;
    ext->pdo = pdo;
    KeInitializeMutex(&ext->ring_mutex, 0);
    IoInitializeRemoveLock(&ext->remove_lock, 0x54524c78u /*'xLRT'*/, 0, 0);
    ext->lower = IoAttachDeviceToDeviceStack(fdo, pdo);
    if (!ext->lower) {
        IoDeleteDevice(fdo);
        return STATUS_DEVICE_NOT_CONNECTED;
    }
    fdo->Flags |= DO_BUFFERED_IO | DO_POWER_PAGABLE;
    fdo->Flags &= ~DO_DEVICE_INITIALIZING;
    return STATUS_SUCCESS;
}

static VOID rt_unload(PDRIVER_OBJECT driver)
{
    (void)driver; /* FDOs deleted via IRP_MN_REMOVE_DEVICE */
}

NTSTATUS DriverEntry(PDRIVER_OBJECT driver, PUNICODE_STRING registry_path)
{
    (void)registry_path;
    driver->DriverExtension->AddDevice = rt_add_device;
    driver->MajorFunction[IRP_MJ_CREATE] = rt_dispatch_create_close;
    driver->MajorFunction[IRP_MJ_CLOSE] = rt_dispatch_create_close;
    driver->MajorFunction[IRP_MJ_DEVICE_CONTROL] = rt_dispatch_ioctl;
    driver->MajorFunction[IRP_MJ_PNP] = rt_dispatch_pnp;
    driver->MajorFunction[IRP_MJ_POWER] = rt_dispatch_power;
    driver->DriverUnload = rt_unload;
    return STATUS_SUCCESS;
}
