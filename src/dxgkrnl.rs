//! Host for the genuine `dxgkrnl.sys` against a stub WDDM miniport.
//!
//! DXVK does the rendering (D3D -> DXVK -> Vulkan -> host driver), so
//! dxgkrnl never touches the GPU. This module hosts the genuine
//! dxgkrnl.sys (19045, from the read-only winroot) and answers it with a
//! stub WDDM miniport: one adapter, 3 GiB VRAM (matching the host GTX
//! 1060 3GB), the standard D3D format list, and a fence/present path that
//! lands on the Wayland hookup.
//!
//! How it works:
//! - dxgkrnl.sys is loaded by the Barrer PE loader. All 547 of its
//!   imports resolve to the ntshim table (`src/ntshim_gen.rs`) — no
//!   ntoskrnl.dll is loaded; the shim IS ntoskrnl for this driver.
//! - The genuine DriverEntry creates `\Device\DxgKrnl` via the shim's
//!   IoCreateDevice and installs its dispatch into the guest
//!   DRIVER_OBJECT.
//! - The stub miniport runs the displib flow: IoGetDeviceObjectPointer
//!   (`\Device\DxgKrnl`) -> IoBuildDeviceIoControlRequest
//!   (IOCTL_DXGKRNL_GET_FULL_INIT_ENTRY = 0x230047) -> IoCallDriver,
//!   which bridges (via `shim_IofCallDriver`) into the genuine
//!   dxgkrnl dispatch and returns the DxgkInitializeEx address. The
//!   miniport calls it with a DRIVER_INITIALIZATION_DATA (WDDM 2.1,
//!   0x6003, 0x370 bytes) whose DxgkDdi* slots point at Rust callbacks
//!   in this file.
//! - PnP is driven by the test: AddDevice (the genuine dxgkrnl
//!   AddDevice installed by DxgkInitializeEx) then IRP_MN_START_DEVICE
//!   through the guest dispatch bridge. The miniport's DxgkDdiStartDevice
//!   reports 1 video present source and 1 child.
//! - Enumeration and present go through the real D3DKMT IOCTL surface on
//!   `\Device\DxgKrnl` (NtDeviceIoControlFile via the dispatcher):
//!   ENUMADAPTERS, QUERYADAPTERINFO, CREATEDEVICE, CREATECONTEXT,
//!   CREATEALLOCATION, RENDER, PRESENT. The miniport's DxgkDdiPresent
//!   repaints the Wayland surface with the present color; the fence is
//!   published by the miniport DPC after the test triggers the simulated
//!   interrupt.

use std::sync::Mutex;

use crate::dllmain::call_win64_6;
use crate::dpc::Fence;
use crate::ntshim::{
    g_rd_u32, g_rd_u64, g_wr_u32, g_wr_u64, g_zero, guest_alloc, guest_unicode_string,
};
use crate::ob::{manager, Object, ObjectData};
use crate::pe::{load_pe_full, LoadedSet};

/// The genuine driver, by name in System32\drivers.
pub const DXGKRNL_SYS: &str = "dxgkrnl.sys";

/// VRAM reported for the stub adapter: 3 GiB, matching the host GTX 1060.
pub const ADAPTER_VRAM_BYTES: u64 = 0xC000_0000;
/// Aperture segment (system-memory backed) size.
pub const ADAPTER_APERTURE_BYTES: u64 = 0x4000_0000;

/// D3D formats the stub adapter reports (DXGI_FORMAT values).
pub const ADAPTER_FORMATS: &[u32] = &[
    28, // DXGI_FORMAT_R8G8B8A8_UNORM
    87, // DXGI_FORMAT_B8G8R8A8_UNORM
    24, // DXGI_FORMAT_R10G10B10A2_UNORM
    10, // DXGI_FORMAT_R16G16B16A16_FLOAT
    2,  // DXGI_FORMAT_R32G32B32A32_FLOAT
    45, // DXGI_FORMAT_D24_UNORM_S8_UINT
    40, // DXGI_FORMAT_D32_FLOAT
    61, // DXGI_FORMAT_R8_UNORM
];

/// WDDM interface version the stub miniport declares (WDDM 2.1).
pub const INIT_VERSION: u32 = 0x6003;
/// sizeof(DRIVER_INITIALIZATION_DATA) at WDDM 2.1.
pub const INIT_DATA_SIZE: usize = 0x370;

/// displib IOCTLs on \Device\DxgKrnl (CTL_CODE(0x23, func, METHOD_NEITHER, FILE_ANY_ACCESS)).
pub const IOCTL_DXGKRNL_GET_FULL_INIT_ENTRY: u32 = 0x230047;
pub const IOCTL_DXGKRNL_GET_LEGACY_FULL_INIT_ENTRY: u32 = 0x23003F;
pub const IOCTL_DXGKRNL_GET_DOD_INIT_ENTRY: u32 = 0x230043;

/// D3DKMT IOCTLs on \Device\DxgKrnl (CTL_CODE(0x23, func, METHOD_BUFFERED, FILE_ANY_ACCESS)).
pub const IOCTL_D3DKMT_ENUMADAPTERS: u32 = 0x230400;
pub const IOCTL_D3DKMT_QUERYADAPTERINFO: u32 = 0x230410;
pub const IOCTL_D3DKMT_CREATEDEVICE: u32 = 0x230480;
pub const IOCTL_D3DKMT_CREATECONTEXT: u32 = 0x230488;
pub const IOCTL_D3DKMT_CREATEALLOCATION: u32 = 0x2304C0;
pub const IOCTL_D3DKMT_RENDER: u32 = 0x230500;
pub const IOCTL_D3DKMT_PRESENT: u32 = 0x230504;

/// NTSTATUS values used by the miniport.
pub const STATUS_SUCCESS: u64 = 0;
pub const STATUS_NOT_SUPPORTED: u64 = 0xC000_00BB;
pub const STATUS_INVALID_PARAMETER: u64 = 0xC000_000D;

/// DRIVER_OBJECT layout (x64, wdm.h). Size 0x150.
pub const DO_DEVICE_OBJECT: u64 = 8;
pub const DO_DRIVER_START: u64 = 24;
pub const DO_DRIVER_SIZE: u64 = 32;
pub const DO_DRIVER_EXTENSION: u64 = 48;
pub const DO_DRIVER_NAME: u64 = 56;
pub const DO_DRIVER_INIT: u64 = 88;
pub const DO_DRIVER_UNLOAD: u64 = 104;
pub const DO_MAJOR_FUNCTION: u64 = 112;
pub const DRIVER_OBJECT_SIZE: usize = 0x150;

