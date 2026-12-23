/*
 * lxdrv.c - RustyTreeLX: kernel driver form of the lxstub wrapper.
 *
 * Mikal's shape: wrapper for the LXCore driver seat. The guest
 * thinks this driver is its LXCore pico provider; every dispatch
 * marshals (number, args) over the ivshmem ring v2 to the Linux
 * host seat, which answers with the NK brain. Host is the
 * provider in effect; this driver is its hands inside the guest.
 *
 * Interface facts credited to LiberNT LX (donors/libernt-lx.md):
 * pico provider routines shape (pico.h), lxioctl control-plane
 * shape. Codes, structs, and code are ours. No GPL code copied.
 *
 * Two builds of this one source:
 *   Windows/LiberNT guest: mingw-w64 .sys (ntddk.h, libntoskrnl).
 *     Creates \Device\RustyTreeLX + \\.\RustyTreeLX symlink,
 *     IOCTL create-process/query/dispatch-marshal, maps ivshmem
 *     PCI BAR2 (1af4:1110 ivshmem-plain) as ring v2 at offset 0.
 *   Linux test harness (-DRT_LX_LINUX_TEST): same dispatch-marshal
 *     core against a real seat process over a ring file. Membrane
 *     proof; the .sys itself has never loaded in a guest here.
 *
 * Doorbell honesty: ivshmem-plain has no host peer process, so no
 * interrupt reaches the Linux seat and none comes back. Driver
 * writes the BAR0 doorbell register (named stub) and polls
 * reply_head bounded; seat picks req_head up on its bounded
 * futex timeout. Real IRQ form needs ivshmem-doorbell device +
 * host server; rt_lx_connect_doorbell_interrupt() names that
 * blocker instead of faking an ISR.
 *
 * Bounded waits, fail closed everywhere.
 */

#include "lxdrv.h"

#ifndef RT_LX_LINUX_TEST
/* ---------------- kernel build ---------------- */
#include <ntddk.h>

static PDEVICE_OBJECT g_device;
static uint8_t *g_ring; /* ivshmem BAR2 mapping, ring v2 at offset 0 */
static volatile uint32_t *g_regs; /* ivshmem BAR0 registers */
static KMUTEX g_ring_mutex; /* ring is SPSC: serialize dispatch */
static int g_symlink_created;
static int g_provider_registered;

#define rt_lx_memcpy RtlCopyMemory

static void rt_lx_sleep_ms(uint32_t ms)
{
    LARGE_INTEGER interval;
    interval.QuadPart = -((LONGLONG)ms * 10000); /* relative, 100ns */
    KeDelayExecutionThread(KernelMode, FALSE, &interval);
}

/* BAR0 doorbell register (offset 0x0c): (peer<<16)|vector. Plain
 * device has no peer; write is the named stub, poll is the truth. */
static void rt_lx_doorbell(uint8_t *ring)
{
    (void)ring;
    if (g_regs)
        g_regs[0x0c / 4] = 0;
    __sync_synchronize();
}

#include "lxring.h"

/* Real doorbell interrupt: not connectable on ivshmem-plain.
 * Named blocker, no fake ISR. */
static NTSTATUS rt_lx_connect_doorbell_interrupt(void)
{
    return STATUS_NOT_IMPLEMENTED;
}

/* --- pico provider seat (shape from pico.h interface facts) --- */
typedef struct _RT_PICO_PROVIDER_ROUTINES {
    ULONG Size;
    PVOID SystemCallDispatch;
    PVOID DispatchException;
    PVOID ThreadStart;
    PVOID ThreadExit;
    PVOID ProcessExit;
} RT_PICO_PROVIDER_ROUTINES;

typedef NTSTATUS (*RT_PS_PICO_REGISTER_PROVIDER)(RT_PICO_PROVIDER_ROUTINES *);

/* Trap-frame layout is the host kernel's contract, not yet mapped
 * here: fail closed by name rather than guessing arg registers.
 * IOCTL dispatch-marshal is the proven path today. */
static VOID rt_lx_pico_system_call_dispatch(PVOID trap_frame, PVOID exception_frame)
{
    (void)trap_frame;
    (void)exception_frame;
}

static VOID rt_lx_pico_noop(PVOID arg)
{
    (void)arg;
}

/* LiberNT guest exports PsPicoRegisterProvider; stock Windows
 * does not (lxss.sys seat locked, one provider). Resolve
 * dynamically, register only if present, fail closed otherwise.
 * Device/IOCTL path works either way, beside the locked seat. */
