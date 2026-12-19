//! fdo-registration-test: the FDO / adapter registration path for our
//! own WDDM adapter driver, end to end, no genuine dxgkrnl.sys, no
//! window, no screenshot.
//!
//! F1 driver init: \\Device\\DxgKrnl exists, dispatch installed, open
//!     works — but the adapter list is EMPTY: ENUMADAPTERS returns 0,
//!     OPENADAPTERFROMLUID and CREATEDEVICE fail before registration.
//!     OPENADAPTERFROMHDC and QUERYADAPTERINFO (registry) fail too.
//! F2 PnP enumeration: real bus PDO (own_create_pdo), AddDevice through
//!     the DriverExtension entry point (own_pnp_add_device), FDO
//!     attached above the PDO, miniport ctx + DPC correct. AddDevice
//!     alone does NOT register the adapter.
//! F3 START_DEVICE as a PnP IRP through the IRP core
//!     (own_pnp_start_device): started, 1 source, 1 child, FDO PnP
//!     state Started with IRQ 11 resources, interrupt + DPC fire, and
//!     the adapter registers (record: LUID, handle, sources, description).
//! F4 the registered adapter through the real NT dispatcher: a second
//!     client enumerates the same adapter, OPENADAPTERFROMLUID (right
//!     LUID opens, wrong LUID fails), QUERYSEGMENT two-pass (VRAM 3 GiB,
//!     aperture 1 GiB), CREATEDEVICE / CREATECONTEXT / CREATEALLOCATION
//!     / RENDER / headless PRESENT, verified by miniport state + fence.
//! F5 REMOVE_DEVICE as a PnP IRP (own_pnp_remove_device): adapter
//!     unregisters (ENUMADAPTERS back to 0, open fails), FDO PnP state
//!     Removed, and the removed FDO takes no further PnP IRPs.
//! F6 discovery surface: QueryAdapterInfo UMDRIVERNAME (DX11 -> our
//!     UMD file name; DX9 / small buffer fail), ADAPTERREGISTRYINFO
//!     (the four registry strings; small buffer fails), GETSEGMENTSIZE
//!     (KMT 3 -> miniport segment query), and OpenAdapterFromHdc
//!     (HDC -> adapter -> device -> context; HDC 0 fails).
//! Exit 0 = all checks pass. No window, no screenshot, no env gate.

use orakernel::dxgkrnl::{
    miniport_state, mp_dpc_routine, wait_fence, IOCTL_D3DKMT_CREATEALLOCATION,
    IOCTL_D3DKMT_CREATECONTEXT, IOCTL_D3DKMT_CREATEDEVICE, IOCTL_D3DKMT_ENUMADAPTERS,
    IOCTL_D3DKMT_PRESENT, IOCTL_D3DKMT_QUERYADAPTERINFO, IOCTL_D3DKMT_RENDER,
};
use orakernel::io::{IoManager, PnpState};
use orakernel::ntshim::{
    drain_dpcs, g_rd_u16, g_rd_u32, g_rd_u64, g_rd_u8, g_wr_u32, g_wr_u64, g_zero, guest_alloc,
    trigger_interrupt, DO_DEVICE_OBJECT, KDPC_DEFERRED_CONTEXT, KDPC_DEFERRED_ROUTINE,
};
use orakernel::own_wddm::{
    own_adapter_record, own_adapter_registered, own_create_pdo, own_device_object,
    own_dispatch_installed, own_driver_init, own_driver_object, own_fdo, own_fdo_object,
    own_miniport_ctx, own_pdo, own_pdo_object, own_pnp_add_device, own_pnp_remove_device,
    own_pnp_start_device, own_started, ADAPTER_HANDLE, ADAPTER_LUID,
    ADAPTER_REGISTRY_ADAPTER_STRING, ADAPTER_REGISTRY_BIOS_STRING,
    ADAPTER_REGISTRY_CHIP_TYPE, ADAPTER_REGISTRY_DAC_TYPE,
    IOCTL_D3DKMT_CLOSEADAPTER, IOCTL_D3DKMT_DESTROYCONTEXT, IOCTL_D3DKMT_DESTROYDEVICE,
    IOCTL_D3DKMT_OPENADAPTERFROMHDC, IOCTL_D3DKMT_OPENADAPTERFROMLUID,
    KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_GETSEGMENTSIZE, KMTQAITYPE_UMDRIVERNAME,
    KMTUMDVERSION_DX11, OUR_UMD_FILENAME,
};
use orakernel::sud::{dispatch, open_device_file, NtArgs};
use std::process::exit;

const NT_DEVICE_IO_CONTROL_FILE: u64 = 0x07;

fn checked(fails: &mut Vec<String>, checks: &mut Vec<String>, id: &str, label: &str, ok: bool) {
    if ok {
        checks.push(format!("{}: {}", id, label));
    } else {
        fails.push(format!("{}: {}", id, label));
    }
}