/// DRIVER_INITIALIZATION_DATA offsets (x64, WDDM 2.1). Version ULONG @0,
/// then one PVOID per callback, 8-byte aligned.
pub const ID_ADD_DEVICE: u64 = 8;
pub const ID_START_DEVICE: u64 = 16;
pub const ID_STOP_DEVICE: u64 = 24;
pub const ID_REMOVE_DEVICE: u64 = 32;
pub const ID_DISPATCH_IO_REQUEST: u64 = 40;
pub const ID_INTERRUPT_ROUTINE: u64 = 48;
pub const ID_DPC_ROUTINE: u64 = 56;
pub const ID_QUERY_CHILD_RELATIONS: u64 = 64;
pub const ID_QUERY_CHILD_STATUS: u64 = 72;
pub const ID_QUERY_DEVICE_DESCRIPTOR: u64 = 80;
pub const ID_SET_POWER_STATE: u64 = 88;
pub const ID_NOTIFY_ACPI_EVENT: u64 = 96;
pub const ID_RESET_DEVICE: u64 = 104;
pub const ID_UNLOAD: u64 = 112;
pub const ID_QUERY_INTERFACE: u64 = 120;
pub const ID_CONTROL_ETW_LOGGING: u64 = 128;
pub const ID_QUERY_ADAPTER_INFO: u64 = 136;
pub const ID_CREATE_DEVICE: u64 = 144;
pub const ID_CREATE_ALLOCATION: u64 = 152;
pub const ID_DESTROY_ALLOCATION: u64 = 160;
pub const ID_DESCRIBE_ALLOCATION: u64 = 168;
pub const ID_GET_STDALLOC_DRIVER_DATA: u64 = 176;
pub const ID_ACQUIRE_SWIZZLING_RANGE: u64 = 184;
pub const ID_RELEASE_SWIZZLING_RANGE: u64 = 192;
pub const ID_PATCH: u64 = 200;
pub const ID_SUBMIT_COMMAND: u64 = 208;
pub const ID_PREEMPT_COMMAND: u64 = 216;
pub const ID_BUILD_PAGING_BUFFER: u64 = 224;
pub const ID_SET_PALETTE: u64 = 232;
pub const ID_SET_POINTER_POSITION: u64 = 240;
pub const ID_SET_POINTER_SHAPE: u64 = 248;
pub const ID_RESET_FROM_TIMEOUT: u64 = 256;
pub const ID_RESTART_FROM_TIMEOUT: u64 = 264;
pub const ID_ESCAPE: u64 = 272;
pub const ID_COLLECT_DBG_INFO: u64 = 280;
pub const ID_QUERY_CURRENT_FENCE: u64 = 288;
pub const ID_IS_SUPPORTED_VIDPN: u64 = 296;
pub const ID_RECOMMEND_FUNCTIONAL_VIDPN: u64 = 304;
pub const ID_ENUM_VIDPN_COFUNC_MODALITY: u64 = 312;
pub const ID_SET_VIDPN_SOURCE_ADDRESS: u64 = 320;
pub const ID_SET_VIDPN_SOURCE_VISIBILITY: u64 = 328;
pub const ID_COMMIT_VIDPN: u64 = 336;
pub const ID_UPDATE_ACTIVE_VIDPN_PRESENT_PATH: u64 = 344;
pub const ID_RECOMMEND_MONITOR_MODES: u64 = 352;
pub const ID_RECOMMEND_VIDPN_TOPOLOGY: u64 = 360;
pub const ID_GET_SCAN_LINE: u64 = 368;
pub const ID_STOP_CAPTURE: u64 = 376;
pub const ID_CONTROL_INTERRUPT: u64 = 384;
pub const ID_CREATE_OVERLAY: u64 = 392;
pub const ID_DESTROY_DEVICE: u64 = 400;
pub const ID_OPEN_ALLOCATION: u64 = 408;
pub const ID_CLOSE_ALLOCATION: u64 = 416;
pub const ID_RENDER: u64 = 424;
pub const ID_PRESENT: u64 = 432;
pub const ID_UPDATE_OVERLAY: u64 = 440;
pub const ID_FLIP_OVERLAY: u64 = 448;
pub const ID_DESTROY_OVERLAY: u64 = 456;
pub const ID_CREATE_CONTEXT: u64 = 464;
pub const ID_DESTROY_CONTEXT: u64 = 472;
pub const ID_LINK_DEVICE: u64 = 480;
pub const ID_SET_DISPLAY_PRIVATE_DRIVER_FORMAT: u64 = 488;
pub const ID_RENDER_KM: u64 = 544;
pub const ID_QUERY_VIDPN_HW_CAPABILITY: u64 = 560;

/// DXGKARG_QUERYADAPTERINFO layout (pre-WDDM 2.2, 40 bytes).
pub const QAI_TYPE: u64 = 0;
pub const QAI_INPUT: u64 = 8;
pub const QAI_INPUT_SIZE: u64 = 16;
pub const QAI_OUTPUT: u64 = 24;
pub const QAI_OUTPUT_SIZE: u64 = 32;

/// DXGKQAITYPE values the miniport answers.
pub const QAI_UMDRIVERPRIVATE: u32 = 0;
pub const QAI_DRIVERCAPS: u32 = 1;
pub const QAI_QUERYSEGMENT: u32 = 2;
pub const QAI_NUMPOWERCOMPONENTS: u32 = 6;

/// DXGK_QUERYSEGMENTOUT layout (32 bytes).
pub const QSO_NB_SEGMENT: u64 = 0;
pub const QSO_SEGMENT_DESCRIPTOR: u64 = 8;
pub const QSO_PAGING_BUFFER_SEGMENT_ID: u64 = 16;
pub const QSO_PAGING_BUFFER_SIZE: u64 = 20;
pub const QSO_PAGING_BUFFER_PRIVATE_DATA_SIZE: u64 = 24;

/// DXGK_SEGMENTDESCRIPTOR layout (56 bytes).
pub const SEG_BASE_ADDRESS: u64 = 0;
pub const SEG_CPU_TRANSLATED_ADDRESS: u64 = 8;
pub const SEG_SIZE: u64 = 16;
pub const SEG_NB_OF_BANKS: u64 = 24;
pub const SEG_BANK_RANGE_TABLE: u64 = 32;
pub const SEG_COMMIT_LIMIT: u64 = 40;
pub const SEG_FLAGS: u64 = 48;

/// DXGK_DRIVERCAPS: sizeof 0x250 at WDDM 2.1.
pub const DRIVERCAPS_SIZE: usize = 0x250;

/// Miniport private blob returned for DXGKQAITYPE_UMDRIVERPRIVATE:
/// { u32 count; u32 formats[count]; } — the D3D format list.
pub const UMD_PRIVATE_SIZE: usize = 4 + 8 * 4;

/// DXGKARG_SUBMITCOMMAND: SubmissionFenceId @60.
pub const SUBMIT_FENCE_ID: u64 = 60;
/// DXGKARG_PRESENT: Color (ARGB) @56.
pub const PRESENT_COLOR: u64 = 56;
/// DXGKARG_QUERYCURRENTFENCE: CurrentFence (out) @0.
pub const QCF_CURRENT_FENCE: u64 = 0;
/// DXGKARG_CREATECONTEXT: ContextInfo @40; DXGK_CONTEXTINFO DmaBufferSize @0.
pub const CREATECTX_CONTEXT_INFO: u64 = 40;
/// DXGKARG_CREATEALLOCATION: pAllocationInfo @16, NumAllocations @12.
pub const CREATEALLOC_NUM: u64 = 12;
pub const CREATEALLOC_INFO: u64 = 16;
/// DXGK_ALLOCATIONINFO: hAllocation @0 (out).
pub const ALLOCINFO_HANDLE: u64 = 0;

/// The miniport's device context (guest memory, 64 bytes).
pub const MCTX_FDO: u64 = 0;
pub const MCTX_DXGK_INTERFACE: u64 = 8;
pub const MCTX_NUM_SOURCES: u64 = 16;
pub const MCTX_NUM_CHILDREN: u64 = 20;
pub const MCTX_STARTED: u64 = 24;
pub const MCTX_FENCE_VALUE: u64 = 32;
pub const MCTX_PRESENT_COUNT: u64 = 40;
pub const MCTX_LAST_COLOR: u64 = 48;
pub const MCTX_SIZE: usize = 64;

/// Rust-side miniport state, mirrored from the guest context.
#[derive(Default)]
pub struct MiniportState {
    pub miniport_ctx: u64,
    pub miniport_driver_object: u64,
    pub init_data: u64,
    pub dxgk_initialize_ex: u64,
    pub adapter_fdo: u64,
    pub started: bool,
    pub num_sources: u32,
    pub num_children: u32,
    pub present_count: u64,
    pub last_present_color: u32,
    pub submit_count: u64,
    pub submitted_fence: u64,
    pub interrupt_count: u64,
    pub dpc_count: u64,
    pub hwnd: u64,
}