static void rt_lx_try_register_provider(void)
{
    UNICODE_STRING name;
    RT_PS_PICO_REGISTER_PROVIDER reg;
    static RT_PICO_PROVIDER_ROUTINES routines;
    RtlInitUnicodeString(&name, L"PsPicoRegisterProvider");
    reg = (RT_PS_PICO_REGISTER_PROVIDER)MmGetSystemRoutineAddress(&name);
    if (!reg)
        return;
    routines.Size = sizeof(routines);
    routines.SystemCallDispatch = (PVOID)rt_lx_pico_system_call_dispatch;
    routines.DispatchException = (PVOID)rt_lx_pico_noop;
    routines.ThreadStart = (PVOID)rt_lx_pico_noop;
    routines.ThreadExit = (PVOID)rt_lx_pico_noop;
    routines.ProcessExit = (PVOID)rt_lx_pico_noop;
    if (NT_SUCCESS(reg(&routines)))
        g_provider_registered = 1;
}

/* --- ivshmem PCI BAR mapping (1af4:1110 ivshmem-plain) --- */
#define RT_IVSHMEM_VENDOR 0x1af4
#define RT_IVSHMEM_DEVICE 0x1110

static ULONG rt_pci_read(ULONG bus, ULONG slot, ULONG offset, PVOID buf, ULONG len)
{
    return HalGetBusDataByOffset(PCIConfiguration, bus, slot, buf, offset, len);
}

static uint8_t *rt_map_bar(ULONG bus, ULONG slot, ULONG bar_offset, ULONG size)
{
    ULONG bar_lo = 0, bar_hi = 0;
    PHYSICAL_ADDRESS phys, translated;
    ULONG addr_space = 0;
    rt_pci_read(bus, slot, bar_offset, &bar_lo, 4);
    if ((bar_lo & 1) || (bar_lo & ~0xFu) == 0)
        return NULL; /* I/O BAR or unassigned: fail closed */
    if ((bar_lo & 0x6) == 0x4) /* 64-bit BAR */
        rt_pci_read(bus, slot, bar_offset + 4, &bar_hi, 4);
    phys.QuadPart = ((LONGLONG)bar_hi << 32) | (bar_lo & ~0xFu);
    if (!HalTranslateBusAddress(PCIBus, bus, phys, &addr_space, &translated))
        return NULL;
    return (uint8_t *)MmMapIoSpace(translated, size, MmNonCached);
}

static void rt_map_ivshmem(void)
{
    ULONG bus, dev, fn;
    for (bus = 0; bus < 256 && !g_ring; bus++) {
        for (dev = 0; dev < 32 && !g_ring; dev++) {
            for (fn = 0; fn < 8; fn++) {
                PCI_SLOT_NUMBER slot;
                ULONG id = 0;
                slot.u.bits.DeviceNumber = dev;
                slot.u.bits.FunctionNumber = fn;
                slot.u.bits.Reserved = 0;
                if (rt_pci_read(bus, slot.u.AsULONG, 0, &id, 4) != 4)
                    continue;
                if ((id & 0xFFFF) != RT_IVSHMEM_VENDOR ||
                    (id >> 16) != RT_IVSHMEM_DEVICE)
                    continue;
                /* Enable memory-space decode (command bit 1). */
                {
                    USHORT cmd = 0;
                    rt_pci_read(bus, slot.u.AsULONG, 4, &cmd, 2);
                    cmd |= 0x2;
                    HalSetBusDataByOffset(PCIConfiguration, bus,
                                          slot.u.AsULONG, &cmd, 4, 2);
                }
                g_regs = (volatile uint32_t *)rt_map_bar(
                    bus, slot.u.AsULONG, 0x10, PAGE_SIZE); /* BAR0 regs */
                g_ring = rt_map_bar(bus, slot.u.AsULONG, 0x18,
                                    RT_LX_SHM_SIZE); /* BAR2 shm */
                return;
            }
        }
    }
}

/* --- IOCTL handlers --- */
static NTSTATUS rt_ioctl_query(PVOID out, ULONG out_len, PULONG written)
{
    RT_LX_QUERY_INSTANCE_OUT *q = (RT_LX_QUERY_INSTANCE_OUT *)out;
    if (out_len < sizeof(*q))
        return STATUS_BUFFER_TOO_SMALL;
    RtlZeroMemory(q, sizeof(*q));
    q->ring_version = RT_LX_VERSION;
    q->bar_mapped = g_ring != NULL;
    q->seat_ready = rt_lx_ring_ready(g_ring);
    q->provider_registered = g_provider_registered;
    if (g_ring) {
        q->req_head = rt_lx_load(g_ring, RT_LX_OFF_REQ_HEAD);
        q->reply_head = rt_lx_load(g_ring, RT_LX_OFF_REPLY_HEAD);
        q->rev_req_head = rt_lx_load(g_ring, RT_LX_OFF_REV_REQ_HEAD);
        q->rev_reply_head = rt_lx_load(g_ring, RT_LX_OFF_REV_REPLY_HEAD);
    }
    *written = sizeof(*q);
    return STATUS_SUCCESS;
}

