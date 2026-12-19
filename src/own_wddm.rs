//! Our own WDDM adapter driver — RustyTree's own code, no genuine dxgkrnl.sys.
//!
//! The pivot (user, 2026-12-01 ~07:30 PST): build RustyTree with Jotaro's /
//! Muse's own code, NOT Microsoft's code. The genuine-dxgkrnl hosting route
//! (gate 10 + L3 FDO) is PARKED — gate 10 stays a frozen checkpoint for
//! reference only. This module is the forward route: a Rust WDDM-compatible
//! adapter driver that answers the D3DKMT IOCTL surface itself and drives
//! the stub miniport callbacks (already our Rust code in dxgkrnl.rs)
//! directly — no genuine driver in the path.
//!
//! What it provides:
//! - \Device\DxgKrnl (our own control device) on the IRP core with Rust
//!   dispatch for CREATE / CLOSE / DEVICE_CONTROL. No guest driver
//!   addresses are set on it, so the dispatcher routes IRPs to our Rust
//!   dispatch table (not a guest bridge).
//! - One adapter (host GTX 1060 3GB: 3 GiB VRAM + 1 GiB aperture, the 8
//!   D3D formats), enumerated by ENUMADAPTERS.
//! - AddDevice: our own FDO (IRP-core device + guest DEVICE_OBJECT) and
//!   the miniport's private adapter context (non-NULL, retained).
//! - StartDevice: adapter initialization (1 source, 1 child, interrupt
//!   connected on vector 11).
//! - D3DKMT IOCTLs the UMD needs: ENUMADAPTERS, OPENADAPTERFROMLUID,
//!   CLOSEADAPTER, QUERYADAPTERINFO, CREATEDEVICE, DESTROYDEVICE,
//!   CREATECONTEXT, DESTROYCONTEXT, CREATEALLOCATION, RENDER, PRESENT.
//!   Each routes to the miniport callback that already implements it.
//! - Present: the miniport's Present, headless (no HWND, no window —
//!   the present is verified by present_count + last_present_color and
//!   the fence). The real present path for apps is DXVK -> Vulkan ->
//!   host GPU -> Wayland (Qt shell); this driver is the adapter the UMD
//!   talks to, not the renderer.
//! - Registration path (no test-only shortcuts): the bus PDO is created
//!   by own_create_pdo, the PnP manager invokes AddDevice through the
//!   DriverExtension entry point (own_pnp_add_device), START_DEVICE
//!   arrives as an IRP_MN_START_DEVICE through the IRP core
//!   (own_pnp_start_device), and StartDevice registers the adapter in
//!   the D3DKMT adapter list — ENUMADAPTERS is empty before that and
//!   after REMOVE_DEVICE (own_pnp_remove_device).
//!
//! Smallest valid adapter: one adapter, one device, one context, one
//! allocation at a time is all the test exercises. No full WDDM.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::dllmain::call_win64_6;
use crate::dxgkrnl::{
    fabricate_driver_object, mp_add_device, mp_create_allocation, mp_create_context,
    mp_create_device, mp_dpc_routine, mp_interrupt_routine, mp_present, mp_query_adapter_info,
    mp_render, mp_start_device, mp_submit_command, set_miniport_driver_object,
    CREATEALLOC_INFO, CREATEALLOC_NUM, CREATECTX_CONTEXT_INFO, DO_DEVICE_OBJECT,
    DO_DRIVER_EXTENSION,
    IOCTL_D3DKMT_CREATEALLOCATION, IOCTL_D3DKMT_CREATECONTEXT, IOCTL_D3DKMT_CREATEDEVICE,
    IOCTL_D3DKMT_ENUMADAPTERS, IOCTL_D3DKMT_PRESENT, IOCTL_D3DKMT_QUERYADAPTERINFO,
    IOCTL_D3DKMT_RENDER, PRESENT_COLOR, QAI_OUTPUT, QAI_OUTPUT_SIZE, QAI_QUERYSEGMENT,
    QAI_TYPE,
    STATUS_INVALID_PARAMETER, STATUS_NOT_SUPPORTED, STATUS_SUCCESS, SUBMIT_FENCE_ID,
};
use crate::io::{
    IoManager, Irp, IrpParameters, IRP_MJ_CLOSE, IRP_MJ_CREATE, IRP_MJ_DEVICE_CONTROL,
    IRP_MJ_PNP, IRP_MN_REMOVE_DEVICE, IRP_MN_START_DEVICE, stub_resources,
};
use crate::ntshim::{
    g_rd_u32, g_rd_u64, g_wr_u32, g_wr_u64, g_zero, guest_alloc, register_guest_object,
    register_interrupt, InterruptInfo, DEVICE_OBJECT_SIZE, DEV_CHARACTERISTICS,
    DEV_DEVICE_EXTENSION, DEV_DEVICE_TYPE, DEV_DRIVER_OBJECT, DEV_NEXT_DEVICE,
    DEV_STACK_SIZE, KDPC_DEFERRED_CONTEXT, KDPC_DEFERRED_ROUTINE, KDPC_SIZE,
};
use crate::ob::{manager, Object};

/// Our driver name under \Driver\.
pub const OWN_DRIVER_NAME: &str = "RustyTreeDxg";
/// The adapter LUID we report.
pub const ADAPTER_LUID_LOW: u32 = 0x5254_5954; // "RTYT"
pub const ADAPTER_LUID_HIGH: u32 = 0x0000_0001;
pub const ADAPTER_LUID: u64 = ((ADAPTER_LUID_HIGH as u64) << 32) | ADAPTER_LUID_LOW as u64;
/// The single adapter handle ENUMADAPTERS returns.
pub const ADAPTER_HANDLE: u32 = 1;

/// One registered adapter: the record the D3DKMT adapter list is built
/// from (LUID, handle, source count, description). The registry holds
/// this record only while the adapter is started (registered); before
/// StartDevice and after RemoveDevice the list is empty.
#[derive(Clone, Copy)]
pub struct OwnAdapterRecord {
    pub luid: u64,
    pub handle: u32,
    pub num_sources: u32,
    pub description: &'static str,
}