static MINIPORT: Mutex<MiniportState> = Mutex::new(MiniportState {
    miniport_ctx: 0,
    miniport_driver_object: 0,
    init_data: 0,
    dxgk_initialize_ex: 0,
    adapter_fdo: 0,
    started: false,
    num_sources: 0,
    num_children: 0,
    present_count: 0,
    last_present_color: 0,
    submit_count: 0,
    submitted_fence: 0,
    interrupt_count: 0,
    dpc_count: 0,
    hwnd: 0,
});

/// Snapshot of the miniport state for the test.
pub fn miniport_state() -> MiniportState {
    let st = MINIPORT.lock().unwrap();
    MiniportState {
        miniport_ctx: st.miniport_ctx,
        miniport_driver_object: st.miniport_driver_object,
        init_data: st.init_data,
        dxgk_initialize_ex: st.dxgk_initialize_ex,
        adapter_fdo: st.adapter_fdo,
        started: st.started,
        num_sources: st.num_sources,
        num_children: st.num_children,
        present_count: st.present_count,
        last_present_color: st.last_present_color,
        submit_count: st.submit_count,
        submitted_fence: st.submitted_fence,
        interrupt_count: st.interrupt_count,
        dpc_count: st.dpc_count,
        hwnd: st.hwnd,
    }
}

/// Set the miniport driver object (our own driver's guest DRIVER_OBJECT).
/// The miniport AddDevice reads the FDO from this driver's DeviceObject
/// head. Used by the own WDDM driver (own_wddm.rs); the genuine path
/// sets it in miniport_driver_entry instead.
pub fn set_miniport_driver_object(drv: u64) {
    MINIPORT.lock().unwrap().miniport_driver_object = drv;
}

/// The fence the miniport publishes on DPC completion. A process-global
/// singleton (Fence is not Clone, and the DPC and the test must share the
/// same rendezvous).
static FENCE: std::sync::OnceLock<Fence> = std::sync::OnceLock::new();

/// The shared fence.
pub fn fence() -> &'static Fence {
    FENCE.get_or_init(Fence::new)
}

/// Wait for the miniport fence to reach `value` (ms timeout). Returns the
/// fence value observed, or None on timeout.
pub fn wait_fence(value: u64, timeout_ms: u64) -> Option<u64> {
    use std::time::Duration;
    match fence().wait_for(value, Some(Duration::from_millis(timeout_ms))) {
        Ok(v) => Some(v),
        Err(_) => None,
    }
}

/// Current fence value.
pub fn fence_current() -> u64 {
    fence().current()
}

/// Attach an HWND whose Wayland surface the miniport's Present repaints.
pub fn set_present_hwnd(hwnd: u64) {
    MINIPORT.lock().unwrap().hwnd = hwnd;
}

/// Load the genuine dxgkrnl.sys from System32\drivers via the PE loader.
/// All 547 imports resolve to the ntshim table; no ntoskrnl is loaded.
pub fn load_dxgkrnl(system32: &str) -> Result<LoadedSet, String> {
    let path = format!("{}/drivers/{}", system32.trim_end_matches('/'), DXGKRNL_SYS);
    load_pe_full(&path, system32)
}

/// Fabricate a guest DRIVER_OBJECT. `name` is the NT driver name
/// (e.g. `\Driver\dxgkrnl`). `driver_init` is the DriverEntry address
/// (0 if the driver entry is invoked directly by the test).
pub fn fabricate_driver_object(name: &str, driver_init: u64) -> u64 {
    let drv = guest_alloc(DRIVER_OBJECT_SIZE);
    g_zero(drv, DRIVER_OBJECT_SIZE);
    // Type = IO_TYPE_DRIVER (4), Size = 0x150.
    crate::ntshim::g_wr_u16(drv, 4);
    crate::ntshim::g_wr_u16(drv + 2, DRIVER_OBJECT_SIZE as u16);
    let name_us = guest_unicode_string(name);
    // DriverName is an inline UNICODE_STRING (16 bytes) — copy it in.
    let buf = crate::ntshim::g_rd_bytes(name_us, 16);
    crate::ntshim::g_wr_bytes(drv + DO_DRIVER_NAME, &buf);
    g_wr_u64(drv + DO_DRIVER_INIT, driver_init);
    // DRIVER_EXTENSION (0x28 bytes): DriverObject @0, AddDevice @8,
    // Count @0x10, ServiceKeyName (inline UNICODE_STRING) @0x18.
    // dxgkrnl reads DriverExtension->ServiceKeyName during DriverEntry
    // (fault at dxgkrnl+0x1c02c69db: it copies the name with r8 =
    // DriverExtension+0x18; a NULL extension made r8=0x18, si_addr=0x18).
    // DxgkInitializeEx also installs AddDevice at ext+8 (pnp_add_device).
    let ext = guest_alloc(0x28);
    g_zero(ext, 0x28);
    g_wr_u64(ext, drv);
    let service = name.strip_prefix("\\Driver\\").unwrap_or(name);
    let svc_us = guest_unicode_string(service);
    let svc_buf = crate::ntshim::g_rd_bytes(svc_us, 16);
    crate::ntshim::g_wr_bytes(ext + 0x18, &svc_buf);
    g_wr_u64(drv + DO_DRIVER_EXTENSION, ext);
    drv
}

/// Fabricate a guest UNICODE_STRING for a registry path and return its
/// address (the guest_unicode_string helper already builds one).
pub fn fabricate_registry_path(path: &str) -> u64 {
    guest_unicode_string(path)
}

/// Call a driver entry point (DriverEntry) with (DriverObject, RegistryPath).
pub fn call_driver_entry(entry: u64, driver_object: u64, registry_path: u64) -> u64 {
    unsafe { call_win64_6(entry, driver_object, registry_path, 0, 0, 0, 0) }
}

/// The \Device\DxgKrnl object, looked up in the object manager.
pub fn dxgkrnl_device_object() -> Option<std::sync::Arc<Object>> {
    let mut mgr = manager().lock().unwrap();
    mgr.open_by_name("\\Device\\DxgKrnl").ok().map(|(_, o)| o)
}

/// The guest DEVICE_OBJECT address for \Device\DxgKrnl, if registered.
pub fn dxgkrnl_guest_device() -> u64 {
    if let Some(obj) = dxgkrnl_device_object() {
        let data = obj.data.lock().unwrap();
        if let ObjectData::Device { state } = &*data {
            return state.guest_device_object;
        }
    }
    0
}

/// The guest DRIVER_OBJECT address for the dxgkrnl driver, if registered.
pub fn dxgkrnl_guest_driver() -> u64 {
    if let Some(obj) = dxgkrnl_device_object() {
        let data = obj.data.lock().unwrap();
        if let ObjectData::Device { state } = &*data {
            return state.guest_driver_object;
        }
    }
    0
}

// ---------------------------------------------------------------------------
// Stub WDDM miniport callbacks.
//
// The genuine dxgkrnl calls these through the DRIVER_INITIALIZATION_DATA
// table. Hand-written where the gate observes the value (AddDevice,
// StartDevice, QueryAdapterInfo, CreateDevice/Context/Allocation, Render,
// SubmitCommand, Present, QueryCurrentFence, QueryChildRelations/Status,
// Interrupt/DPC); everything else is a status stub. All take up to 5
// u64 args and return an NTSTATUS (or BOOLEAN for the ISR); a 5-arg stub
// is safe for any caller passing <= 5 args (extra stack slots are just
// read, never dereferenced).