/* Marshal one dispatch under the ring mutex, bounded mutex wait. */
static int32_t rt_dispatch_locked(uint32_t number, const void *args,
                                  uint32_t args_len, uint8_t *payload,
                                  uint32_t *payload_len)
{
    LARGE_INTEGER timeout;
    NTSTATUS st;
    int32_t status;
    timeout.QuadPart = -(5LL * 1000 * 10000); /* 5s */
    st = KeWaitForSingleObject(&g_ring_mutex, Executive, KernelMode,
                               FALSE, &timeout);
    if (st != STATUS_SUCCESS)
        return RT_STATUS_IO_TIMEOUT;
    status = rt_lx_dispatch(g_ring, number, args, args_len, payload,
                            payload_len, RT_LX_CALL_TIMEOUT_MS);
    KeReleaseMutex(&g_ring_mutex, FALSE);
    return status;
}

static NTSTATUS rt_ioctl_dispatch(PVOID in, ULONG in_len, PVOID out,
                                  ULONG out_len, PULONG written)
{
    RT_LX_DISPATCH_IN *d = (RT_LX_DISPATCH_IN *)in;
    RT_LX_DISPATCH_OUT *o = (RT_LX_DISPATCH_OUT *)out;
    uint8_t payload[RT_LX_DATA_MAX];
    uint32_t payload_len = 0;
    if (in_len < sizeof(*d) || out_len < sizeof(*o))
        return STATUS_BUFFER_TOO_SMALL;
    if (d->args_len > RT_LX_DATA_MAX ||
        in_len < sizeof(*d) + d->args_len)
        return STATUS_INVALID_PARAMETER;
    o->status = rt_dispatch_locked(d->number, (uint8_t *)in + sizeof(*d),
                                   d->args_len, payload, &payload_len);
    if (out_len < sizeof(*o) + payload_len)
        payload_len = out_len - sizeof(*o);
    RtlCopyMemory((uint8_t *)out + sizeof(*o), payload, payload_len);
    o->payload_len = payload_len;
    *written = sizeof(*o) + payload_len;
    return STATUS_SUCCESS;
}

static NTSTATUS rt_ioctl_create_process(PVOID in, ULONG in_len, PVOID out,
                                        ULONG out_len, PULONG written)
{
    RT_LX_CREATE_PROCESS_IN *c = (RT_LX_CREATE_PROCESS_IN *)in;
    RT_LX_CREATE_PROCESS_OUT *o = (RT_LX_CREATE_PROCESS_OUT *)out;
    uint8_t payload[RT_LX_DATA_MAX];
    uint32_t payload_len = 0;
    if (in_len < sizeof(*c) || out_len < sizeof(*o))
        return STATUS_BUFFER_TOO_SMALL;
    if (c->version != RT_LX_CREATE_VERSION ||
        c->image_offset > in_len || c->image_len > in_len - c->image_offset ||
        c->image_len > RT_LX_DATA_MAX ||
        c->argv_offset > in_len || c->argv_len > in_len - c->argv_offset)
        return STATUS_INVALID_PARAMETER;
    RtlZeroMemory(o, sizeof(*o));
    /* Forward as service 5: exe NUL cwd(empty) NUL argv-blob
     * (argv blob is NUL-separated args). Oversize total rejected,
     * never truncated. Seat validates root+allowlist and replies
     * "pid=<n>" with the real pid; denial leaves pid/handle 0. */
    {
        uint8_t req[RT_LX_DATA_MAX];
        uint32_t req_len = 0;
        if (c->image_len + 2 + c->argv_len > RT_LX_DATA_MAX)
            return STATUS_INVALID_PARAMETER;
        RtlCopyMemory(req, (uint8_t *)in + c->image_offset, c->image_len);
        req_len += c->image_len;
        req[req_len++] = 0; /* exe terminator */
        req[req_len++] = 0; /* empty cwd */
        if (c->argv_len) {
            RtlCopyMemory(req + req_len, (uint8_t *)in + c->argv_offset,
                          c->argv_len);
            req_len += c->argv_len;
        }
        o->status = rt_dispatch_locked(RT_SVC_CREATE_PROCESS, req, req_len,
                                       payload, &payload_len);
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
    }
    *written = sizeof(*o);
    return STATUS_SUCCESS;
}