/// The single adapter record (host GTX 1060 3GB: 3 GiB VRAM + 1 GiB aperture).
pub const ADAPTER_RECORD: OwnAdapterRecord = OwnAdapterRecord {
    luid: ADAPTER_LUID,
    handle: ADAPTER_HANDLE,
    num_sources: 1,
    description: "RustyTree WDDM Adapter (GTX 1060 3GB)",
};

/// KMTQUERYADAPTERINFOTYPE values (d3dkmthk.h, counted from the
/// Microsoft Learn enum: UMDRIVERPRIVATE=0, UMDRIVERNAME=1,
/// UMOPENGLINFO=2, GETSEGMENTSIZE=3, ADAPTERGUID=4, FLIPQUEUEINFO=5,
/// ADAPTERADDRESS=6, SETWORKINGSETINFO=7, ADAPTERREGISTRYINFO=8).
/// NOTE: these are the user-mode (KMT) numbers, NOT the miniport
/// (DXGK) numbers — DXGKQAITYPE_UMDRIVERPRIVATE=0, DRIVERCAPS=1,
/// QUERYSEGMENT=2. The handler translates where they differ (see
/// d3dkmt_queryadapterinfo).
pub const KMTQAITYPE_UMDRIVERPRIVATE: u32 = 0;
pub const KMTQAITYPE_UMDRIVERNAME: u32 = 1;
pub const KMTQAITYPE_GETSEGMENTSIZE: u32 = 3;
pub const KMTQAITYPE_ADAPTERREGISTRYINFO: u32 = 8;

/// KMTUMDVERSION_DX11 (d3dkmthk.h): DX9=0, DX10=1, DX11=2, DX12=3.
pub const KMTUMDVERSION_DX11: u32 = 2;

/// MAX_PATH in WCHARs (D3DKMT_ADAPTERREGISTRYINFO /
/// D3DKMT_UMDFILENAMEINFO fields).
pub const REGISTRY_STRING_WCHARS: usize = 260;
/// D3DKMT_ADAPTERREGISTRYINFO size: 4 x WCHAR[260] = 2080 bytes.
pub const ADAPTERREGISTRYINFO_SIZE: u32 = 2080;
/// D3DKMT_UMDFILENAMEINFO size: Version (4) + WCHAR[260] (520) = 524.
pub const UMDFILENAMEINFO_SIZE: u32 = 524;

/// The user-mode driver DLL a D3D11 runtime loads for our adapter
/// (reported by KMTQAITYPE_UMDRIVERNAME). The DXVK-backed UMD itself
/// is a later slice; this is the file name the registration declares.
pub const OUR_UMD_FILENAME: &str = "rustytreed3d11.dll";

/// Registry strings for our adapter (D3DKMT_ADAPTERREGISTRYINFO).
pub const ADAPTER_REGISTRY_ADAPTER_STRING: &str = "NVIDIA GeForce GTX 1060 3GB";
pub const ADAPTER_REGISTRY_BIOS_STRING: &str = "RustyTree WDDM BIOS 1.0";
pub const ADAPTER_REGISTRY_DAC_TYPE: &str = "Integrated RAMDAC";
pub const ADAPTER_REGISTRY_CHIP_TYPE: &str = "GeForce GTX 1060";
/// FILE_DEVICE_VIDEO (the FDO's device type).
pub const FILE_DEVICE_VIDEO: u32 = 0x23;
/// HWND slot in the PRESENT buffer (@8): 0 = headless (miniport state
/// only), otherwise the Wayland surface the present paints.
pub const PRESENT_HWND: u64 = 8;
/// DEVICE_OBJECT.Dpc offset (see shim_IoRequestDpc: device_object + 144).
pub const DEV_DPC: u64 = 144;
/// Interrupt vector for the adapter (matches the stub resources: IRQ 11).
pub const ADAPTER_IRQ: u32 = 11;

/// D3DKMT IOCTLs beyond the ones in dxgkrnl.rs (CTL_CODE(0x23, func,
/// METHOD_BUFFERED, FILE_ANY_ACCESS)).
pub const IOCTL_D3DKMT_OPENADAPTERFROMLUID: u32 = 0x230408;
pub const IOCTL_D3DKMT_CLOSEADAPTER: u32 = 0x23040C;
pub const IOCTL_D3DKMT_DESTROYDEVICE: u32 = 0x230484;
pub const IOCTL_D3DKMT_DESTROYCONTEXT: u32 = 0x23048C;
/// D3DKMTOpenAdapterFromHdc (CTL_CODE(0x23, 0x105, ...)): func 0x105.
/// Derivation, not a header dump: dxgkrnl.rs proves 0x100
/// ENUMADAPTERS, 0x102 OPENADAPTERFROMLUID, 0x103 CLOSEADAPTER and
/// 0x104 QUERYADAPTERINFO; the WDK d3dkmthk.h open-adapter family
/// follows QUERYADAPTERINFO in that order (FROMHDC, then
/// FROMGDIDISPLAYNAME, FROMDEVICENAME), and 0x101 is unassigned in
/// the public header. A raw-immediate check of the genuine
/// dxgkrnl.sys came back empty — its dispatch is table-driven, so
/// that check was inconclusive, not a refutation.
pub const IOCTL_D3DKMT_OPENADAPTERFROMHDC: u32 = 0x230414;

/// One created device (UMD handle -> miniport adapter context).
#[derive(Clone, Copy)]
pub struct OwnDevice {
    pub miniport_ctx: u64,
}

/// One created context (UMD handle -> miniport context + DMA buffer).
#[derive(Clone, Copy)]
pub struct OwnContext {
    pub miniport_ctx: u64,
    pub dma_buffer: u64,
    pub dma_size: u32,
}

/// Our driver's state (single adapter).
pub struct OwnWddmState {
    pub driver_object: u64,
    pub control_device: Option<std::sync::Arc<Object>>,
    pub fdo: u64,
    pub fdo_obj: Option<std::sync::Arc<Object>>,
    pub pdo: u64,
    pub pdo_obj: Option<std::sync::Arc<Object>>,
    pub miniport_ctx: u64,
    pub started: bool,
    pub registered: bool,
    pub next_handle: u32,
    pub next_fence: u32,
    pub devices: HashMap<u32, OwnDevice>,
    pub contexts: HashMap<u32, OwnContext>,
}