/// Generic 5-arg stub returning a fixed status.
macro_rules! mp_stub {
    ($name:ident, $status:expr) => {
        #[allow(non_snake_case)]
        pub extern "win64" fn $name(
            _a1: u64,
            _a2: u64,
            _a3: u64,
            _a4: u64,
            _a5: u64,
        ) -> u64 {
            $status
        }
    };
}

mp_stub!(mp_stop_device, STATUS_SUCCESS);
mp_stub!(mp_remove_device, STATUS_SUCCESS);
mp_stub!(mp_dispatch_io_request, STATUS_SUCCESS);
mp_stub!(mp_query_device_descriptor, STATUS_NOT_SUPPORTED);
mp_stub!(mp_set_power_state, STATUS_SUCCESS);
mp_stub!(mp_notify_acpi_event, STATUS_SUCCESS);
mp_stub!(mp_reset_device, STATUS_SUCCESS);
mp_stub!(mp_unload, STATUS_SUCCESS);
mp_stub!(mp_query_interface, STATUS_NOT_SUPPORTED);
mp_stub!(mp_control_etw_logging, STATUS_SUCCESS);
mp_stub!(mp_destroy_allocation, STATUS_SUCCESS);
mp_stub!(mp_describe_allocation, STATUS_SUCCESS);
mp_stub!(mp_get_stdalloc_driver_data, STATUS_SUCCESS);
mp_stub!(mp_acquire_swizzling_range, STATUS_SUCCESS);
mp_stub!(mp_release_swizzling_range, STATUS_SUCCESS);
mp_stub!(mp_patch, STATUS_SUCCESS);
mp_stub!(mp_preempt_command, STATUS_SUCCESS);
mp_stub!(mp_build_paging_buffer, STATUS_SUCCESS);
mp_stub!(mp_set_palette, STATUS_SUCCESS);
mp_stub!(mp_set_pointer_position, STATUS_SUCCESS);
mp_stub!(mp_set_pointer_shape, STATUS_SUCCESS);
mp_stub!(mp_reset_from_timeout, STATUS_SUCCESS);
mp_stub!(mp_restart_from_timeout, STATUS_SUCCESS);
mp_stub!(mp_escape, STATUS_NOT_SUPPORTED);
mp_stub!(mp_collect_dbg_info, STATUS_NOT_SUPPORTED);
mp_stub!(mp_recommend_functional_vidpn, STATUS_SUCCESS);
mp_stub!(mp_enum_vidpn_cofunc_modality, STATUS_SUCCESS);
mp_stub!(mp_set_vidpn_source_address, STATUS_SUCCESS);
mp_stub!(mp_set_vidpn_source_visibility, STATUS_SUCCESS);
mp_stub!(mp_commit_vidpn, STATUS_SUCCESS);
mp_stub!(mp_update_active_vidpn_present_path, STATUS_SUCCESS);
mp_stub!(mp_recommend_monitor_modes, STATUS_SUCCESS);
mp_stub!(mp_recommend_vidpn_topology, STATUS_SUCCESS);
mp_stub!(mp_stop_capture, STATUS_SUCCESS);
mp_stub!(mp_control_interrupt, STATUS_SUCCESS);
mp_stub!(mp_create_overlay, STATUS_SUCCESS);
mp_stub!(mp_destroy_device, STATUS_SUCCESS);
mp_stub!(mp_open_allocation, STATUS_SUCCESS);
mp_stub!(mp_close_allocation, STATUS_SUCCESS);
mp_stub!(mp_update_overlay, STATUS_SUCCESS);
mp_stub!(mp_flip_overlay, STATUS_SUCCESS);
mp_stub!(mp_destroy_overlay, STATUS_SUCCESS);
mp_stub!(mp_destroy_context, STATUS_SUCCESS);
mp_stub!(mp_link_device, STATUS_SUCCESS);
mp_stub!(mp_set_display_private_driver_format, STATUS_SUCCESS);
mp_stub!(mp_render_km, STATUS_SUCCESS);
mp_stub!(mp_query_vidpn_hw_capability, STATUS_SUCCESS);
mp_stub!(mp_set_power_component_fstate, STATUS_SUCCESS);
mp_stub!(mp_query_dependent_engine_group, STATUS_SUCCESS);
mp_stub!(mp_query_engine_status, STATUS_SUCCESS);
mp_stub!(mp_reset_engine, STATUS_SUCCESS);
mp_stub!(mp_stop_device_and_release_post_display_ownership, STATUS_SUCCESS);
mp_stub!(mp_system_display_enable, STATUS_SUCCESS);
mp_stub!(mp_system_display_write, STATUS_SUCCESS);
mp_stub!(mp_cancel_command, STATUS_SUCCESS);
mp_stub!(mp_get_child_container_id, STATUS_SUCCESS);
mp_stub!(mp_power_runtime_control_request, STATUS_SUCCESS);
mp_stub!(mp_set_vidpn_source_address_with_multiplane_overlay, STATUS_SUCCESS);
mp_stub!(mp_notify_surprise_removal, STATUS_SUCCESS);
mp_stub!(mp_get_node_metadata, STATUS_SUCCESS);
mp_stub!(mp_set_power_pstate, STATUS_SUCCESS);
mp_stub!(mp_control_interrupt2, STATUS_SUCCESS);
mp_stub!(mp_check_multiplane_overlay_support, STATUS_SUCCESS);
mp_stub!(mp_calibrate_gpu_clock, STATUS_SUCCESS);
mp_stub!(mp_format_history_buffer, STATUS_SUCCESS);
mp_stub!(mp_render_gdi, STATUS_SUCCESS);
mp_stub!(mp_submit_command_virtual, STATUS_SUCCESS);
mp_stub!(mp_set_root_page_table, STATUS_SUCCESS);
mp_stub!(mp_get_root_page_table_size, STATUS_SUCCESS);
mp_stub!(mp_map_cpu_host_aperture, STATUS_SUCCESS);
mp_stub!(mp_unmap_cpu_host_aperture, STATUS_SUCCESS);
mp_stub!(mp_check_multiplane_overlay_support2, STATUS_SUCCESS);
mp_stub!(mp_create_process, STATUS_SUCCESS);
mp_stub!(mp_destroy_process, STATUS_SUCCESS);
mp_stub!(mp_set_vidpn_source_address_with_multiplane_overlay2, STATUS_SUCCESS);
mp_stub!(mp_power_runtime_set_device_handle, STATUS_SUCCESS);
mp_stub!(mp_set_stable_power_state, STATUS_SUCCESS);
mp_stub!(mp_set_video_protected_region, STATUS_SUCCESS);
mp_stub!(mp_check_multiplane_overlay_support3, STATUS_SUCCESS);
mp_stub!(mp_set_vidpn_source_address_with_multiplane_overlay3, STATUS_SUCCESS);
mp_stub!(mp_post_multiplane_overlay_present, STATUS_SUCCESS);
mp_stub!(mp_validate_update_allocation_property, STATUS_SUCCESS);
mp_stub!(mp_control_mode_behavior, STATUS_SUCCESS);
mp_stub!(mp_update_monitor_link_info, STATUS_SUCCESS);

/// DxgkDdiAddDevice(PhysicalDeviceObject, &MiniportDeviceContext).
/// Allocates the miniport device context and records the FDO (the
/// miniport DriverObject's DeviceObject head is the FDO dxgkrnl just
/// created via IoCreateDevice).
#[allow(non_snake_case)]
pub extern "win64" fn mp_add_device(
    _pdo: u64,
    out_ctx: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if out_ctx == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let ctx = guest_alloc(MCTX_SIZE);
    g_zero(ctx, MCTX_SIZE);
    // The FDO is the head of the miniport driver's device list.
    let drv = MINIPORT.lock().unwrap().miniport_driver_object;
    let fdo = if drv != 0 {
        g_rd_u64(drv + DO_DEVICE_OBJECT)
    } else {
        0
    };
    g_wr_u64(ctx + MCTX_FDO, fdo);
    g_wr_u64(out_ctx, ctx);
    let mut st = MINIPORT.lock().unwrap();
    st.miniport_ctx = ctx;
    st.adapter_fdo = fdo;
    eprintln!("[dxgkrnl] miniport AddDevice: ctx={:#x} fdo={:#x} drv={:#x} drv_head={:#x}", ctx, fdo, drv, g_rd_u64(drv + DO_DEVICE_OBJECT));
    STATUS_SUCCESS
}