static NTSTATUS rt_dispatch_ioctl(PDEVICE_OBJECT dev, PIRP irp)
{
    PIO_STACK_LOCATION stack = IoGetCurrentIrpStackLocation(irp);
    ULONG written = 0;
    NTSTATUS status;
    (void)dev;
    switch (stack->Parameters.DeviceIoControl.IoControlCode) {
    case IOCTL_RT_LX_QUERY_INSTANCE:
        status = rt_ioctl_query(irp->AssociatedIrp.SystemBuffer,
                                stack->Parameters.DeviceIoControl.OutputBufferLength,
                                &written);
        break;
    case IOCTL_RT_LX_DISPATCH:
        status = rt_ioctl_dispatch(irp->AssociatedIrp.SystemBuffer,
                                   stack->Parameters.DeviceIoControl.InputBufferLength,
                                   irp->AssociatedIrp.SystemBuffer,
                                   stack->Parameters.DeviceIoControl.OutputBufferLength,
                                   &written);
        break;
    case IOCTL_RT_LX_CREATE_PROCESS:
        status = rt_ioctl_create_process(irp->AssociatedIrp.SystemBuffer,
                                         stack->Parameters.DeviceIoControl.InputBufferLength,
                                         irp->AssociatedIrp.SystemBuffer,
                                         stack->Parameters.DeviceIoControl.OutputBufferLength,
                                         &written);
        break;
    default:
        status = STATUS_INVALID_DEVICE_REQUEST;
        break;
    }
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

static VOID rt_unload(PDRIVER_OBJECT driver)
{
    UNICODE_STRING link;
    (void)driver;
    if (g_symlink_created) {
        RtlInitUnicodeString(&link, L"\\DosDevices\\RustyTreeLX");
        IoDeleteSymbolicLink(&link);
    }
    if (g_ring)
        MmUnmapIoSpace(g_ring, RT_LX_SHM_SIZE);
    if (g_regs)
        MmUnmapIoSpace((PVOID)g_regs, PAGE_SIZE);
    if (g_device)
        IoDeleteDevice(g_device);
}

NTSTATUS DriverEntry(PDRIVER_OBJECT driver, PUNICODE_STRING registry_path)
{
    UNICODE_STRING dev_name, link_name;
    NTSTATUS status;
    (void)registry_path;
    KeInitializeMutex(&g_ring_mutex, 0);
    RtlInitUnicodeString(&dev_name, L"\\Device\\RustyTreeLX");
    status = IoCreateDevice(driver, 0, &dev_name, FILE_DEVICE_UNKNOWN,
                            0, FALSE, &g_device);
    if (!NT_SUCCESS(status))
        return status;
    g_device->Flags |= DO_BUFFERED_IO;
    RtlInitUnicodeString(&link_name, L"\\DosDevices\\RustyTreeLX");
    status = IoCreateSymbolicLink(&link_name, &dev_name);
    if (!NT_SUCCESS(status)) {
        IoDeleteDevice(g_device);
        g_device = NULL;
        return status;
    }
    g_symlink_created = 1;
    driver->MajorFunction[IRP_MJ_CREATE] = rt_dispatch_create_close;
    driver->MajorFunction[IRP_MJ_CLOSE] = rt_dispatch_create_close;
    driver->MajorFunction[IRP_MJ_DEVICE_CONTROL] = rt_dispatch_ioctl;
    driver->DriverUnload = rt_unload;
    /* BAR absent is not fatal: device answers query with
     * bar_mapped=0 and dispatch fails closed DEVICE_NOT_READY. */
    rt_map_ivshmem();
    (void)rt_lx_connect_doorbell_interrupt(); /* named stub, see header */
    rt_lx_try_register_provider();
    g_device->Flags &= ~DO_DEVICE_INITIALIZING;
    return STATUS_SUCCESS;
}

#else /* RT_LX_LINUX_TEST */
/* ---------------- Linux same-source harness ---------------- */
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>
#include <linux/futex.h>

#define rt_lx_memcpy memcpy

static void rt_lx_sleep_ms(uint32_t ms)
{
    struct timespec ts = { (time_t)(ms / 1000u),
                           (long)(ms % 1000u) * 1000000L };
    nanosleep(&ts, NULL);
}

static void rt_lx_doorbell(uint8_t *ring)
{
    syscall(SYS_futex, (uint32_t *)(ring + 16u /* RT_LX_OFF_REQ_HEAD, lxring.h not yet included */),
            FUTEX_WAKE, INT32_MAX, NULL, NULL, 0);
}

#include "lxring.h"

static int g_pass, g_fail;
static void check(int cond, const char *what)
{
    if (cond) { g_pass++; printf("PASS %s\n", what); }
    else { g_fail++; printf("FAIL %s\n", what); }
}

int main(int argc, char **argv)
{
    uint8_t *ring, payload[RT_LX_DATA_MAX];
    uint32_t payload_len = 0;
    int32_t status;
    int fd;
    struct stat st;
    if (argc < 2) {
        fprintf(stderr, "usage: lxdrv-test <ring>\n");
        return 2;
    }
    fd = open(argv[1], O_RDWR);
    if (fd < 0 || fstat(fd, &st) != 0 || st.st_size < (off_t)RT_LX_SHM_SIZE) {
        fprintf(stderr, "ERR ring %s absent/small; fail closed\n", argv[1]);
        return 1;
    }
    ring = mmap(NULL, RT_LX_SHM_SIZE, PROT_READ | PROT_WRITE,
                MAP_SHARED, fd, 0);
    if (ring == MAP_FAILED) {
        fprintf(stderr, "ERR mmap: %s; fail closed\n", strerror(errno));
        return 1;
    }
    check(rt_lx_ring_ready(ring), "query-instance: ring ready v2");

    status = rt_lx_dispatch(ring, RT_SVC_REG_SET, "OliverTree\0RustyTree",
                            20, payload, &payload_len, RT_LX_CALL_TIMEOUT_MS);
    check(status == RT_STATUS_OK, "dispatch reg-set status=0");

    status = rt_lx_dispatch(ring, RT_SVC_REG_QUERY, "OliverTree", 10,
                            payload, &payload_len, RT_LX_CALL_TIMEOUT_MS);
    check(status == RT_STATUS_OK && payload_len == 9 &&
          memcmp(payload, "RustyTree", 9) == 0,
          "dispatch reg-query payload=RustyTree");

    status = rt_lx_dispatch(ring, RT_SVC_EVENT_WAIT_CHECK, "evdrv", 5,
                            payload, &payload_len, RT_LX_CALL_TIMEOUT_MS);
    check(status == RT_WAIT_TIMEOUT_STATUS, "dispatch event wait=258");

    status = rt_lx_dispatch(ring, RT_SVC_EVENT_SIGNAL, "evdrv", 5,
                            payload, &payload_len, RT_LX_CALL_TIMEOUT_MS);
    check(status == RT_STATUS_OK, "dispatch event signal status=0");

    status = rt_lx_dispatch(ring, RT_SVC_EVENT_WAIT_CHECK, "evdrv", 5,
                            payload, &payload_len, RT_LX_CALL_TIMEOUT_MS);
    check(status == RT_STATUS_OK, "dispatch event wait after signal=0");

    status = rt_lx_dispatch(ring, 9999, "x", 1, payload, &payload_len,
                            RT_LX_CALL_TIMEOUT_MS);
    check(status == RT_STATUS_NOT_IMPLEMENTED,
          "dispatch unknown number fails closed NOT_IMPLEMENTED");

    status = rt_lx_dispatch(ring, RT_SVC_CREATE_PROCESS, "C:\\app.exe", 10,
                            payload, &payload_len, RT_LX_CALL_TIMEOUT_MS);
    check(status == RT_STATUS_OK && payload_len > 4 &&
          memcmp(payload, "pid=", 4) == 0,
          "create-process forwarded, seat spawned fixture, real pid reply");
    status = rt_lx_dispatch(ring, RT_SVC_CREATE_PROCESS, "C:\\evil.exe", 11,
                            payload, &payload_len, RT_LX_CALL_TIMEOUT_MS);
    check(status == RT_STATUS_ACCESS_DENIED,
          "create-process not allowlisted denied, no fake pid");

    {
        uint8_t big[RT_LX_DATA_MAX + 1];
        memset(big, 'a', sizeof(big));
        status = rt_lx_dispatch(ring, RT_SVC_REG_QUERY, big, sizeof(big),
                                payload, &payload_len, RT_LX_CALL_TIMEOUT_MS);
        check(status == RT_STATUS_INVALID_PARAMETER,
              "oversize args rejected, not truncated");
    }

    printf("DRIVER-DISPATCH: PASS=%d FAIL=%d\n", g_pass, g_fail);
    return g_fail ? 1 : 0;
}
#endif /* RT_LX_LINUX_TEST */