static OWN: std::sync::LazyLock<Mutex<OwnWddmState>> = std::sync::LazyLock::new(|| {
    Mutex::new(OwnWddmState {
        driver_object: 0,
        control_device: None,
        fdo: 0,
        fdo_obj: None,
        pdo: 0,
        pdo_obj: None,
        miniport_ctx: 0,
        started: false,
        registered: false,
        next_handle: 2, // 1 is the adapter handle
        next_fence: 1,
        devices: HashMap::new(),
        contexts: HashMap::new(),
    })
});

/// Our driver object (guest DRIVER_OBJECT), 0 until init.
pub fn own_driver_object() -> u64 {
    OWN.lock().unwrap().driver_object
}

/// Our adapter FDO (guest DEVICE_OBJECT), 0 until AddDevice.
pub fn own_fdo() -> u64 {
    OWN.lock().unwrap().fdo
}

/// Our miniport adapter context, 0 until AddDevice.
pub fn own_miniport_ctx() -> u64 {
    OWN.lock().unwrap().miniport_ctx
}

/// Whether StartDevice has run.
pub fn own_started() -> bool {
    OWN.lock().unwrap().started
}

/// The bus PDO (guest DEVICE_OBJECT), 0 until own_create_pdo.
pub fn own_pdo() -> u64 {
    OWN.lock().unwrap().pdo
}

/// The bus PDO object, if created.
pub fn own_pdo_object() -> Option<std::sync::Arc<Object>> {
    OWN.lock().unwrap().pdo_obj.clone()
}

/// The adapter FDO object, if created.
pub fn own_fdo_object() -> Option<std::sync::Arc<Object>> {
    OWN.lock().unwrap().fdo_obj.clone()
}

/// Whether the adapter is registered in the D3DKMT adapter list.
pub fn own_adapter_registered() -> bool {
    OWN.lock().unwrap().registered
}

/// The registered adapter record, if the adapter is registered.
pub fn own_adapter_record() -> Option<OwnAdapterRecord> {
    if OWN.lock().unwrap().registered {
        Some(ADAPTER_RECORD)
    } else {
        None
    }
}

/// The \Device\DxgKrnl object, if registered.
pub fn own_device_object() -> Option<std::sync::Arc<Object>> {
    let mut mgr = manager().lock().unwrap();
    match mgr.open_by_name("\\\\Device\\\\DxgKrnl") {
        Ok((h, o)) => {
            let _ = mgr.close_handle(h);
            Some(o)
        }
        Err(_) => None,
    }
}

/// Whether the control device has our Rust dispatch installed
/// (CREATE / CLOSE / DEVICE_CONTROL).
pub fn own_dispatch_installed() -> bool {
    let obj = match own_device_object() {
        Some(o) => o,
        None => return false,
    };
    let data = obj.data.lock().unwrap();
    if let crate::ob::ObjectData::Device { state } = &*data {
        state.dispatch[IRP_MJ_CREATE as usize].is_some()
            && state.dispatch[IRP_MJ_CLOSE as usize].is_some()
            && state.dispatch[IRP_MJ_DEVICE_CONTROL as usize].is_some()
    } else {
        false
    }
}

/// Initialize our driver: fabricate the guest DRIVER_OBJECT and create
/// \Device\DxgKrnl on the IRP core with Rust dispatch (no guest addrs,
/// so IRPs route to our dispatch table, not a guest bridge).
pub fn own_driver_init() -> Result<(u64, std::sync::Arc<Object>), u64> {
    let drv = fabricate_driver_object("\\\\Driver\\\\RustyTreeDxg", 0);
    set_miniport_driver_object(drv);
    // Install our AddDevice entry point in DriverExtension->AddDevice,
    // so the PnP manager can invoke it (own_pnp_add_device) the way it
    // invokes a real driver's AddDevice — no direct test-only call.
    let ext = g_rd_u64(drv + DO_DRIVER_EXTENSION);
    g_wr_u64(ext + 8, own_add_device_win64 as *const () as u64);
    let mut mgr = manager().lock().unwrap();
    let mut io = IoManager::new();
    let (h, dev) = io.create_device(
        &mut mgr,
        Some("DxgKrnl"),
        OWN_DRIVER_NAME,
        crate::io::FILE_DEVICE_UNKNOWN,
        0,
    )?;
    dev.permanent
        .store(true, std::sync::atomic::Ordering::Relaxed);
    io.install_default_dispatch(&dev);
    io.set_dispatch(&dev, IRP_MJ_CREATE, own_create_dispatch);
    io.set_dispatch(&dev, IRP_MJ_CLOSE, own_close_dispatch);
    io.set_dispatch(&dev, IRP_MJ_DEVICE_CONTROL, own_device_control_dispatch);
    let _ = mgr.close_handle(h);
    {
        let mut st = OWN.lock().unwrap();
        st.driver_object = drv;
        st.control_device = Some(dev.clone());
    }
    Ok((drv, dev))
}

// ---------------------------------------------------------------------------
// PnP: AddDevice / StartDevice (our own — no genuine dxgkrnl in the path).
// ---------------------------------------------------------------------------

/// AddDevice entry point as the PnP manager calls it: Win64 ABI
/// (DriverObject, PhysicalDeviceObject). Forwards to own_add_device.
/// Stored in DriverExtension->AddDevice by own_driver_init.
pub extern "win64" fn own_add_device_win64(_driver_object: u64, pdo: u64) -> u64 {
    own_add_device(pdo)
}