/// DxgkDdiStartDevice(MiniportDeviceContext, StartInfo, Interface,
/// &NumberOfVideoPresentSources, &NumberOfChildren).
#[allow(non_snake_case)]
pub extern "win64" fn mp_start_device(
    ctx: u64,
    _start_info: u64,
    interface: u64,
    num_sources: u64,
    num_children: u64,
    _a6: u64,
) -> u64 {
    if ctx == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    if num_sources != 0 {
        g_wr_u32(num_sources, 1);
    }
    if num_children != 0 {
        g_wr_u32(num_children, 1);
    }
    g_wr_u64(ctx + MCTX_DXGK_INTERFACE, interface);
    g_wr_u32(ctx + MCTX_NUM_SOURCES, 1);
    g_wr_u32(ctx + MCTX_NUM_CHILDREN, 1);
    g_wr_u32(ctx + MCTX_STARTED, 1);
    let mut st = MINIPORT.lock().unwrap();
    st.started = true;
    st.num_sources = 1;
    st.num_children = 1;
    eprintln!("[dxgkrnl] miniport StartDevice: 1 source, 1 child");
    STATUS_SUCCESS
}

/// DxgkDdiQueryAdapterInfo(MiniportDeviceContext, &DXGKARG_QUERYADAPTERINFO).
#[allow(non_snake_case)]
pub extern "win64" fn mp_query_adapter_info(
    _ctx: u64,
    query: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if query == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let ty = g_rd_u32(query + QAI_TYPE);
    let out = g_rd_u64(query + QAI_OUTPUT);
    let out_size = g_rd_u32(query + QAI_OUTPUT_SIZE) as usize;
    if out == 0 || out_size == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    match ty {
        QAI_UMDRIVERPRIVATE => {
            // Private blob: { u32 count; u32 formats[count]; }.
            let n = ADAPTER_FORMATS.len().min(8);
            let need = 4 + n * 4;
            if out_size < need {
                return STATUS_INVALID_PARAMETER;
            }
            g_wr_u32(out, n as u32);
            for (i, f) in ADAPTER_FORMATS.iter().take(n).enumerate() {
                g_wr_u32(out + 4 + (i as u64) * 4, *f);
            }
            eprintln!("[dxgkrnl] QueryAdapterInfo UMDRIVERPRIVATE: {} formats", n);
            STATUS_SUCCESS
        }
        QAI_DRIVERCAPS => {
            // DXGK_DRIVERCAPS, zeroed with a few sane fields.
            let n = out_size.min(DRIVERCAPS_SIZE);
            g_zero(out, n);
            // HighestAcceptableAddress @0 = all 1s (no addressing limit).
            g_wr_u64(out, u64::MAX);
            // MaxAllocationListSlotId @8.
            g_wr_u32(out + 8, 1024);
            // ApertureSegmentCommitLimit @16.
            g_wr_u64(out + 16, ADAPTER_APERTURE_BYTES);
            // MaxPointerWidth @24, MaxPointerHeight @28.
            g_wr_u32(out + 24, 256);
            g_wr_u32(out + 28, 256);
            // MaxOverlays @44.
            g_wr_u32(out + 44, 1);
            eprintln!("[dxgkrnl] QueryAdapterInfo DRIVERCAPS");
            STATUS_SUCCESS
        }
        QAI_QUERYSEGMENT => {
            // DXGK_QUERYSEGMENTOUT lives at QAI_OUTPUT: two-pass
            // protocol. First call has pSegmentDescriptor == NULL; the
            // miniport sets NbSegment. Second call provides the
            // descriptor array to fill.
            let desc_ptr = g_rd_u64(out + QSO_SEGMENT_DESCRIPTOR);
            // Segment 0 = local VRAM (3 GiB), segment 1 = aperture (1 GiB).
            let nb = 2u32;
            g_wr_u32(out + QSO_NB_SEGMENT, nb);
            g_wr_u32(out + QSO_PAGING_BUFFER_SEGMENT_ID, 0);
            g_wr_u32(out + QSO_PAGING_BUFFER_SIZE, 0x10000);
            g_wr_u32(out + QSO_PAGING_BUFFER_PRIVATE_DATA_SIZE, 0);
            if desc_ptr != 0 {
                // DXGK_SEGMENTDESCRIPTOR (56 bytes each).
                let base = 0xF000_0000u64; // fake BAR0 base
                // Segment 0: local memory.
                g_wr_u64(desc_ptr + SEG_BASE_ADDRESS, base);
                g_wr_u64(desc_ptr + SEG_CPU_TRANSLATED_ADDRESS, base);
                g_wr_u64(desc_ptr + SEG_SIZE, ADAPTER_VRAM_BYTES);
                g_wr_u32(desc_ptr + SEG_NB_OF_BANKS, 1);
                g_wr_u64(desc_ptr + SEG_BANK_RANGE_TABLE, 0);
                g_wr_u64(desc_ptr + SEG_COMMIT_LIMIT, ADAPTER_VRAM_BYTES);
                g_wr_u32(desc_ptr + SEG_FLAGS, 0);
                // Segment 1: aperture (system memory backed).
                let d1 = desc_ptr + 56;
                g_wr_u64(d1 + SEG_BASE_ADDRESS, 0);
                g_wr_u64(d1 + SEG_CPU_TRANSLATED_ADDRESS, 0);
                g_wr_u64(d1 + SEG_SIZE, ADAPTER_APERTURE_BYTES);
                g_wr_u32(d1 + SEG_NB_OF_BANKS, 1);
                g_wr_u64(d1 + SEG_BANK_RANGE_TABLE, 0);
                g_wr_u64(d1 + SEG_COMMIT_LIMIT, ADAPTER_APERTURE_BYTES);
                // Aperture flag = bit 0 of DXGK_SEGMENTFLAGS.
                g_wr_u32(d1 + SEG_FLAGS, 1);
            }
            eprintln!(
                "[dxgkrnl] QueryAdapterInfo QUERYSEGMENT: {} segments (VRAM {} MiB)",
                nb,
                ADAPTER_VRAM_BYTES / (1024 * 1024)
            );
            STATUS_SUCCESS
        }
        QAI_NUMPOWERCOMPONENTS => {
            g_wr_u32(out, 0);
            STATUS_SUCCESS
        }
        _ => {
            eprintln!("[dxgkrnl] QueryAdapterInfo type {} not supported", ty);
            STATUS_NOT_SUPPORTED
        }
    }
}

/// DxgkDdiIsSupportedVidPn(MiniportDeviceContext, &DXGKARG_ISSUPPORTEDVIDPN).
/// Writes IsVidPnSupported (BOOLEAN @8) = TRUE.
#[allow(non_snake_case)]
pub extern "win64" fn mp_is_supported_vidpn(
    _ctx: u64,
    arg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if arg != 0 {
        crate::ntshim::g_wr_u8(arg + 8, 1);
    }
    STATUS_SUCCESS
}

