/*
 * lxdoorbell_stub.c - guest MSI-X doorbell shape for ivshmem ring.
 *
 * PROTOTYPE ONLY (lane B, 2026-12-21). Compile-checked with mingw,
 * never loaded in a guest, no INF, not a driver package. Does not
 * edit or replace lx-direct/guest-stub/driver/lxdrv.c.
 *
 * Device facts (QEMU ivshmem spec): vendor 1af4 device 1110 rev 1;
 * BAR0 256B registers (IntrMask 0, IntrStatus 4, IVPosition 8,
 * Doorbell 12), BAR1 MSI-X table/PBA (ivshmem-doorbell only),
 * BAR2 shared memory (ring v2 69632 at offset 0 in 1M BAR).
 * Doorbell write: (peer_id << 16) | vector. vectors=2 here:
 * 0 = dispatch ready, 1 = reverse-channel ready.
 *
 * BLOCKER named plain: IoConnectInterruptEx CONNECT_MESSAGE_BASED
 * needs the PhysicalDeviceObject + PnP-assigned MSI resources from
 * IRP_MN_START_DEVICE. Current RustyTreeLX is legacy non-PnP
 * (DriverEntry + IoCreateDevice, hand PCI scan, no AddDevice), so
 * it cannot connect this ISR. Real adoption = PnP conversion +
 * INF enabling MSI (Interrupt Management registry,
 * MessageNumberLimit=2) + START_DEVICE BAR parse. This stub takes
 * the PDO as a parameter to make that dependency visible instead
 * of faking a connect call that would fail at load.
 *
 * MSI semantics: edge-triggered, no ack, may fire spuriously.
 * ISR only queues DPC; DPC sets event; waiter re-checks ring
 * head/tail in shared memory. Interrupt is a hint, ring is truth.
 * Polling fallback stays: bounded wait on the event, then poll.
 */

#include <ntddk.h>
#include <stdint.h>

#define RT_LX_VENDOR_ID   0x1af4
#define RT_LX_DEVICE_ID   0x1110
#define RT_LX_REG_DOORBELL 0x0c
#define RT_LX_REG_IVPOSITION 0x08
#define RT_LX_VECTORS     2
#define RT_LX_VEC_DISPATCH 0
#define RT_LX_VEC_REVERSE  1

typedef struct _RT_LX_DOORBELL {
    volatile uint32_t *regs; /* BAR0 mapping */
    uint16_t self_id;        /* IVPosition, assigned by server */
    uint16_t host_peer_id;   /* learned via ring header, not fixed */
    PIO_INTERRUPT_MESSAGE_INFO msg_info;
    KDPC dpc;
    KEVENT wake_event;       /* dispatch waiter sleeps here */
    volatile LONG isr_count[RT_LX_VECTORS];
} RT_LX_DOORBELL;

static VOID rt_lx_doorbell_dpc(PKDPC dpc, PVOID ctx, PVOID a1, PVOID a2)
{
    RT_LX_DOORBELL *db = (RT_LX_DOORBELL *)ctx;
    (void)dpc; (void)a1; (void)a2;
    KeSetEvent(&db->wake_event, IO_NO_INCREMENT, FALSE);
}

/* Runs at DIRQL. No ring access, no waiting: count + queue DPC. */
static BOOLEAN rt_lx_doorbell_isr(PKINTERRUPT interrupt, PVOID ctx,
                                  ULONG message_id)
{
    RT_LX_DOORBELL *db = (RT_LX_DOORBELL *)ctx;
    (void)interrupt;
    if (!db || message_id >= RT_LX_VECTORS)
        return FALSE;
    InterlockedIncrement(&db->isr_count[message_id]);
    KeInsertQueueDpc(&db->dpc, NULL, NULL);
    return TRUE;
}

/*
 * Connect MSI ISR. pdo MUST be the PnP PhysicalDeviceObject from
 * AddDevice; passing the legacy driver's own device object fails.
 * Call from IRP_MN_START_DEVICE after BARs are mapped.
 */
static NTSTATUS rt_lx_doorbell_connect(RT_LX_DOORBELL *db,
                                       PDEVICE_OBJECT pdo)
{
    IO_CONNECT_INTERRUPT_PARAMETERS params;
    NTSTATUS status;

    if (!db || !pdo || !db->regs)
        return STATUS_INVALID_PARAMETER;

    KeInitializeDpc(&db->dpc, rt_lx_doorbell_dpc, db);
    KeInitializeEvent(&db->wake_event, SynchronizationEvent, FALSE);
    db->self_id = (uint16_t)(db->regs[RT_LX_REG_IVPOSITION / 4] & 0xffff);

    RtlZeroMemory(&params, sizeof(params));
    params.Version = CONNECT_MESSAGE_BASED;
    params.MessageBased.PhysicalDeviceObject = pdo;
    params.MessageBased.MessageServiceRoutine = rt_lx_doorbell_isr;
    params.MessageBased.ServiceContext = db;
    /* No line-based fallback: ivshmem-doorbell is MSI-X; if PnP
     * gave no message resources, fail closed and keep polling. */
    params.MessageBased.FallBackServiceRoutine = NULL;
    /* Out-pointer: system stores message table pointer here. */
    params.MessageBased.ConnectionContext.InterruptMessageTable =
        &db->msg_info;

    status = IoConnectInterruptEx(&params);
    if (!NT_SUCCESS(status))
        db->msg_info = NULL;
    return status;
}

static VOID rt_lx_doorbell_disconnect(RT_LX_DOORBELL *db)
{
    IO_DISCONNECT_INTERRUPT_PARAMETERS params;
    if (!db || !db->msg_info)
        return;
    RtlZeroMemory(&params, sizeof(params));
    params.Version = CONNECT_MESSAGE_BASED;
    params.ConnectionContext.InterruptMessageTable = db->msg_info;
    IoDisconnectInterruptEx(&params);
    db->msg_info = NULL;
    KeRemoveQueueDpc(&db->dpc);
}

/* Ring the host peer. Call after publishing ring head + barrier. */
static VOID rt_lx_doorbell_ring_host(RT_LX_DOORBELL *db, uint16_t vector)
{
    if (!db || !db->regs || vector >= RT_LX_VECTORS)
        return;
    __sync_synchronize();
    db->regs[RT_LX_REG_DOORBELL / 4] =
        ((uint32_t)db->host_peer_id << 16) | vector;
}

/*
 * Bounded wait for reply: event first, caller polls ring on
 * timeout (polling fallback is permanent, doorbell is a hint).
 * Returns STATUS_TIMEOUT honestly; never waits forever.
 */
static NTSTATUS rt_lx_doorbell_wait(RT_LX_DOORBELL *db, uint32_t timeout_ms)
{
    LARGE_INTEGER interval;
    if (!db)
        return STATUS_INVALID_PARAMETER;
    interval.QuadPart = -((LONGLONG)timeout_ms * 10000); /* 100ns */
    return KeWaitForSingleObject(&db->wake_event, Executive,
                                 KernelMode, FALSE, &interval);
}

/* Minimal entry so the stub links as a .sys shape for compile
 * checking only. Real driver entry/AddDevice live in the PnP
 * conversion, not here. */
NTSTATUS DriverEntry(PDRIVER_OBJECT driver, PUNICODE_STRING registry)
{
    (void)driver; (void)registry;
    return STATUS_NOT_IMPLEMENTED; /* prototype: refuse to load */
}