/// PnP manager: invoke the driver's AddDevice entry point (installed in
/// DriverExtension->AddDevice by own_driver_init) with (DriverObject,
/// PDO). This is the path the PnP manager takes when a PDO appears —
/// the same shape as dxgkrnl::pnp_add_device for the genuine miniport.
pub fn own_pnp_add_device(driver_object: u64, pdo: u64) -> u64 {
    let ext = g_rd_u64(driver_object + DO_DRIVER_EXTENSION);
    if ext == 0 {
        eprintln!("[own-wddm] PnP AddDevice: no DriverExtension");
        return STATUS_INVALID_PARAMETER;
    }
    let add = g_rd_u64(ext + 8);
    if add == 0 {
        eprintln!("[own-wddm] PnP AddDevice: no AddDevice in DriverExtension");
        return STATUS_INVALID_PARAMETER;
    }
    let st = unsafe { call_win64_6(add, driver_object, pdo, 0, 0, 0, 0) };
    eprintln!("[own-wddm] PnP AddDevice -> {:#x}", st);
    st
}

/// Create the bus PDO for the adapter: an IRP-core device object (bus
/// driver "PCI") plus a guest DEVICE_OBJECT with the same fields
/// fabricate_pdo uses (Type=3, Size=0x110, DeviceType=VIDEO,
/// StackSize=1), registered so the FDO can attach to it. Returns
/// (guest_pdo, ob_pdo).
pub fn own_create_pdo() -> Result<(u64, std::sync::Arc<Object>), u64> {
    let mut mgr = manager().lock().unwrap();
    let mut io = IoManager::new();
    let (h, pdo_obj) = io.create_device(&mut mgr, None, "PCI", FILE_DEVICE_VIDEO, 0)?;
    let _ = mgr.close_handle(h);
    let guest_pdo = guest_alloc(DEVICE_OBJECT_SIZE);
    g_zero(guest_pdo, DEVICE_OBJECT_SIZE);
    crate::ntshim::g_wr_u16(guest_pdo, 3);
    crate::ntshim::g_wr_u16(guest_pdo + 2, DEVICE_OBJECT_SIZE as u16);
    g_wr_u32(guest_pdo + DEV_DEVICE_TYPE, FILE_DEVICE_VIDEO);
    crate::ntshim::g_wr_u8(guest_pdo + DEV_STACK_SIZE, 1);
    register_guest_object(guest_pdo, pdo_obj.clone());
    io.install_default_dispatch(&pdo_obj);
    {
        let mut s = OWN.lock().unwrap();
        s.pdo = guest_pdo;
        s.pdo_obj = Some(pdo_obj.clone());
    }
    Ok((guest_pdo, pdo_obj))
}

/// AddDevice: create our FDO (unnamed IRP-core device + guest
/// DEVICE_OBJECT), link it into the driver object's DeviceObject head,
/// and call the miniport AddDevice (which allocates the private adapter
/// context). Returns NTSTATUS.
pub fn own_add_device(pdo: u64) -> u64 {
    let (fdo_obj, guest_fdo, kdpc) = {
        let mut mgr = manager().lock().unwrap();
        let mut io = IoManager::new();
        let (h, fdo_obj) = match io.create_device(&mut mgr, None, OWN_DRIVER_NAME, FILE_DEVICE_VIDEO, 0) {
            Ok(v) => v,
            Err(s) => return s,
        };
        let _ = mgr.close_handle(h);
        // Guest DEVICE_OBJECT for the FDO.
        let drv = OWN.lock().unwrap().driver_object;
        let guest_fdo = guest_alloc(DEVICE_OBJECT_SIZE);
        g_zero(guest_fdo, DEVICE_OBJECT_SIZE);
        crate::ntshim::g_wr_u16(guest_fdo, 3);
        crate::ntshim::g_wr_u16(guest_fdo + 2, DEVICE_OBJECT_SIZE as u16);
        g_wr_u64(guest_fdo + DEV_DRIVER_OBJECT, drv);
        g_wr_u64(guest_fdo + DEV_NEXT_DEVICE, 0);
        g_wr_u64(guest_fdo + DEV_DEVICE_EXTENSION, 0);
        g_wr_u32(guest_fdo + DEV_DEVICE_TYPE, FILE_DEVICE_VIDEO);
        g_wr_u32(guest_fdo + DEV_CHARACTERISTICS, 0);
        crate::ntshim::g_wr_u8(guest_fdo + DEV_STACK_SIZE, 1);
        // FDO DPC (DEVICE_OBJECT.Dpc): KDPC with our DpcRoutine, so the
        // ISR's IoRequestDpc queues it.
        let kdpc = guest_alloc(KDPC_SIZE);
        g_zero(kdpc, KDPC_SIZE);
        g_wr_u64(kdpc + KDPC_DEFERRED_ROUTINE, mp_dpc_routine as *const () as u64);
        g_wr_u64(kdpc + KDPC_DEFERRED_CONTEXT, 0);
        g_wr_u64(guest_fdo + DEV_DPC, kdpc);
        // Link the FDO into the driver object's DeviceObject head (this
        // is what the miniport AddDevice reads for the FDO).
        g_wr_u64(drv + DO_DEVICE_OBJECT, guest_fdo);
        register_guest_object(guest_fdo, fdo_obj.clone());
        // Attach the FDO above the PDO, if the PDO was created through
        // own_create_pdo (a guest-only PDO from an older caller has no
        // ob object and is left unattached).
        if let Some(pdo_obj) = crate::ntshim::lookup_guest_object(pdo) {
            let _ = io.attach_device(&fdo_obj, &pdo_obj);
        }
        // PNP + CREATE/CLOSE dispatch on the FDO.
        io.install_default_dispatch(&fdo_obj);
        io.set_dispatch(&fdo_obj, IRP_MJ_PNP, own_pnp_dispatch);
        io.set_dispatch(&fdo_obj, IRP_MJ_CREATE, own_create_dispatch);
        io.set_dispatch(&fdo_obj, IRP_MJ_CLOSE, own_close_dispatch);
        (fdo_obj, guest_fdo, kdpc)
    };
    // Call the miniport AddDevice (it reads the FDO from the driver
    // object). The manager lock is not held here.
    let out_ctx = guest_alloc(8);
    g_wr_u64(out_ctx, 0);
    let st = unsafe {
        call_win64_6(mp_add_device as *const () as u64, pdo, out_ctx, 0, 0, 0, 0)
    };
    if st != 0 {
        eprintln!("[own-wddm] AddDevice -> {:#x}", st);
        return st;
    }
    let ctx = g_rd_u64(out_ctx);
    if ctx == 0 {
        eprintln!("[own-wddm] AddDevice: miniport returned NULL context");
        return STATUS_INVALID_PARAMETER;
    }
    // Point the FDO DPC context at the miniport context.
    g_wr_u64(kdpc + KDPC_DEFERRED_CONTEXT, ctx);
    {
        let mut s = OWN.lock().unwrap();
        s.fdo = guest_fdo;
        s.fdo_obj = Some(fdo_obj);
        s.miniport_ctx = ctx;
    }
    eprintln!(
        "[own-wddm] AddDevice: ctx={:#x} fdo={:#x}",
        ctx, guest_fdo
    );
    STATUS_SUCCESS
}