/// DxgkDdiQueryChildRelations(MiniportDeviceContext, pChildDescriptor,
/// ChildDescriptorSize). One video-output child (HDMI), then a zero
/// terminator. DXGK_CHILD_DESCRIPTOR is 28 bytes.
#[allow(non_snake_case)]
pub extern "win64" fn mp_query_child_relations(
    _ctx: u64,
    desc: u64,
    size: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if desc == 0 || size < 28 {
        return STATUS_INVALID_PARAMETER;
    }
    // Child 0: TypeVideoOutput, HDMI, always connected, UID 0.
    g_wr_u32(desc, 1); // ChildDeviceType = TypeVideoOutput
    g_wr_u32(desc + 4, 6); // InterfaceTechnology = HDMI
    g_wr_u32(desc + 8, 0); // MonitorOrientationAwareness
    crate::ntshim::g_wr_u8(desc + 12, 0); // SupportsSdtvModes
    g_wr_u32(desc + 16, 1); // HpdAwareness = AlwaysConnected
    g_wr_u32(desc + 20, 0); // AcpiUid
    g_wr_u32(desc + 24, 0); // ChildUid
    // Terminator.
    if size >= 56 {
        g_zero(desc + 28, 28);
    }
    STATUS_SUCCESS
}

/// DxgkDdiQueryChildStatus(MiniportDeviceContext, pChildStatus,
/// NonDestructiveOnly). DXGK_CHILD_STATUS: Type @0, ChildUid @4,
/// HotPlug.Connected @8 (for StatusConnection).
#[allow(non_snake_case)]
pub extern "win64" fn mp_query_child_status(
    _ctx: u64,
    status: u64,
    _nondestructive: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if status == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let ty = g_rd_u32(status);
    match ty {
        1 => {
            // StatusConnection: report connected.
            crate::ntshim::g_wr_u8(status + 8, 1);
        }
        2 => {
            // StatusRotation: angle 0.
            crate::ntshim::g_wr_u8(status + 8, 0);
        }
        _ => {}
    }
    STATUS_SUCCESS
}

/// DxgkDdiCreateDevice(MiniportDeviceContext, &DXGKARG_CREATEDEVICE).
#[allow(non_snake_case)]
pub extern "win64" fn mp_create_device(
    _ctx: u64,
    _arg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    eprintln!("[dxgkrnl] miniport CreateDevice");
    STATUS_SUCCESS
}

/// DxgkDdiCreateContext(MiniportDeviceContext, &DXGKARG_CREATECONTEXT).
/// Writes the DMA buffer geometry into ContextInfo (@40) and overwrites
/// hContext (@0) with a miniport context handle (the miniport ctx).
#[allow(non_snake_case)]
pub extern "win64" fn mp_create_context(
    ctx: u64,
    arg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if arg == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let info = arg + CREATECTX_CONTEXT_INFO;
    g_wr_u32(info, 0x10000); // DmaBufferSize
    g_wr_u32(info + 4, 1); // DmaBufferSegmentSet (segment 0)
    g_wr_u32(info + 8, 0); // DmaBufferPrivateDataSize
    g_wr_u32(info + 12, 64); // AllocationListSize
    g_wr_u32(info + 16, 64); // PatchLocationListSize
    g_wr_u32(info + 20, 0); // Reserved
    // hContext (in/out) = miniport context handle.
    g_wr_u64(arg, ctx);
    eprintln!("[dxgkrnl] miniport CreateContext");
    STATUS_SUCCESS
}

/// DxgkDdiCreateAllocation(MiniportDeviceContext, &DXGKARG_CREATEALLOCATION).
/// Fills hAllocation in each DXGK_ALLOCATIONINFO (handle = index+1).
#[allow(non_snake_case)]
pub extern "win64" fn mp_create_allocation(
    _ctx: u64,
    arg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if arg == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let num = g_rd_u32(arg + CREATEALLOC_NUM);
    let info = g_rd_u64(arg + CREATEALLOC_INFO);
    if info == 0 || num == 0 || num > 64 {
        return STATUS_INVALID_PARAMETER;
    }
    // DXGK_ALLOCATIONINFO is 0x40 bytes; hAllocation @0.
    for i in 0..num {
        g_wr_u64(info + (i as u64) * 0x40 + ALLOCINFO_HANDLE, (i as u64) + 1);
    }
    eprintln!("[dxgkrnl] miniport CreateAllocation: {} allocation(s)", num);
    STATUS_SUCCESS
}

/// DxgkDdiRender(MiniportDeviceContext, &DXGKARG_RENDER).
#[allow(non_snake_case)]
pub extern "win64" fn mp_render(
    _ctx: u64,
    _arg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    eprintln!("[dxgkrnl] miniport Render");
    STATUS_SUCCESS
}

/// DxgkDdiSubmitCommand(MiniportDeviceContext, &DXGKARG_SUBMITCOMMAND).
/// Records the submission fence id; the DPC publishes it.
#[allow(non_snake_case)]
pub extern "win64" fn mp_submit_command(
    ctx: u64,
    arg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if arg == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let fence_id = g_rd_u32(arg + SUBMIT_FENCE_ID) as u64;
    let mut st = MINIPORT.lock().unwrap();
    st.submit_count += 1;
    st.submitted_fence = fence_id;
    if ctx != 0 {
        g_wr_u64(ctx + MCTX_FENCE_VALUE, fence_id);
    }
    eprintln!(
        "[dxgkrnl] miniport SubmitCommand: fence={} (submit #{})",
        fence_id, st.submit_count
    );
    STATUS_SUCCESS
}

/// DxgkDdiPresent(MiniportDeviceContext, &DXGKARG_PRESENT).
/// Repaints the present target's Wayland surface with the present Color
/// (ARGB @56) and records the present.
#[allow(non_snake_case)]
pub extern "win64" fn mp_present(
    ctx: u64,
    arg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if arg == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    let color = g_rd_u32(arg + PRESENT_COLOR);
    let r = ((color >> 16) & 0xFF) as u8;
    let g = ((color >> 8) & 0xFF) as u8;
    let b = (color & 0xFF) as u8;
    let hwnd = MINIPORT.lock().unwrap().hwnd;
    if hwnd != 0 {
        // Repaint the surface with the present color (keeping the gold
        // border so the window bounds stay visible in the screenshot).
        let _ = crate::wayland::fill_surface(hwnd, (r, g, b));
    }
    let mut st = MINIPORT.lock().unwrap();
    st.present_count += 1;
    st.last_present_color = color;
    if ctx != 0 {
        g_wr_u64(ctx + MCTX_PRESENT_COUNT, st.present_count);
        g_wr_u32(ctx + MCTX_LAST_COLOR, color);
    }
    eprintln!(
        "[dxgkrnl] miniport Present: color={:#010x} (present #{})",
        color, st.present_count
    );
    STATUS_SUCCESS
}

/// DxgkDdiQueryCurrentFence(MiniportDeviceContext, &DXGKARG_QUERYCURRENTFENCE).
/// Writes the current (published) fence value to CurrentFence @0.
#[allow(non_snake_case)]
pub extern "win64" fn mp_query_current_fence(
    _ctx: u64,
    arg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if arg == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    g_wr_u32(arg + QCF_CURRENT_FENCE, fence_current() as u32);
    STATUS_SUCCESS
}

/// DxgkDdiInterruptRoutine(MiniportDeviceContext, MessageNumber) -> BOOLEAN.
/// Recognizes the interrupt, queues the device DPC (via IoRequestDpc on
/// the adapter FDO so dxgkrnl's own DPC runs too), returns TRUE.
#[allow(non_snake_case)]
pub extern "win64" fn mp_interrupt_routine(
    ctx: u64,
    _msg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    let mut st = MINIPORT.lock().unwrap();
    st.interrupt_count += 1;
    let fdo = st.adapter_fdo;
    drop(st);
    if fdo != 0 {
        // Queue the FDO's DPC (dxgkrnl's DPC routine, which calls our
        // DxgkDdiDpcRoutine). Also count on the genuine ISR doing the
        // same; a double queue is harmless (idempotent publish).
        crate::ntshim_impl::shim_IoRequestDpc(fdo, 0, 0, 0, 0, 0, 0, 0);
    }
    let _ = ctx;
    1 // TRUE — interrupt recognized
}