/// One D3DKMT IOCTL through the dispatcher (NtDeviceIoControlFile).
/// `buf` is a guest buffer used for both input and output
/// (METHOD_BUFFERED). Returns (ntstatus, iosb_status, iosb_information).
fn ioctl(handle: u64, code: u32, buf: u64, len: usize) -> (u64, u64, u64) {
    let iosb = guest_alloc(16);
    g_zero(iosb, 16);
    let stack = guest_alloc(128);
    g_zero(stack, 128);
    g_wr_u64(stack + 40, iosb);
    g_wr_u64(stack + 48, code as u64);
    g_wr_u64(stack + 56, buf);
    g_wr_u64(stack + 64, len as u64);
    g_wr_u64(stack + 72, buf);
    g_wr_u64(stack + 80, len as u64);
    let args = NtArgs {
        arg1: handle,
        arg2: 0,
        arg3: 0,
        arg4: 0,
        rsp: stack,
    };
    let st = dispatch(NT_DEVICE_IO_CONTROL_FILE, args);
    (st, g_rd_u64(iosb), g_rd_u64(iosb + 8))
}

/// Read a NUL-terminated UTF-16 string from guest memory (at most
/// `max_wchars` units) and decode it lossily.
fn read_wstr(addr: u64, max_wchars: usize) -> String {
    let mut units: Vec<u16> = Vec::new();
    for i in 0..max_wchars {
        let u = g_rd_u16(addr + (i as u64) * 2);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

fn main() {
    let mut fails: Vec<String> = Vec::new();
    let mut checks: Vec<String> = Vec::new();
    run(&mut fails, &mut checks);
    for c in &checks {
        println!("PASS: {}", c);
    }
    if !fails.is_empty() {
        for f in &fails {
            println!("FAIL: {}", f);
        }
        println!(
            "fdo-registration-test: {} failed, {} passed",
            fails.len(),
            checks.len()
        );
        exit(1);
    }
    println!("fdo-registration-test: all {} checks passed", checks.len());
    exit(0);
}

fn run(fails: &mut Vec<String>, checks: &mut Vec<String>) {
    // F1: driver init — adapter invisible before registration.
    let (drv, _dev) = match own_driver_init() {
        Ok(v) => v,
        Err(s) => {
            checked(fails, checks, "F1", &format!("driver init -> {:#x}", s), false);
            return;
        }
    };
    checked(fails, checks, "F1", &format!("driver object = {:#x}", drv), drv != 0);
    checked(fails, checks, "F1", "driver object recorded", own_driver_object() == drv);
    checked(fails, checks, "F1", "\\Device\\DxgKrnl exists", own_device_object().is_some());
    checked(fails, checks, "F1", "dispatch installed", own_dispatch_installed());
    let mut handle: u64 = 0;
    match open_device_file("\\Device\\DxgKrnl") {
        Ok(h) => {
            handle = h;
            checked(fails, checks, "F1", &format!("open \\Device\\DxgKrnl succeeds (handle {})", h), true);
        }
        Err(st) => {
            checked(fails, checks, "F1", &format!("open \\Device\\DxgKrnl -> {:#x}", st), false);
        }
    }
    if handle == 0 {
        return;
    }
    // ENUMADAPTERS before StartDevice: empty list.
    let buf = guest_alloc(392);
    g_zero(buf, 392);
    let (st_e, _, _) = ioctl(handle, IOCTL_D3DKMT_ENUMADAPTERS, buf, 392);
    checked(fails, checks, "F1", &format!("ENUMADAPTERS pre-start -> {:#x}", st_e), st_e == 0);
    let n0 = g_rd_u32(buf);
    checked(fails, checks, "F1", &format!("NumAdapters pre-start = {}", n0), n0 == 0);
    checked(fails, checks, "F1", "adapter not registered pre-start", !own_adapter_registered());
    checked(fails, checks, "F1", "adapter record None pre-start", own_adapter_record().is_none());
    // OPENADAPTERFROMLUID / CREATEDEVICE before StartDevice: fail.
    let buf2 = guest_alloc(16);
    g_zero(buf2, 16);
    g_wr_u64(buf2 + 8, ADAPTER_LUID);
    let (st_o, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMLUID, buf2, 16);
    checked(fails, checks, "F1", &format!("OPENADAPTERFROMLUID pre-start -> {:#x}", st_o), st_o != 0);
    let dbuf0 = guest_alloc(64);
    g_zero(dbuf0, 64);
    g_wr_u32(dbuf0, ADAPTER_HANDLE);
    let (st_c, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATEDEVICE, dbuf0, 64);
    checked(fails, checks, "F1", &format!("CREATEDEVICE pre-start -> {:#x}", st_c), st_c != 0);
    // OPENADAPTERFROMHDC / QUERYADAPTERINFO before StartDevice: fail.
    let hbuf_pre = guest_alloc(32);
    g_zero(hbuf_pre, 32);
    g_wr_u64(hbuf_pre, 0x1000);
    let (st_h, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMHDC, hbuf_pre, 32);
    checked(fails, checks, "F1", &format!("OPENADAPTERFROMHDC pre-start -> {:#x}", st_h), st_h != 0);
    let rbuf_pre = guest_alloc(2080);
    g_zero(rbuf_pre, 2080);
    let qbuf_pre = guest_alloc(32);
    g_zero(qbuf_pre, 32);
    g_wr_u32(qbuf_pre, ADAPTER_HANDLE);
    g_wr_u32(qbuf_pre + 8, KMTQAITYPE_ADAPTERREGISTRYINFO);
    g_wr_u64(qbuf_pre + 16, rbuf_pre);
    g_wr_u32(qbuf_pre + 24, 2080);
    let (st_r, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf_pre, 32);
    checked(fails, checks, "F1", &format!("QUERYADAPTERINFO registry pre-start -> {:#x}", st_r), st_r != 0);

    // F2: PnP enumeration — real PDO, AddDevice through the
    // DriverExtension entry point.
    let (pdo, pdo_obj) = match own_create_pdo() {
        Ok(v) => v,
        Err(s) => {
            checked(fails, checks, "F2", &format!("create PDO -> {:#x}", s), false);
            return;
        }
    };
    checked(fails, checks, "F2", &format!("PDO = {:#x}", pdo), pdo != 0);
    checked(fails, checks, "F2", "PDO recorded", own_pdo() == pdo);
    checked(fails, checks, "F2", "PDO object recorded", own_pdo_object().is_some());
    checked(fails, checks, "F2", &format!("PDO Type = {}", g_rd_u16(pdo)), g_rd_u16(pdo) == 3);
    checked(fails, checks, "F2", &format!("PDO Size = {:#x}", g_rd_u16(pdo + 2)), g_rd_u16(pdo + 2) == 0x110);
    checked(fails, checks, "F2", &format!("PDO DeviceType = {:#x}", g_rd_u32(pdo + 72)), g_rd_u32(pdo + 72) == 0x23);
    checked(fails, checks, "F2", &format!("PDO StackSize = {}", g_rd_u8(pdo + 76)), g_rd_u8(pdo + 76) == 1);
    let st_add = own_pnp_add_device(drv, pdo);
    checked(fails, checks, "F2", &format!("PnP AddDevice -> {:#x}", st_add), st_add == 0);
    let ctx = own_miniport_ctx();
    checked(fails, checks, "F2", &format!("miniport ctx = {:#x}", ctx), ctx != 0);
    checked(fails, checks, "F2", &format!("FDO = {:#x}", own_fdo()), own_fdo() != 0);
    let fdo = own_fdo();
    if fdo != 0 {
        let drv_do = g_rd_u64(drv + DO_DEVICE_OBJECT);
        checked(fails, checks, "F2", "driver DeviceObject head == FDO", drv_do == fdo);
        let kdpc = g_rd_u64(fdo + 144);
        checked(fails, checks, "F2", "FDO DPC present", kdpc != 0);
        if kdpc != 0 {
            let routine = g_rd_u64(kdpc + KDPC_DEFERRED_ROUTINE);
            let dpc_ctx = g_rd_u64(kdpc + KDPC_DEFERRED_CONTEXT);
            checked(fails, checks, "F2", "FDO DPC routine is mp_dpc_routine", routine == mp_dpc_routine as *const () as u64);
            checked(fails, checks, "F2", "FDO DPC context == miniport ctx", dpc_ctx == ctx);
        }
    }
    let fdo_obj = own_fdo_object();
    checked(fails, checks, "F2", "FDO object recorded", fdo_obj.is_some());
    if let Some(fo) = &fdo_obj {
        let io = IoManager::new();
        checked(fails, checks, "F2", "FDO PnP state NotStarted", io.pnp_state(fo) == Some(PnpState::NotStarted));
        let attached = io.attached_to(fo);
        checked(
            fails,
            checks,
            "F2",
            "FDO attached above PDO",
            attached.map(|a| std::sync::Arc::ptr_eq(&a, &pdo_obj)).unwrap_or(false),
        );
    }
    // AddDevice alone does not register the adapter.
    g_zero(buf, 392);
    let (st_e2, _, _) = ioctl(handle, IOCTL_D3DKMT_ENUMADAPTERS, buf, 392);
    let n1 = g_rd_u32(buf);
    checked(fails, checks, "F2", &format!("ENUMADAPTERS post-AddDevice -> {:#x} num={}", st_e2, n1), st_e2 == 0 && n1 == 0);
    checked(fails, checks, "F2", "adapter not registered post-AddDevice", !own_adapter_registered());
    if st_add != 0 || ctx == 0 || fdo == 0 {
        return;
    }

    // F3: START_DEVICE as a PnP IRP through the IRP core.
    let st3 = own_pnp_start_device();
    checked(fails, checks, "F3", &format!("PnP START_DEVICE IRP -> {:#x}", st3), st3 == 0);
    checked(fails, checks, "F3", "started flag set", own_started());
    let mst = miniport_state();
    checked(fails, checks, "F3", &format!("miniport started = {}", mst.started), mst.started);
    checked(fails, checks, "F3", &format!("num_sources = {}", mst.num_sources), mst.num_sources == 1);
    checked(fails, checks, "F3", &format!("num_children = {}", mst.num_children), mst.num_children == 1);
    if let Some(fo) = &fdo_obj {
        let io = IoManager::new();
        checked(fails, checks, "F3", "FDO PnP state Started", io.pnp_state(fo) == Some(PnpState::Started));
        let res = io.resources(fo);
        checked(fails, checks, "F3", &format!("FDO resources irq = {:?}", res.as_ref().map(|r| r.irq)), res.as_ref().map(|r| r.irq) == Some(11));
    }
    checked(fails, checks, "F3", "adapter registered after start", own_adapter_registered());
    match own_adapter_record() {
        Some(rec) => {
            checked(fails, checks, "F3", &format!("record LUID = {:#x}", rec.luid), rec.luid == ADAPTER_LUID);
            checked(fails, checks, "F3", &format!("record handle = {}", rec.handle), rec.handle == ADAPTER_HANDLE);
            checked(fails, checks, "F3", &format!("record sources = {}", rec.num_sources), rec.num_sources == 1);
            checked(fails, checks, "F3", &format!("record description = {}", rec.description), !rec.description.is_empty());
        }
        None => checked(fails, checks, "F3", "adapter record present after start", false),
    }
    trigger_interrupt();
    drain_dpcs();
    let mst = miniport_state();
    checked(fails, checks, "F3", &format!("interrupt_count = {}", mst.interrupt_count), mst.interrupt_count >= 1);
    checked(fails, checks, "F3", &format!("dpc_count = {}", mst.dpc_count), mst.dpc_count >= 1);
    if st3 != 0 {
        return;
    }

    // F4: the registered adapter, end to end through the dispatcher.
    g_zero(buf, 392);
    let (st4, _, _) = ioctl(handle, IOCTL_D3DKMT_ENUMADAPTERS, buf, 392);
    checked(fails, checks, "F4", &format!("ENUMADAPTERS -> {:#x}", st4), st4 == 0);
    let n = g_rd_u32(buf);
    checked(fails, checks, "F4", &format!("NumAdapters = {}", n), n == 1);
    let h_adapter = g_rd_u32(buf + 8);
    checked(fails, checks, "F4", &format!("hAdapter = {}", h_adapter), h_adapter == ADAPTER_HANDLE);
    let luid = g_rd_u64(buf + 16);
    checked(fails, checks, "F4", &format!("LUID = {:#x}", luid), luid == ADAPTER_LUID);
    let nsrc = g_rd_u32(buf + 24);
    checked(fails, checks, "F4", &format!("NumOfSources = {}", nsrc), nsrc == 1);
    if st4 != 0 || n != 1 {
        return;
    }
    // A second client handle sees the same registered adapter.
    let handle2 = match open_device_file("\\Device\\DxgKrnl") {
        Ok(h) => h,
        Err(st) => {
            checked(fails, checks, "F4", &format!("second open -> {:#x}", st), false);
            0
        }
    };
    if handle2 != 0 {
        let buf2e = guest_alloc(392);
        g_zero(buf2e, 392);
        let (st4b, _, _) = ioctl(handle2, IOCTL_D3DKMT_ENUMADAPTERS, buf2e, 392);
        let n2 = g_rd_u32(buf2e);
        checked(fails, checks, "F4", &format!("second client ENUMADAPTERS -> {:#x} num={}", st4b, n2), st4b == 0 && n2 == 1);
    }
    // OPENADAPTERFROMLUID: right LUID opens, wrong LUID fails.
    let obuf = guest_alloc(16);
    g_zero(obuf, 16);
    g_wr_u64(obuf + 8, ADAPTER_LUID);
    let (st4c, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMLUID, obuf, 16);
    checked(fails, checks, "F4", &format!("OPENADAPTERFROMLUID -> {:#x}", st4c), st4c == 0);
    let h_open = g_rd_u32(obuf);
    checked(fails, checks, "F4", &format!("opened hAdapter = {}", h_open), h_open == ADAPTER_HANDLE);
    let obuf2 = guest_alloc(16);
    g_zero(obuf2, 16);
    g_wr_u64(obuf2 + 8, ADAPTER_LUID ^ 0xFFFF);
    let (st4d, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMLUID, obuf2, 16);
    checked(fails, checks, "F4", &format!("OPENADAPTERFROMLUID wrong LUID -> {:#x}", st4d), st4d != 0);
    // QUERYSEGMENT two-pass: VRAM 3 GiB, aperture 1 GiB.
    let qso = guest_alloc(32);
    g_zero(qso, 32);
    let qbuf2 = guest_alloc(32);
    g_zero(qbuf2, 32);
    g_wr_u32(qbuf2, ADAPTER_HANDLE);
    g_wr_u32(qbuf2 + 8, 2); // QUERYSEGMENT
    g_wr_u64(qbuf2 + 16, qso);
    g_wr_u32(qbuf2 + 24, 32);
    let (st4e, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf2, 32);
    let seg_count = g_rd_u32(qso);
    checked(fails, checks, "F4", &format!("QUERYSEGMENT pass 1 -> {:#x} NbSegment={}", st4e, seg_count), st4e == 0 && seg_count == 2);
    if st4e == 0 && seg_count == 2 {
        let desc = guest_alloc(112);
        g_zero(desc, 112);
        g_wr_u64(qso + 8, desc);
        let qbuf3 = guest_alloc(32);
        g_zero(qbuf3, 32);
        g_wr_u32(qbuf3, ADAPTER_HANDLE);
        g_wr_u32(qbuf3 + 8, 2);
        g_wr_u64(qbuf3 + 16, qso);
        g_wr_u32(qbuf3 + 24, 32);
        let (st4f, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf3, 32);
        checked(fails, checks, "F4", &format!("QUERYSEGMENT pass 2 -> {:#x}", st4f), st4f == 0);
        let vram = g_rd_u64(desc + 16);
        checked(fails, checks, "F4", &format!("segment[0] size = {:#x} (VRAM)", vram), vram == 0xC000_0000);
        let aperture = g_rd_u64(desc + 56 + 16);
        checked(fails, checks, "F4", &format!("segment[1] size = {:#x} (aperture)", aperture), aperture == 0x4000_0000);
    }
    // CREATEDEVICE / CREATECONTEXT / CREATEALLOCATION / RENDER / PRESENT (headless).
    let dbuf = guest_alloc(64);
    g_zero(dbuf, 64);
    g_wr_u32(dbuf, ADAPTER_HANDLE);
    let (st5, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATEDEVICE, dbuf, 64);
    checked(fails, checks, "F4", &format!("CREATEDEVICE -> {:#x}", st5), st5 == 0);
    let h_device = g_rd_u32(dbuf + 12);
    checked(fails, checks, "F4", &format!("hDevice = {}", h_device), h_device != 0);
    if st5 != 0 || h_device == 0 {
        return;
    }
    let cbuf = guest_alloc(96);
    g_zero(cbuf, 96);
    g_wr_u32(cbuf, h_device);
    let (st5b, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATECONTEXT, cbuf, 96);
    checked(fails, checks, "F4", &format!("CREATECONTEXT -> {:#x}", st5b), st5b == 0);
    let h_context = g_rd_u32(cbuf + 32);
    checked(fails, checks, "F4", &format!("hContext = {}", h_context), h_context != 0);
    let dma_buf = g_rd_u64(cbuf + 40);
    let dma_size = g_rd_u32(cbuf + 48);
    checked(fails, checks, "F4", &format!("DMA buffer = {:#x} size {}", dma_buf, dma_size), dma_buf != 0 && dma_size > 0);
    if st5b != 0 || h_context == 0 {
        return;
    }
    let abuf = guest_alloc(72);
    g_zero(abuf, 72);
    g_wr_u32(abuf, h_device);
    let std_alloc = guest_alloc(64);
    g_zero(std_alloc, 64);
    g_wr_u32(std_alloc, 1);
    g_wr_u64(abuf + 32, std_alloc);
    g_wr_u32(abuf + 44, 1);
    let alloc_info = guest_alloc(64);
    g_zero(alloc_info, 64);
    g_wr_u64(abuf + 48, alloc_info);
    let (st5c, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATEALLOCATION, abuf, 72);
    checked(fails, checks, "F4", &format!("CREATEALLOCATION -> {:#x}", st5c), st5c == 0);
    let h_alloc = g_rd_u32(alloc_info);
    checked(fails, checks, "F4", &format!("hAllocation = {}", h_alloc), h_alloc != 0);
    let cmd = dma_buf;
    g_wr_u32(cmd, 0xE0E0E0E0);
    let rbuf = guest_alloc(384);
    g_zero(rbuf, 384);
    g_wr_u32(rbuf, h_context);
    g_wr_u32(rbuf + 8, 4);
    g_wr_u64(rbuf + 12, dma_buf);
    let (st5d, _, _) = ioctl(handle, IOCTL_D3DKMT_RENDER, rbuf, 384);
    checked(fails, checks, "F4", &format!("RENDER -> {:#x}", st5d), st5d == 0);
    let pbuf = guest_alloc(448);
    g_zero(pbuf, 448);
    g_wr_u32(pbuf, h_context);
    g_wr_u32(pbuf + 20, h_alloc);
    g_wr_u32(pbuf + 28, 0xFF20_80E0);
    let (st5e, _, _) = ioctl(handle, IOCTL_D3DKMT_PRESENT, pbuf, 448);
    checked(fails, checks, "F4", &format!("PRESENT headless -> {:#x}", st5e), st5e == 0);
    trigger_interrupt();
    drain_dpcs();
    let mst = miniport_state();
    checked(fails, checks, "F4", &format!("submit_count = {}", mst.submit_count), mst.submit_count >= 1);
    checked(fails, checks, "F4", &format!("present_count = {}", mst.present_count), mst.present_count >= 1);
    checked(fails, checks, "F4", &format!("last_present_color = {:#x}", mst.last_present_color), mst.last_present_color == 0xFF20_80E0);
    let fence = wait_fence(1, 5000);
    checked(fails, checks, "F4", &format!("wait_fence(1) = {:?}", fence), fence.is_some());
    // Cleanup.
    let dctx = guest_alloc(96);
    g_zero(dctx, 96);
    g_wr_u32(dctx, h_context);
    let (st5f, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYCONTEXT, dctx, 96);
    checked(fails, checks, "F4", &format!("DESTROYCONTEXT -> {:#x}", st5f), st5f == 0);
    let ddev = guest_alloc(64);
    g_zero(ddev, 64);
    g_wr_u32(ddev, h_device);
    let (st5g, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYDEVICE, ddev, 64);
    checked(fails, checks, "F4", &format!("DESTROYDEVICE -> {:#x}", st5g), st5g == 0);
    let cbuf2 = guest_alloc(16);
    g_zero(cbuf2, 16);
    g_wr_u32(cbuf2, ADAPTER_HANDLE);
    let (st5h, _, _) = ioctl(handle, IOCTL_D3DKMT_CLOSEADAPTER, cbuf2, 16);
    checked(fails, checks, "F4", &format!("CLOSEADAPTER -> {:#x}", st5h), st5h == 0);

    // F6: discovery surface — QueryAdapterInfo (UMD name + registry
    // info) and OpenAdapterFromHdc (the GDI path).
    // UMDRIVERNAME, DX11: the UMD file name.
    let ubuf = guest_alloc(524);
    g_zero(ubuf, 524);
    g_wr_u32(ubuf, KMTUMDVERSION_DX11); // Version [in]
    let qbuf_u = guest_alloc(32);
    g_zero(qbuf_u, 32);
    g_wr_u32(qbuf_u, ADAPTER_HANDLE);
    g_wr_u32(qbuf_u + 8, KMTQAITYPE_UMDRIVERNAME);
    g_wr_u64(qbuf_u + 16, ubuf);
    g_wr_u32(qbuf_u + 24, 524);
    let (st6, _, info6) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf_u, 32);
    checked(fails, checks, "F6", &format!("QUERYADAPTERINFO UMDRIVERNAME DX11 -> {:#x} info={}", st6, info6), st6 == 0);
    let umd_name = read_wstr(ubuf + 4, 260);
    checked(fails, checks, "F6", &format!("UMD file name = {}", umd_name), umd_name == OUR_UMD_FILENAME);
    // UMDRIVERNAME, DX9: no UMD behind it.
    let ubuf9 = guest_alloc(524);
    g_zero(ubuf9, 524);
    g_wr_u32(ubuf9, 0); // KMTUMDVERSION_DX9
    let qbuf_u9 = guest_alloc(32);
    g_zero(qbuf_u9, 32);
    g_wr_u32(qbuf_u9, ADAPTER_HANDLE);
    g_wr_u32(qbuf_u9 + 8, KMTQAITYPE_UMDRIVERNAME);
    g_wr_u64(qbuf_u9 + 16, ubuf9);
    g_wr_u32(qbuf_u9 + 24, 524);
    let (st6b, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf_u9, 32);
    checked(fails, checks, "F6", &format!("QUERYADAPTERINFO UMDRIVERNAME DX9 -> {:#x}", st6b), st6b != 0);
    // UMDRIVERNAME, buffer too small.
    let qbuf_us = guest_alloc(32);
    g_zero(qbuf_us, 32);
    g_wr_u32(qbuf_us, ADAPTER_HANDLE);
    g_wr_u32(qbuf_us + 8, KMTQAITYPE_UMDRIVERNAME);
    g_wr_u64(qbuf_us + 16, ubuf);
    g_wr_u32(qbuf_us + 24, 100);
    let (st6c, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf_us, 32);
    checked(fails, checks, "F6", &format!("QUERYADAPTERINFO UMDRIVERNAME small buffer -> {:#x}", st6c), st6c != 0);
    // ADAPTERREGISTRYINFO: the four registry strings.
    let rbuf = guest_alloc(2080);
    g_zero(rbuf, 2080);
    let qbuf_r = guest_alloc(32);
    g_zero(qbuf_r, 32);
    g_wr_u32(qbuf_r, ADAPTER_HANDLE);
    g_wr_u32(qbuf_r + 8, KMTQAITYPE_ADAPTERREGISTRYINFO);
    g_wr_u64(qbuf_r + 16, rbuf);
    g_wr_u32(qbuf_r + 24, 2080);
    let (st6d, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf_r, 32);
    checked(fails, checks, "F6", &format!("QUERYADAPTERINFO ADAPTERREGISTRYINFO -> {:#x}", st6d), st6d == 0);
    let s_adapter = read_wstr(rbuf, 260);
    let s_bios = read_wstr(rbuf + 520, 260);
    let s_dac = read_wstr(rbuf + 1040, 260);
    let s_chip = read_wstr(rbuf + 1560, 260);
    checked(fails, checks, "F6", &format!("registry AdapterString = {}", s_adapter), s_adapter == ADAPTER_REGISTRY_ADAPTER_STRING);
    checked(fails, checks, "F6", &format!("registry BiosString = {}", s_bios), s_bios == ADAPTER_REGISTRY_BIOS_STRING);
    checked(fails, checks, "F6", &format!("registry DacType = {}", s_dac), s_dac == ADAPTER_REGISTRY_DAC_TYPE);
    checked(fails, checks, "F6", &format!("registry ChipType = {}", s_chip), s_chip == ADAPTER_REGISTRY_CHIP_TYPE);
    // ADAPTERREGISTRYINFO, buffer too small.
    let qbuf_rs = guest_alloc(32);
    g_zero(qbuf_rs, 32);
    g_wr_u32(qbuf_rs, ADAPTER_HANDLE);
    g_wr_u32(qbuf_rs + 8, KMTQAITYPE_ADAPTERREGISTRYINFO);
    g_wr_u64(qbuf_rs + 16, rbuf);
    g_wr_u32(qbuf_rs + 24, 100);
    let (st6e, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf_rs, 32);
    checked(fails, checks, "F6", &format!("QUERYADAPTERINFO ADAPTERREGISTRYINFO small buffer -> {:#x}", st6e), st6e != 0);
    // GETSEGMENTSIZE (KMT 3) translates to the miniport segment query.
    let qso6 = guest_alloc(32);
    g_zero(qso6, 32);
    let qbuf_s = guest_alloc(32);
    g_zero(qbuf_s, 32);
    g_wr_u32(qbuf_s, ADAPTER_HANDLE);
    g_wr_u32(qbuf_s + 8, KMTQAITYPE_GETSEGMENTSIZE);
    g_wr_u64(qbuf_s + 16, qso6);
    g_wr_u32(qbuf_s + 24, 32);
    let (st6f, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf_s, 32);
    let seg6 = g_rd_u32(qso6);
    checked(fails, checks, "F6", &format!("QUERYADAPTERINFO GETSEGMENTSIZE -> {:#x} NbSegment={}", st6f, seg6), st6f == 0 && seg6 == 2);
    // OpenAdapterFromHdc: HDC -> adapter handle -> device -> context.
    let hbuf = guest_alloc(32);
    g_zero(hbuf, 32);
    g_wr_u64(hbuf, 0x1000); // stand-in HDC (any non-zero HDC: one adapter, one display)
    let (st6g, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMHDC, hbuf, 32);
    checked(fails, checks, "F6", &format!("OPENADAPTERFROMHDC -> {:#x}", st6g), st6g == 0);
    let h_hdc = g_rd_u32(hbuf + 8);
    checked(fails, checks, "F6", &format!("HDC opened hAdapter = {}", h_hdc), h_hdc == ADAPTER_HANDLE);
    let luid_hdc = g_rd_u64(hbuf + 16);
    checked(fails, checks, "F6", &format!("HDC opened LUID = {:#x}", luid_hdc), luid_hdc == ADAPTER_LUID);
    let src_hdc = g_rd_u32(hbuf + 24);
    checked(fails, checks, "F6", &format!("HDC opened VidPnSourceId = {}", src_hdc), src_hdc == 0);
    // HDC 0 is invalid.
    let hbuf0 = guest_alloc(32);
    g_zero(hbuf0, 32);
    let (st6h, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMHDC, hbuf0, 32);
    checked(fails, checks, "F6", &format!("OPENADAPTERFROMHDC HDC 0 -> {:#x}", st6h), st6h != 0);
    // The HDC-opened adapter handle opens a device and a context.
    if st6g == 0 && h_hdc != 0 {
        let dbuf6 = guest_alloc(64);
        g_zero(dbuf6, 64);
        g_wr_u32(dbuf6, h_hdc);
        let (st6i, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATEDEVICE, dbuf6, 64);
        checked(fails, checks, "F6", &format!("HDC path CREATEDEVICE -> {:#x}", st6i), st6i == 0);
        let h_dev6 = g_rd_u32(dbuf6 + 12);
        checked(fails, checks, "F6", &format!("HDC path hDevice = {}", h_dev6), h_dev6 != 0);
        if st6i == 0 && h_dev6 != 0 {
            let cbuf6 = guest_alloc(96);
            g_zero(cbuf6, 96);
            g_wr_u32(cbuf6, h_dev6);
            let (st6j, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATECONTEXT, cbuf6, 96);
            checked(fails, checks, "F6", &format!("HDC path CREATECONTEXT -> {:#x}", st6j), st6j == 0);
            let h_ctx6 = g_rd_u32(cbuf6 + 32);
            checked(fails, checks, "F6", &format!("HDC path hContext = {}", h_ctx6), h_ctx6 != 0);
            if st6j == 0 && h_ctx6 != 0 {
                let dctx6 = guest_alloc(96);
                g_zero(dctx6, 96);
                g_wr_u32(dctx6, h_ctx6);
                let (st6k, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYCONTEXT, dctx6, 96);
                checked(fails, checks, "F6", &format!("HDC path DESTROYCONTEXT -> {:#x}", st6k), st6k == 0);
            }
            let ddev6 = guest_alloc(64);
            g_zero(ddev6, 64);
            g_wr_u32(ddev6, h_dev6);
            let (st6l, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYDEVICE, ddev6, 64);
            checked(fails, checks, "F6", &format!("HDC path DESTROYDEVICE -> {:#x}", st6l), st6l == 0);
        }
    }

    // F5: REMOVE_DEVICE unregisters the adapter.
    let st_rm = own_pnp_remove_device();
    checked(fails, checks, "F5", &format!("PnP REMOVE_DEVICE IRP -> {:#x}", st_rm), st_rm == 0);
    if let Some(fo) = &fdo_obj {
        let io = IoManager::new();
        checked(fails, checks, "F5", "FDO PnP state Removed", io.pnp_state(fo) == Some(PnpState::Removed));
    }
    checked(fails, checks, "F5", "adapter unregistered after remove", !own_adapter_registered());
    checked(fails, checks, "F5", "started flag cleared after remove", !own_started());
    checked(fails, checks, "F5", "adapter record None after remove", own_adapter_record().is_none());
    g_zero(buf, 392);
    let (st_e3, _, _) = ioctl(handle, IOCTL_D3DKMT_ENUMADAPTERS, buf, 392);
    let n3 = g_rd_u32(buf);
    checked(fails, checks, "F5", &format!("ENUMADAPTERS post-remove -> {:#x} num={}", st_e3, n3), st_e3 == 0 && n3 == 0);
    let obuf3 = guest_alloc(16);
    g_zero(obuf3, 16);
    g_wr_u64(obuf3 + 8, ADAPTER_LUID);
    let (st_o3, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMLUID, obuf3, 16);
    checked(fails, checks, "F5", &format!("OPENADAPTERFROMLUID post-remove -> {:#x}", st_o3), st_o3 != 0);
    let hbuf_post = guest_alloc(32);
    g_zero(hbuf_post, 32);
    g_wr_u64(hbuf_post, 0x1000);
    let (st_h2, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMHDC, hbuf_post, 32);
    checked(fails, checks, "F5", &format!("OPENADAPTERFROMHDC post-remove -> {:#x}", st_h2), st_h2 != 0);
    let rbuf_post = guest_alloc(2080);
    g_zero(rbuf_post, 2080);
    let qbuf_post = guest_alloc(32);
    g_zero(qbuf_post, 32);
    g_wr_u32(qbuf_post, ADAPTER_HANDLE);
    g_wr_u32(qbuf_post + 8, KMTQAITYPE_ADAPTERREGISTRYINFO);
    g_wr_u64(qbuf_post + 16, rbuf_post);
    g_wr_u32(qbuf_post + 24, 2080);
    let (st_r2, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf_post, 32);
    checked(fails, checks, "F5", &format!("QUERYADAPTERINFO registry post-remove -> {:#x}", st_r2), st_r2 != 0);
    // A removed FDO takes no further PnP IRPs.
    let st3b = own_pnp_start_device();
    checked(fails, checks, "F5", &format!("START_DEVICE on removed FDO -> {:#x}", st3b), st3b != 0);
}