/// StartDevice: adapter initialization (1 source, 1 child) and connect
/// the interrupt (vector 11: ISR + DPC). Idempotent — a second call is
/// a no-op success. Returns NTSTATUS.
pub fn own_start_device() -> u64 {
    {
        let s = OWN.lock().unwrap();
        if s.started {
            return STATUS_SUCCESS;
        }
    }
    let ctx = OWN.lock().unwrap().miniport_ctx;
    if ctx == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let num_sources = guest_alloc(4);
    let num_children = guest_alloc(4);
    g_wr_u32(num_sources, 0);
    g_wr_u32(num_children, 0);
    let st = unsafe {
        call_win64_6(
            mp_start_device as *const () as u64,
            ctx,
            0,
            0,
            num_sources,
            num_children,
            0,
        )
    };
    if st != 0 {
        eprintln!("[own-wddm] StartDevice -> {:#x}", st);
        return st;
    }
    // Connect the interrupt: the test's trigger_interrupt() runs the
    // ISR, which queues the DPC that publishes the fence.
    register_interrupt(InterruptInfo {
        vector: ADAPTER_IRQ,
        isr: mp_interrupt_routine as *const () as u64,
        isr_context: ctx,
        dpc_routine: mp_dpc_routine as *const () as u64,
        dpc_context: ctx,
        interrupt_object: guest_alloc(256),
    });
    {
        let mut s = OWN.lock().unwrap();
        s.started = true;
        // Register the adapter: from here a D3DKMT client can enumerate
        // and open it. Before StartDevice the adapter list is empty.
        s.registered = true;
    }
    eprintln!("[own-wddm] StartDevice: 1 source, 1 child, interrupt vector {}", ADAPTER_IRQ);
    STATUS_SUCCESS
}

/// PnP REMOVE_DEVICE: unregister the adapter (no longer enumerable or
/// openable) and drop live device/context handles. The FDO object
/// itself stays until its references drop; the registry is what gates
/// visibility, and a removed FDO takes no further PnP IRPs
/// (send_pnp_irp returns NO_SUCH_DEVICE for it).
fn own_remove_device() -> u64 {
    {
        let mut s = OWN.lock().unwrap();
        s.registered = false;
        s.started = false;
        s.devices.clear();
        s.contexts.clear();
    }
    eprintln!("[own-wddm] RemoveDevice: adapter unregistered");
    STATUS_SUCCESS
}

/// PnP manager: send IRP_MN_START_DEVICE to our FDO through the IRP
/// core (IoManager::send_pnp_irp) with the stub resource list. This is
/// the path the PnP manager takes after AddDevice — not a direct call
/// into own_start_device. Returns NTSTATUS.
pub fn own_pnp_start_device() -> u64 {
    let fdo_obj = match OWN.lock().unwrap().fdo_obj.clone() {
        Some(o) => o,
        None => return STATUS_INVALID_PARAMETER,
    };
    let mut mgr = manager().lock().unwrap();
    let mut io = IoManager::new();
    io.send_pnp_irp(&mut mgr, &fdo_obj, IRP_MN_START_DEVICE, Some(stub_resources()))
}

/// PnP manager: send IRP_MN_REMOVE_DEVICE to our FDO through the IRP
/// core. Returns NTSTATUS.
pub fn own_pnp_remove_device() -> u64 {
    let fdo_obj = match OWN.lock().unwrap().fdo_obj.clone() {
        Some(o) => o,
        None => return STATUS_INVALID_PARAMETER,
    };
    let mut mgr = manager().lock().unwrap();
    let mut io = IoManager::new();
    io.send_pnp_irp(&mut mgr, &fdo_obj, IRP_MN_REMOVE_DEVICE, None)
}

// ---------------------------------------------------------------------------
// IRP dispatch (Rust functions installed on the devices).
// ---------------------------------------------------------------------------

/// IRP_MJ_CREATE: the open always succeeds — the device exists.
fn own_create_dispatch(io: &mut IoManager, _ob: &mut crate::ob::ObjectManager, irp: &mut Irp) -> u64 {
    irp.status = STATUS_SUCCESS;
    io.complete_request(irp)
}

/// IRP_MJ_CLOSE: always succeeds.
fn own_close_dispatch(io: &mut IoManager, _ob: &mut crate::ob::ObjectManager, irp: &mut Irp) -> u64 {
    irp.status = STATUS_SUCCESS;
    io.complete_request(irp)
}

/// IRP_MJ_DEVICE_CONTROL: route the D3DKMT IOCTL to our handler.
fn own_device_control_dispatch(
    io: &mut IoManager,
    _ob: &mut crate::ob::ObjectManager,
    irp: &mut Irp,
) -> u64 {
    let code = match irp.parameters {
        IrpParameters::DeviceControl { code } => code,
        _ => {
            irp.status = STATUS_INVALID_PARAMETER;
            irp.information = 0;
            return io.complete_request(irp);
        }
    };
    let buf = irp.input_buffer;
    let (status, info) = d3dkmt_dispatch(code, buf, irp.input_len, irp.output_len);
    irp.status = status;
    irp.information = info;
    io.complete_request(irp)
}