/// DxgkDdiDpcRoutine(MiniportDeviceContext). Publishes the submitted
/// fence value (the GPU "completed" the submitted command).
#[allow(non_snake_case)]
pub extern "win64" fn mp_dpc_routine(
    ctx: u64,
    _a2: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    let submitted = {
        let mut st = MINIPORT.lock().unwrap();
        st.dpc_count += 1;
        st.submitted_fence
    };
    // Publish the submitted fence (at least 1 so a zero fence id still
    // completes).
    let value = if submitted == 0 { 1 } else { submitted };
    fence().publish(value);
    if ctx != 0 {
        g_wr_u64(ctx + MCTX_FENCE_VALUE, value);
    }
    eprintln!("[dxgkrnl] miniport DpcRoutine: fence published={}", value);
    0
}

/// DxgkDdiGetScanLine(MiniportDeviceContext, &DXGKARG_GETSCANLINE).
/// ScanLine @4 = 0, InVerticalBlank @8 = FALSE.
#[allow(non_snake_case)]
pub extern "win64" fn mp_get_scan_line(
    _ctx: u64,
    arg: u64,
    _a3: u64,
    _a4: u64,
    _a5: u64,
) -> u64 {
    if arg != 0 {
        g_wr_u32(arg + 4, 0);
        crate::ntshim::g_wr_u8(arg + 8, 0);
    }
    STATUS_SUCCESS
}

// ---------------------------------------------------------------------------
// Miniport registration (displib flow) and PnP driving.

/// Build the guest DRIVER_INITIALIZATION_DATA (WDDM 2.1, 0x370 bytes)
/// with the miniport callbacks. Returns the guest address.
pub fn build_init_data() -> u64 {
    let init = guest_alloc(INIT_DATA_SIZE);
    g_zero(init, INIT_DATA_SIZE);
    g_wr_u32(init, INIT_VERSION);
    let put = |off: u64, f: u64| g_wr_u64(init + off, f);
    let fp = |f: extern "win64" fn(u64, u64, u64, u64, u64) -> u64| f as *const () as u64;
    // The 6-arg callbacks (StartDevice) are cast through the same
    // pointer width; the address is what matters.
    let fp6 = |f: extern "win64" fn(u64, u64, u64, u64, u64, u64) -> u64| f as *const () as u64;
    put(ID_ADD_DEVICE, fp(mp_add_device));
    put(ID_START_DEVICE, fp6(mp_start_device));
    put(ID_STOP_DEVICE, fp(mp_stop_device));
    put(ID_REMOVE_DEVICE, fp(mp_remove_device));
    put(ID_DISPATCH_IO_REQUEST, fp(mp_dispatch_io_request));
    put(ID_INTERRUPT_ROUTINE, fp(mp_interrupt_routine));
    put(ID_DPC_ROUTINE, fp(mp_dpc_routine));
    put(ID_QUERY_CHILD_RELATIONS, fp(mp_query_child_relations));
    put(ID_QUERY_CHILD_STATUS, fp(mp_query_child_status));
    put(ID_QUERY_DEVICE_DESCRIPTOR, fp(mp_query_device_descriptor));
    put(ID_SET_POWER_STATE, fp(mp_set_power_state));
    put(ID_NOTIFY_ACPI_EVENT, fp(mp_notify_acpi_event));
    put(ID_RESET_DEVICE, fp(mp_reset_device));
    put(ID_UNLOAD, fp(mp_unload));
    put(ID_QUERY_INTERFACE, fp(mp_query_interface));
    put(ID_CONTROL_ETW_LOGGING, fp(mp_control_etw_logging));
    put(ID_QUERY_ADAPTER_INFO, fp(mp_query_adapter_info));
    put(ID_CREATE_DEVICE, fp(mp_create_device));
    put(ID_CREATE_ALLOCATION, fp(mp_create_allocation));
    put(ID_DESTROY_ALLOCATION, fp(mp_destroy_allocation));
    put(ID_DESCRIBE_ALLOCATION, fp(mp_describe_allocation));
    put(ID_GET_STDALLOC_DRIVER_DATA, fp(mp_get_stdalloc_driver_data));
    put(ID_ACQUIRE_SWIZZLING_RANGE, fp(mp_acquire_swizzling_range));
    put(ID_RELEASE_SWIZZLING_RANGE, fp(mp_release_swizzling_range));
    put(ID_PATCH, fp(mp_patch));
    put(ID_SUBMIT_COMMAND, fp(mp_submit_command));
    put(ID_PREEMPT_COMMAND, fp(mp_preempt_command));
    put(ID_BUILD_PAGING_BUFFER, fp(mp_build_paging_buffer));
    put(ID_SET_PALETTE, fp(mp_set_palette));
    put(ID_SET_POINTER_POSITION, fp(mp_set_pointer_position));
    put(ID_SET_POINTER_SHAPE, fp(mp_set_pointer_shape));
    put(ID_RESET_FROM_TIMEOUT, fp(mp_reset_from_timeout));
    put(ID_RESTART_FROM_TIMEOUT, fp(mp_restart_from_timeout));
    put(ID_ESCAPE, fp(mp_escape));
    put(ID_COLLECT_DBG_INFO, fp(mp_collect_dbg_info));
    put(ID_QUERY_CURRENT_FENCE, fp(mp_query_current_fence));
    put(ID_IS_SUPPORTED_VIDPN, fp(mp_is_supported_vidpn));
    put(ID_RECOMMEND_FUNCTIONAL_VIDPN, fp(mp_recommend_functional_vidpn));
    put(ID_ENUM_VIDPN_COFUNC_MODALITY, fp(mp_enum_vidpn_cofunc_modality));
    put(ID_SET_VIDPN_SOURCE_ADDRESS, fp(mp_set_vidpn_source_address));
    put(ID_SET_VIDPN_SOURCE_VISIBILITY, fp(mp_set_vidpn_source_visibility));
    put(ID_COMMIT_VIDPN, fp(mp_commit_vidpn));
    put(ID_UPDATE_ACTIVE_VIDPN_PRESENT_PATH, fp(mp_update_active_vidpn_present_path));
    put(ID_RECOMMEND_MONITOR_MODES, fp(mp_recommend_monitor_modes));
    put(ID_RECOMMEND_VIDPN_TOPOLOGY, fp(mp_recommend_vidpn_topology));
    put(ID_GET_SCAN_LINE, fp(mp_get_scan_line));
    put(ID_STOP_CAPTURE, fp(mp_stop_capture));
    put(ID_CONTROL_INTERRUPT, fp(mp_control_interrupt));
    put(ID_CREATE_OVERLAY, fp(mp_create_overlay));
    put(ID_DESTROY_DEVICE, fp(mp_destroy_device));
    put(ID_OPEN_ALLOCATION, fp(mp_open_allocation));
    put(ID_CLOSE_ALLOCATION, fp(mp_close_allocation));
    put(ID_RENDER, fp(mp_render));
    put(ID_PRESENT, fp(mp_present));
    put(ID_UPDATE_OVERLAY, fp(mp_update_overlay));
    put(ID_FLIP_OVERLAY, fp(mp_flip_overlay));
    put(ID_DESTROY_OVERLAY, fp(mp_destroy_overlay));
    put(ID_CREATE_CONTEXT, fp(mp_create_context));
    put(ID_DESTROY_CONTEXT, fp(mp_destroy_context));
    // L3FDO: LinkDevice deliberately NOT provided. The real BasicRender
    // miniport has no DxgkDdiLinkDevice, so DxgkInitializeEx leaves
    // extension+0x268 NULL. A non-NULL LinkDevice + BasicRender matching
    // the first allowlist name (al=1) makes DxgkpAddDevice take the
    // 0xC00000BB error path at 0x1c0189499 instead of IoCreateDevice.
    put(ID_SET_DISPLAY_PRIVATE_DRIVER_FORMAT, fp(mp_set_display_private_driver_format));
    put(ID_RENDER_KM, fp(mp_render_km));
    put(ID_QUERY_VIDPN_HW_CAPABILITY, fp(mp_query_vidpn_hw_capability));
    init
}

/// The stub miniport's DriverEntry (the displib flow, in Rust):
/// IoGetDeviceObjectPointer("\Device\DxgKrnl") ->
/// IoBuildDeviceIoControlRequest(IOCTL_DXGKRNL_GET_FULL_INIT_ENTRY) ->
/// IoCallDriver (bridges into the genuine dxgkrnl dispatch, which returns
/// the DxgkInitializeEx address) -> DxgkInitializeEx(DriverObject,
/// RegistryPath, 0x370, InitData). Falls back to the legacy IOCTL
/// (0x23003F) if the full one yields no entry point.
pub fn miniport_driver_entry(driver_object: u64, registry_path: u64) -> u64 {
    {
        let mut st = MINIPORT.lock().unwrap();
        st.miniport_driver_object = driver_object;
    }
    // 1. Open the dxgkrnl control device.
    let name = guest_unicode_string("\\Device\\DxgKrnl");
    let fo_out = guest_alloc(8);
    let dev_out = guest_alloc(8);
    let st =
        crate::ntshim_impl::shim_IoGetDeviceObjectPointer(name, 0, fo_out, dev_out, 0, 0, 0, 0);
    if st != 0 {
        eprintln!("[dxgkrnl] miniport: IoGetDeviceObjectPointer failed {:#x}", st);
        return st;
    }
    let dev = g_rd_u64(dev_out);
    if dev == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    // 2. Ask dxgkrnl for its DxgkInitializeEx entry point.
    let mut init_ex = 0u64;
    for code in [
        IOCTL_DXGKRNL_GET_FULL_INIT_ENTRY,
        IOCTL_DXGKRNL_GET_LEGACY_FULL_INIT_ENTRY,
    ] {
        let out_buf = guest_alloc(8);
        g_wr_u64(out_buf, 0);
        // INTERNAL_DEVICE_CONTROL (internal=1): the displib IOCTLs live in
        // the genuine IRP_MJ_INTERNAL_DEVICE_CONTROL dispatch (0x1c0165b90),
        // not DEVICE_CONTROL (which only handles 0x234003). build_ioctl_irp
        // already sets RequestorMode=KernelMode and major 0x0F for internal.
        let irp = crate::ntshim_impl::shim_IoBuildDeviceIoControlRequest(
            code as u64, dev, 0, 0, out_buf, 8, 1, 0,
        );
        if irp == 0 {
            continue;
        }
        let rc = crate::ntshim_impl::shim_IoCallDriver(dev, irp, 0, 0, 0, 0, 0, 0);
        let addr = g_rd_u64(out_buf);
        eprintln!(
            "[dxgkrnl] miniport: IOCTL {:#x} -> status {:#x}, init_ex={:#x}",
            code, rc, addr
        );
        if rc == 0 && addr != 0 {
            init_ex = addr;
            break;
        }
    }
    if init_ex == 0 {
        eprintln!("[dxgkrnl] miniport: no DxgkInitializeEx from either IOCTL");
        return STATUS_NOT_SUPPORTED;
    }
    // 3. Register the miniport with dxgkrnl.
    // DxgkInitializeEx takes (DriverObject, RegistryPath, DriverInitializationData)
    // — r8 IS the init-data pointer. The full wrapper at 0x1c0023ae0 sets r9b=1
    // (a flag) and its inner fn 0x1c0023b98 dereferences r8+0 for Version and
    // checks r8+0x8..0x70 non-NULL. Passing INIT_DATA_SIZE as r8 dereferenced
    // address 0x370 -> SIGSEGV (exit 139). r9 is a flag, not a pointer.
    let init_data = build_init_data();
    let st3 = unsafe {
        call_win64_6(
            init_ex,
            driver_object,
            registry_path,
            init_data,
            0,
            0,
            0,
        )
    };
    {
        let mut st = MINIPORT.lock().unwrap();
        st.init_data = init_data;
        st.dxgk_initialize_ex = init_ex;
    }
    eprintln!(
        "[dxgkrnl] miniport: DxgkInitializeEx -> {:#x}",
        st3
    );
    st3
}

/// Fabricate a PDO (a guest DEVICE_OBJECT for the PCI display device).
/// The test passes this to AddDevice; dxgkrnl treats it as the physical
/// device object for the adapter.
pub fn fabricate_pdo() -> u64 {
    let pdo = guest_alloc(0x110);
    g_zero(pdo, 0x110);
    crate::ntshim::g_wr_u16(pdo, 3); // Type = DEVICE_OBJECT
    crate::ntshim::g_wr_u16(pdo + 2, 0x110);
    // DeviceType = FILE_DEVICE_VIDEO (0x23), StackSize = 1.
    g_wr_u32(pdo + 72, 0x23);
    crate::ntshim::g_wr_u8(pdo + 76, 1);
    pdo
}

/// Call the miniport DriverObject's AddDevice (installed by
/// DxgkInitializeEx into DriverExtension->AddDevice).
/// Signature: AddDevice(DriverObject, PhysicalDeviceObject).
pub fn pnp_add_device(miniport_driver_object: u64, pdo: u64) -> u64 {
    let ext = g_rd_u64(miniport_driver_object + DO_DRIVER_EXTENSION);
    if ext == 0 {
        eprintln!("[dxgkrnl] AddDevice: no DriverExtension");
        return STATUS_INVALID_PARAMETER;
    }
    let add = g_rd_u64(ext + 8);
    if add == 0 {
        eprintln!("[dxgkrnl] AddDevice: no AddDevice in DriverExtension");
        return STATUS_INVALID_PARAMETER;
    }
    let st = unsafe { call_win64_6(add, miniport_driver_object, pdo, 0, 0, 0, 0) };
    eprintln!("[dxgkrnl] AddDevice -> {:#x}", st);
    st
}

/// Send IRP_MN_START_DEVICE to the adapter FDO through the guest dispatch
/// bridge, with the stub resource list (IRQ 11, BAR0 0xF0000000, port
/// 0x3f8) so dxgkrnl connects the interrupt (InterruptVector != 0).
pub fn pnp_start_device(fdo: u64) -> u64 {
    let obj = match crate::ntshim::lookup_guest_object(fdo) {
        Some(o) => o,
        None => {
            eprintln!("[dxgkrnl] StartDevice: FDO {:#x} has no ob object", fdo);
            return STATUS_INVALID_PARAMETER;
        }
    };
    let mut irp = crate::io::Irp::allocate(1, crate::io::IRP_MJ_PNP, crate::io::IRP_MN_START_DEVICE);
    irp.parameters = crate::io::IrpParameters::Pnp {
        resources: Some(crate::io::DeviceResources {
            irq: 11,
            io_port_base: 0x3f8,
            io_port_len: 8,
            mem_base: 0xF000_0000,
            mem_len: 0x100_0000,
        }),
    };
    let st = crate::ntshim_impl::call_guest_dispatch(&obj, &mut irp);
    eprintln!(
        "[dxgkrnl] StartDevice -> {:#x} (irp.status {:#x})",
        st, irp.status
    );
    if irp.status != 0 {
        irp.status
    } else {
        st
    }
}