/// IRP_MJ_PNP on the FDO: START_DEVICE runs our start (idempotent),
/// REMOVE_DEVICE unregisters the adapter; every other minor succeeds
/// without changing state.
fn own_pnp_dispatch(io: &mut IoManager, _ob: &mut crate::ob::ObjectManager, irp: &mut Irp) -> u64 {
    let st = match irp.minor_function {
        IRP_MN_START_DEVICE => own_start_device(),
        IRP_MN_REMOVE_DEVICE => own_remove_device(),
        _ => STATUS_SUCCESS,
    };
    irp.status = st;
    io.complete_request(irp)
}

// ---------------------------------------------------------------------------
// D3DKMT IOCTL handlers (METHOD_BUFFERED — input and output share one
// buffer; the layouts below are the ones the test drives).
// ---------------------------------------------------------------------------

/// Route one D3DKMT IOCTL. Returns (NTSTATUS, information bytes).
fn d3dkmt_dispatch(code: u32, buf: u64, _in_len: u64, _out_len: u64) -> (u64, u64) {
    if buf == 0 {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    match code {
        IOCTL_D3DKMT_ENUMADAPTERS => d3dkmt_enumadapters(buf),
        IOCTL_D3DKMT_OPENADAPTERFROMLUID => d3dkmt_openadapterfromluid(buf),
        IOCTL_D3DKMT_OPENADAPTERFROMHDC => d3dkmt_openadapterfromhdc(buf),
        IOCTL_D3DKMT_CLOSEADAPTER => (STATUS_SUCCESS, 0),
        IOCTL_D3DKMT_QUERYADAPTERINFO => d3dkmt_queryadapterinfo(buf),
        IOCTL_D3DKMT_CREATEDEVICE => d3dkmt_createdevice(buf),
        IOCTL_D3DKMT_DESTROYDEVICE => d3dkmt_destroydevice(buf),
        IOCTL_D3DKMT_CREATECONTEXT => d3dkmt_createcontext(buf),
        IOCTL_D3DKMT_DESTROYCONTEXT => d3dkmt_destroycontext(buf),
        IOCTL_D3DKMT_CREATEALLOCATION => d3dkmt_createallocation(buf),
        IOCTL_D3DKMT_RENDER => d3dkmt_render(buf),
        IOCTL_D3DKMT_PRESENT => d3dkmt_present(buf),
        _ => {
            eprintln!("[own-wddm] IOCTL {:#x} not supported", code);
            (STATUS_NOT_SUPPORTED, 0)
        }
    }
}

/// ENUMADAPTERS (392 bytes: NumAdapters @0, Adapters[16] @8, 24 each).
/// One adapter: our LUID, 1 source.
fn d3dkmt_enumadapters(buf: u64) -> (u64, u64) {
    let rec = match own_adapter_record() {
        Some(r) => r,
        None => {
            // Not registered (before StartDevice / after RemoveDevice):
            // the adapter list is empty.
            g_wr_u32(buf, 0);
            return (STATUS_SUCCESS, 4);
        }
    };
    g_wr_u32(buf, 1); // NumAdapters
    let a0 = buf + 8;
    g_wr_u32(a0, rec.handle); // hAdapter
    g_wr_u32(a0 + 8, rec.luid as u32); // AdapterLuid.LowPart
    g_wr_u32(a0 + 12, (rec.luid >> 32) as u32); // AdapterLuid.HighPart
    g_wr_u32(a0 + 16, rec.num_sources); // NumOfSources
    g_wr_u32(a0 + 20, 0); // bPresentMoveRegionsPreferred
    (STATUS_SUCCESS, 32)
}

/// OPENADAPTERFROMLUID: hAdapter @0 (out), AdapterLuid @8 (in).
fn d3dkmt_openadapterfromluid(buf: u64) -> (u64, u64) {
    if !own_adapter_registered() {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    let luid = g_rd_u64(buf + 8);
    if luid != ADAPTER_LUID {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    g_wr_u32(buf, ADAPTER_HANDLE);
    (STATUS_SUCCESS, 16)
}

/// OPENADAPTERFROMHDC (32 bytes: hDc @0 [in], hAdapter @8 [out],
/// AdapterLuid @16 [out], VidPnSourceId @24 [out]). The GDI path: an
/// HDC for one of our displays maps to our single adapter, source 0.
/// Any non-zero HDC maps to the adapter (one adapter, one display);
/// HDC 0 is invalid, and the adapter must be registered. Multi-adapter
/// / multi-monitor HDC routing is future work — with one adapter every
/// display is ours.
fn d3dkmt_openadapterfromhdc(buf: u64) -> (u64, u64) {
    if !own_adapter_registered() {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    let hdc = g_rd_u64(buf);
    if hdc == 0 {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    g_wr_u32(buf + 8, ADAPTER_HANDLE);
    g_wr_u64(buf + 16, ADAPTER_LUID);
    g_wr_u32(buf + 24, 0); // VidPnSourceId: our single source
    (STATUS_SUCCESS, 32)
}

/// Write `s` as UTF-16LE into guest memory at `addr`,
/// NUL-terminated, zero-filling the whole `field_wchars`-wide field.
/// Returns false if the string does not fit (needs len+1 <= field).
fn write_wstr_field(addr: u64, field_wchars: usize, s: &str) -> bool {
    let units: Vec<u16> = s.encode_utf16().collect();
    if units.len() + 1 > field_wchars {
        return false;
    }
    g_zero(addr, field_wchars * 2);
    for (i, u) in units.iter().enumerate() {
        crate::ntshim::g_wr_u16(addr + (i as u64) * 2, *u);
    }
    true
}

/// KMTQAITYPE_UMDRIVERNAME: D3DKMT_UMDFILENAMEINFO (524 bytes:
/// Version @0 [in], UmdFileName WCHAR[260] @4 [out]). Only the D3D11
/// UMD is served — that is our DXVK-backed path; other versions have
/// no UMD behind them yet and get NOT_SUPPORTED.
fn d3dkmt_qai_umdrivername(out: u64, out_size: u32) -> (u64, u64) {
    if out_size < UMDFILENAMEINFO_SIZE {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    let version = g_rd_u32(out);
    if version != KMTUMDVERSION_DX11 {
        return (STATUS_NOT_SUPPORTED, 0);
    }
    if !write_wstr_field(out + 4, REGISTRY_STRING_WCHARS, OUR_UMD_FILENAME) {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    (STATUS_SUCCESS, UMDFILENAMEINFO_SIZE as u64)
}

/// KMTQAITYPE_ADAPTERREGISTRYINFO: D3DKMT_ADAPTERREGISTRYINFO
/// (2080 bytes: AdapterString @0, BiosString @520, DacType @1040,
/// ChipType @1560, each WCHAR[260]). The registry strings for our
/// adapter, from the registration record.
fn d3dkmt_qai_adapterregistryinfo(out: u64, out_size: u32) -> (u64, u64) {
    if out_size < ADAPTERREGISTRYINFO_SIZE {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    let ok = write_wstr_field(out, REGISTRY_STRING_WCHARS, ADAPTER_REGISTRY_ADAPTER_STRING)
        && write_wstr_field(out + 520, REGISTRY_STRING_WCHARS, ADAPTER_REGISTRY_BIOS_STRING)
        && write_wstr_field(out + 1040, REGISTRY_STRING_WCHARS, ADAPTER_REGISTRY_DAC_TYPE)
        && write_wstr_field(out + 1560, REGISTRY_STRING_WCHARS, ADAPTER_REGISTRY_CHIP_TYPE);
    if !ok {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    (STATUS_SUCCESS, ADAPTERREGISTRYINFO_SIZE as u64)
}

/// QUERYADAPTERINFO (32 bytes: hAdapter @0, Type @8, pPrivateDriverData
/// @16, PrivateDriverDataSize @24). UMDRIVERNAME and ADAPTERREGISTRYINFO
/// are answered here, by the driver, from the registration record —
/// that is dxgkrnl's job, not the miniport's (the data is the registry
/// info cached at driver installation). Other types go to the miniport's
/// QueryAdapterInfo via a DXGKARG_QUERYADAPTERINFO (40 bytes). The
/// miniport itself owns the two-pass QUERYSEGMENT protocol (the caller
/// provides the DXGK_QUERYSEGMENTOUT struct).
///
/// KMT vs DXGK numbering: a real client asks for segment sizes with
/// KMT GETSEGMENTSIZE (3); the miniport speaks DXGK QUERYSEGMENT (2),
/// so 3 is translated to 2. Type 2 stays a straight passthrough: our
/// own tests and the miniport use DXGK numbering (2 = segment), and
/// the KMT meaning of 2 (UMOPENGLINFO) has no ICD behind it — a real
/// UMOPENGLINFO query would currently read as a segment query, a
/// known limitation, flagged here.
fn d3dkmt_queryadapterinfo(buf: u64) -> (u64, u64) {
    let h_adapter = g_rd_u32(buf);
    if h_adapter != ADAPTER_HANDLE {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    if !own_adapter_registered() {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    let ty = g_rd_u32(buf + 8);
    let out = g_rd_u64(buf + 16);
    let out_size = g_rd_u32(buf + 24);
    if out == 0 || out_size == 0 {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    match ty {
        KMTQAITYPE_UMDRIVERNAME => return d3dkmt_qai_umdrivername(out, out_size),
        KMTQAITYPE_ADAPTERREGISTRYINFO => return d3dkmt_qai_adapterregistryinfo(out, out_size),
        _ => {}
    }
    let ctx = OWN.lock().unwrap().miniport_ctx;
    if ctx == 0 {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    let dxgk_ty = if ty == KMTQAITYPE_GETSEGMENTSIZE {
        QAI_QUERYSEGMENT
    } else {
        ty
    };
    let q = guest_alloc(40);
    g_zero(q, 40);
    g_wr_u32(q + QAI_TYPE, dxgk_ty);
    g_wr_u64(q + QAI_OUTPUT, out);
    g_wr_u32(q + QAI_OUTPUT_SIZE, out_size);
    let rc = unsafe {
        call_win64_6(mp_query_adapter_info as *const () as u64, ctx, q, 0, 0, 0, 0)
    };
    if rc == 0 {
        (STATUS_SUCCESS, out_size as u64)
    } else {
        (rc, 0)
    }
}

/// CREATEDEVICE (64 bytes: hAdapter @0, hDevice @12 out). Calls the
/// miniport CreateDevice and hands out our own device handle.
fn d3dkmt_createdevice(buf: u64) -> (u64, u64) {
    let h_adapter = g_rd_u32(buf);
    if h_adapter != ADAPTER_HANDLE {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    if !own_adapter_registered() {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    let ctx = OWN.lock().unwrap().miniport_ctx;
    if ctx == 0 {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    let arg = guest_alloc(64);
    g_zero(arg, 64);
    let rc = unsafe {
        call_win64_6(mp_create_device as *const () as u64, ctx, arg, 0, 0, 0, 0)
    };
    if rc != 0 {
        return (rc, 0);
    }
    let h_device = {
        let mut s = OWN.lock().unwrap();
        let h = s.next_handle;
        s.next_handle += 1;
        s.devices.insert(h, OwnDevice { miniport_ctx: ctx });
        h
    };
    g_wr_u32(buf + 12, h_device);
    (STATUS_SUCCESS, 64)
}

/// DESTROYDEVICE: hDevice @0. Drops our handle (the miniport's
/// DestroyDevice is a success stub).
fn d3dkmt_destroydevice(buf: u64) -> (u64, u64) {
    let h_device = g_rd_u32(buf);
    OWN.lock().unwrap().devices.remove(&h_device);
    (STATUS_SUCCESS, 0)
}

/// CREATECONTEXT (96 bytes: hDevice @0, hContext @32 out,
/// pCommandBuffer @40 out, CommandBufferSize @48 out). Calls the
/// miniport CreateContext, allocates the DMA buffer it sizes, and hands
/// out our own context handle.
fn d3dkmt_createcontext(buf: u64) -> (u64, u64) {
    let h_device = g_rd_u32(buf);
    let ctx = match OWN.lock().unwrap().devices.get(&h_device) {
        Some(d) => d.miniport_ctx,
        None => return (STATUS_INVALID_PARAMETER, 0),
    };
    let arg = guest_alloc(64);
    g_zero(arg, 64);
    let rc = unsafe {
        call_win64_6(mp_create_context as *const () as u64, ctx, arg, 0, 0, 0, 0)
    };
    if rc != 0 {
        return (rc, 0);
    }
    let dma_size = g_rd_u32(arg + CREATECTX_CONTEXT_INFO);
    let dma_buf = if dma_size > 0 {
        guest_alloc(dma_size as usize)
    } else {
        0
    };
    let h_context = {
        let mut s = OWN.lock().unwrap();
        let h = s.next_handle;
        s.next_handle += 1;
        s.contexts.insert(
            h,
            OwnContext {
                miniport_ctx: ctx,
                dma_buffer: dma_buf,
                dma_size,
            },
        );
        h
    };
    g_wr_u32(buf + 32, h_context);
    g_wr_u64(buf + 40, dma_buf);
    g_wr_u32(buf + 48, dma_size);
    (STATUS_SUCCESS, 96)
}

/// DESTROYCONTEXT: hContext @0. Drops our handle.
fn d3dkmt_destroycontext(buf: u64) -> (u64, u64) {
    let h_context = g_rd_u32(buf);
    OWN.lock().unwrap().contexts.remove(&h_context);
    (STATUS_SUCCESS, 0)
}

/// CREATEALLOCATION (72 bytes: hDevice @0, pStandardAllocation @32,
/// NumAllocations @44, pAllocationInfo @48). Builds the miniport arg
/// (NumAllocations @12, pAllocationInfo @16) and calls the miniport
/// CreateAllocation, which fills hAllocation in each info struct.
fn d3dkmt_createallocation(buf: u64) -> (u64, u64) {
    let h_device = g_rd_u32(buf);
    let ctx = match OWN.lock().unwrap().devices.get(&h_device) {
        Some(d) => d.miniport_ctx,
        None => return (STATUS_INVALID_PARAMETER, 0),
    };
    let num = g_rd_u32(buf + 44);
    let info = g_rd_u64(buf + 48);
    if info == 0 || num == 0 || num > 64 {
        return (STATUS_INVALID_PARAMETER, 0);
    }
    let arg = guest_alloc(24);
    g_zero(arg, 24);
    g_wr_u32(arg + CREATEALLOC_NUM, num);
    g_wr_u64(arg + CREATEALLOC_INFO, info);
    let rc = unsafe {
        call_win64_6(mp_create_allocation as *const () as u64, ctx, arg, 0, 0, 0, 0)
    };
    if rc != 0 {
        return (rc, 0);
    }
    (STATUS_SUCCESS, 72)
}

/// RENDER (384 bytes: hContext @0, CommandLength @8). Calls the
/// miniport Render, then SubmitCommand with our next fence id.
fn d3dkmt_render(buf: u64) -> (u64, u64) {
    let h_context = g_rd_u32(buf);
    let ctx = match OWN.lock().unwrap().contexts.get(&h_context) {
        Some(c) => c.miniport_ctx,
        None => return (STATUS_INVALID_PARAMETER, 0),
    };
    let rc = unsafe {
        call_win64_6(mp_render as *const () as u64, ctx, buf, 0, 0, 0, 0)
    };
    if rc != 0 {
        return (rc, 0);
    }
    let fence = {
        let mut s = OWN.lock().unwrap();
        let f = s.next_fence;
        s.next_fence += 1;
        f
    };
    let sarg = guest_alloc(64);
    g_zero(sarg, 64);
    g_wr_u32(sarg + SUBMIT_FENCE_ID, fence);
    let rc2 = unsafe {
        call_win64_6(mp_submit_command as *const () as u64, ctx, sarg, 0, 0, 0, 0)
    };
    if rc2 != 0 {
        return (rc2, 0);
    }
    // Route the render through the .elf bouncer when it is booted:
    // the elf hands the packet to the Linux graphics backend (Vulkan
    // or software) and drives the fence loop. When the elf is not
    // booted this is a no-op and the miniport state is the record.
    if crate::elf_adapter::elf_ready() {
        let cmd_len = g_rd_u32(buf + 8);
        let st = crate::elf_adapter::elf_render(cmd_len, fence as u64);
        if st != 0 {
            return (st, 0);
        }
    }
    (STATUS_SUCCESS, 384)
}

/// PRESENT (448 bytes: hContext @0, hWindow @8, hSource @20, Color @28).
/// Builds the miniport arg (Color @56) and calls the miniport Present.
/// When hWindow is non-zero, the present also paints that HWND's
/// Wayland surface with the presented color (the real present path);
/// 0 means headless (miniport state only, as before).
fn d3dkmt_present(buf: u64) -> (u64, u64) {
    let h_context = g_rd_u32(buf);
    let ctx = match OWN.lock().unwrap().contexts.get(&h_context) {
        Some(c) => c.miniport_ctx,
        None => return (STATUS_INVALID_PARAMETER, 0),
    };
    let color = g_rd_u32(buf + 28);
    let hwnd = g_rd_u64(buf + PRESENT_HWND);
    let arg = guest_alloc(64);
    g_zero(arg, 64);
    g_wr_u32(arg + PRESENT_COLOR, color);
    let rc = unsafe {
        call_win64_6(mp_present as *const () as u64, ctx, arg, 0, 0, 0, 0)
    };
    if rc != 0 {
        return (rc, 0);
    }
    // Route the present through the .elf bouncer when it is booted:
    // the elf hands the frame to the Linux backend and its Wayland
    // sink paints the surface (and records the exact pixels that
    // landed). When the elf is not booted, keep the direct paint.
    if crate::elf_adapter::elf_ready() {
        let st = crate::elf_adapter::elf_present(color, hwnd);
        return (st, 448);
    }
    if hwnd != 0 {
        let rgb = (
            ((color >> 16) & 0xFF) as u8,
            ((color >> 8) & 0xFF) as u8,
            (color & 0xFF) as u8,
        );
        if let Err(e) = crate::wayland::fill_surface(hwnd, rgb) {
            eprintln!("[own-wddm] present: fill_surface(hwnd={:#x}) failed: {}", hwnd, e);
        }
    }
    (STATUS_SUCCESS, 448)
}
