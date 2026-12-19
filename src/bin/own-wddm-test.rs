//! own-wddm-test: the own WDDM adapter driver, end to end, no genuine
//! dxgkrnl.sys, no window, no screenshot.
//!
//! O1 driver init: \Device\DxgKrnl exists, dispatch installed, open works.
//! O2 AddDevice: SUCCESS, non-NULL miniport ctx, non-NULL FDO, driver
//!     DeviceObject head == FDO, FDO DPC routine/context correct.
//! O3 StartDevice: SUCCESS, started, 1 source, 1 child, interrupt +
//!     DPC fire (interrupt_count >= 1, dpc_count >= 1).
//! O4 adapter surface via IOCTL: ENUMADAPTERS (1 adapter, our LUID, 1
//!     source), OPENADAPTERFROMLUID, QUERYADAPTERINFO UMDRIVERPRIVATE
//!     (8 formats, B8G8R8A8_UNORM + R8G8B8A8_UNORM), QUERYSEGMENT
//!     two-pass (2 segments, VRAM 3 GiB, aperture 1 GiB).
//! O5 headless present via IOCTL: CREATEDEVICE / CREATECONTEXT /
//!     CREATEALLOCATION / RENDER / PRESENT, then interrupt + drain +
//!     wait_fence. Verified by miniport state (submit_count >= 1,
//!     present_count >= 1, last_present_color == 0xFF2080E0,
//!     interrupt_count >= 1, dpc_count >= 1, fence signaled).
//! Exit 0 = all checks pass. No window, no screenshot, no env gate.

use orakernel::dxgkrnl::{
    miniport_state, wait_fence, IOCTL_D3DKMT_CREATEALLOCATION, IOCTL_D3DKMT_CREATECONTEXT,
    IOCTL_D3DKMT_CREATEDEVICE, IOCTL_D3DKMT_ENUMADAPTERS, IOCTL_D3DKMT_PRESENT,
    IOCTL_D3DKMT_QUERYADAPTERINFO, IOCTL_D3DKMT_RENDER,
};
use orakernel::ntshim::{
    drain_dpcs, g_rd_u32, g_rd_u64, g_wr_u32, g_wr_u64, g_zero, guest_alloc,
    trigger_interrupt, DEVICE_OBJECT_SIZE, DO_DEVICE_OBJECT,
    KDPC_DEFERRED_CONTEXT, KDPC_DEFERRED_ROUTINE,
};
use orakernel::own_wddm::{
    own_add_device, own_device_object, own_dispatch_installed, own_driver_init,
    own_driver_object, own_fdo, own_miniport_ctx, own_start_device, own_started,
    ADAPTER_HANDLE, ADAPTER_LUID, IOCTL_D3DKMT_CLOSEADAPTER, IOCTL_D3DKMT_DESTROYCONTEXT,
    IOCTL_D3DKMT_DESTROYDEVICE, IOCTL_D3DKMT_OPENADAPTERFROMLUID,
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
            "own-wddm-test: {} failed, {} passed",
            fails.len(),
            checks.len()
        );
        exit(1);
    }
    println!("own-wddm-test: all {} checks passed", checks.len());
    exit(0);
}

fn run(fails: &mut Vec<String>, checks: &mut Vec<String>) {
    // O1: driver init.
    let (drv, _dev) = match own_driver_init() {
        Ok(v) => v,
        Err(s) => {
            checked(fails, checks, "O1", &format!("driver init -> {:#x}", s), false);
            return;
        }
    };
    checked(fails, checks, "O1", &format!("driver object = {:#x}", drv), drv != 0);
    checked(fails, checks, "O1", "driver object recorded", own_driver_object() == drv);
    checked(fails, checks, "O1", "\\Device\\DxgKrnl exists", own_device_object().is_some());
    checked(fails, checks, "O1", "dispatch installed", own_dispatch_installed());
    let mut handle: u64 = 0;
    match open_device_file("\\Device\\DxgKrnl") {
        Ok(h) => {
            handle = h;
            checked(fails, checks, "O1", &format!("open \\Device\\DxgKrnl succeeds (handle {})", h), true);
        }
        Err(st) => {
            checked(fails, checks, "O1", &format!("open \\Device\\DxgKrnl -> {:#x}", st), false);
        }
    }

    // O2: AddDevice.
    let pdo = guest_alloc(DEVICE_OBJECT_SIZE);
    g_zero(pdo, DEVICE_OBJECT_SIZE);
    let st = own_add_device(pdo);
    checked(fails, checks, "O2", &format!("AddDevice -> {:#x}", st), st == 0);
    let ctx = own_miniport_ctx();
    checked(fails, checks, "O2", &format!("miniport ctx = {:#x}", ctx), ctx != 0);
    checked(fails, checks, "O2", &format!("FDO = {:#x}", own_fdo()), own_fdo() != 0);
    let fdo = own_fdo();
    if fdo != 0 {
        let drv_do = g_rd_u64(drv + DO_DEVICE_OBJECT);
        checked(fails, checks, "O2", "driver DeviceObject head == FDO", drv_do == fdo);
        let kdpc = g_rd_u64(fdo + 144);
        checked(fails, checks, "O2", "FDO DPC present", kdpc != 0);
        if kdpc != 0 {
            let routine = g_rd_u64(kdpc + KDPC_DEFERRED_ROUTINE);
            let dpc_ctx = g_rd_u64(kdpc + KDPC_DEFERRED_CONTEXT);
            checked(
                fails,
                checks,
                "O2",
                "FDO DPC routine is mp_dpc_routine",
                routine == orakernel::dxgkrnl::mp_dpc_routine as *const () as u64,
            );
            checked(fails, checks, "O2", "FDO DPC context == miniport ctx", dpc_ctx == ctx);
        }
    }
    if st != 0 || ctx == 0 {
        return;
    }

    // O3: StartDevice.
    let st3 = own_start_device();
    checked(fails, checks, "O3", &format!("StartDevice -> {:#x}", st3), st3 == 0);
    checked(fails, checks, "O3", "started flag set", own_started());
    let mst = miniport_state();
    checked(fails, checks, "O3", &format!("miniport started = {}", mst.started), mst.started);
    checked(fails, checks, "O3", &format!("num_sources = {}", mst.num_sources), mst.num_sources == 1);
    checked(fails, checks, "O3", &format!("num_children = {}", mst.num_children), mst.num_children == 1);
    trigger_interrupt();
    drain_dpcs();
    let mst = miniport_state();
    checked(fails, checks, "O3", &format!("interrupt_count = {}", mst.interrupt_count), mst.interrupt_count >= 1);
    checked(fails, checks, "O3", &format!("dpc_count = {}", mst.dpc_count), mst.dpc_count >= 1);
    if st3 != 0 {
        return;
    }

    if handle == 0 {
        return;
    }

    // O4: adapter surface via IOCTL.
    let buf = guest_alloc(392);
    g_zero(buf, 392);
    let (st4, _iosb, _info) = ioctl(handle, IOCTL_D3DKMT_ENUMADAPTERS, buf, 392);
    checked(fails, checks, "O4", &format!("ENUMADAPTERS -> {:#x}", st4), st4 == 0);
    let n = g_rd_u32(buf);
    checked(fails, checks, "O4", &format!("NumAdapters = {}", n), n >= 1);
    let h_adapter = g_rd_u32(buf + 8);
    checked(fails, checks, "O4", &format!("hAdapter = {}", h_adapter), h_adapter == ADAPTER_HANDLE);
    let luid = g_rd_u64(buf + 16);
    checked(fails, checks, "O4", &format!("LUID = {:#x}", luid), luid == ADAPTER_LUID);
    let nsrc = g_rd_u32(buf + 24);
    checked(fails, checks, "O4", &format!("NumOfSources = {}", nsrc), nsrc == 1);
    if st4 != 0 || n == 0 {
        return;
    }

    // OPENADAPTERFROMLUID.
    let buf2 = guest_alloc(16);
    g_zero(buf2, 16);
    g_wr_u64(buf2 + 8, ADAPTER_LUID);
    let (st4b, _, _) = ioctl(handle, IOCTL_D3DKMT_OPENADAPTERFROMLUID, buf2, 16);
    checked(fails, checks, "O4", &format!("OPENADAPTERFROMLUID -> {:#x}", st4b), st4b == 0);
    let h_open = g_rd_u32(buf2);
    checked(fails, checks, "O4", &format!("opened hAdapter = {}", h_open), h_open == ADAPTER_HANDLE);

    // QUERYADAPTERINFO UMDRIVERPRIVATE (type 2): the 8-format list.
    let qout = guest_alloc(40);
    g_zero(qout, 40);
    let qbuf = guest_alloc(32);
    g_zero(qbuf, 32);
    g_wr_u32(qbuf, ADAPTER_HANDLE);
    g_wr_u32(qbuf + 8, 0); // UMDRIVERPRIVATE
    g_wr_u64(qbuf + 16, qout);
    g_wr_u32(qbuf + 24, 40);
    let (st4c, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf, 32);
    checked(fails, checks, "O4", &format!("QUERYADAPTERINFO UMDRIVERPRIVATE -> {:#x}", st4c), st4c == 0);
    let fcount = g_rd_u32(qout);
    checked(fails, checks, "O4", &format!("format count = {}", fcount), fcount == 8);
    let f0 = g_rd_u32(qout + 4);
    checked(fails, checks, "O4", &format!("format[0] = {:#x}", f0), f0 == 28);
    let f1 = g_rd_u32(qout + 8);
    checked(fails, checks, "O4", &format!("format[1] = {:#x}", f1), f1 == 87);

    // QUERYADAPTERINFO QUERYSEGMENT (type 2): two-pass over the
    // DXGK_QUERYSEGMENTOUT struct (NbSegment @0, pSegmentDescriptor @8).
    // Pass 1: no descriptor array — the miniport reports NbSegment.
    let qso = guest_alloc(32);
    g_zero(qso, 32);
    let qbuf2 = guest_alloc(32);
    g_zero(qbuf2, 32);
    g_wr_u32(qbuf2, ADAPTER_HANDLE);
    g_wr_u32(qbuf2 + 8, 2); // QUERYSEGMENT
    g_wr_u64(qbuf2 + 16, qso);
    g_wr_u32(qbuf2 + 24, 32);
    let (st4d, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf2, 32);
    let seg_count = g_rd_u32(qso);
    checked(fails, checks, "O4", &format!("QUERYSEGMENT pass 1 -> {:#x} NbSegment={}", st4d, seg_count), st4d == 0 && seg_count == 2);
    if st4d == 0 && seg_count == 2 {
        // Pass 2: provide the descriptor array (56 bytes each).
        let desc = guest_alloc(112);
        g_zero(desc, 112);
        g_wr_u64(qso + 8, desc);
        let qbuf3 = guest_alloc(32);
        g_zero(qbuf3, 32);
        g_wr_u32(qbuf3, ADAPTER_HANDLE);
        g_wr_u32(qbuf3 + 8, 2); // QUERYSEGMENT
        g_wr_u64(qbuf3 + 16, qso);
        g_wr_u32(qbuf3 + 24, 32);
        let (st4e, _, _) = ioctl(handle, IOCTL_D3DKMT_QUERYADAPTERINFO, qbuf3, 32);
        checked(fails, checks, "O4", &format!("QUERYSEGMENT pass 2 -> {:#x}", st4e), st4e == 0);
        let vram = g_rd_u64(desc + 16);
        checked(fails, checks, "O4", &format!("segment[0] size = {:#x} (VRAM)", vram), vram == 0xC000_0000);
        let aperture = g_rd_u64(desc + 56 + 16);
        checked(fails, checks, "O4", &format!("segment[1] size = {:#x} (aperture)", aperture), aperture == 0x4000_0000);
    }

    // O5: headless present via IOCTL.
    let dbuf = guest_alloc(64);
    g_zero(dbuf, 64);
    g_wr_u32(dbuf, ADAPTER_HANDLE);
    let (st5, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATEDEVICE, dbuf, 64);
    checked(fails, checks, "O5", &format!("CREATEDEVICE -> {:#x}", st5), st5 == 0);
    let h_device = g_rd_u32(dbuf + 12);
    checked(fails, checks, "O5", &format!("hDevice = {}", h_device), h_device != 0);
    if st5 != 0 || h_device == 0 {
        return;
    }

    let cbuf = guest_alloc(96);
    g_zero(cbuf, 96);
    g_wr_u32(cbuf, h_device);
    let (st5b, _, _) = ioctl(handle, IOCTL_D3DKMT_CREATECONTEXT, cbuf, 96);
    checked(fails, checks, "O5", &format!("CREATECONTEXT -> {:#x}", st5b), st5b == 0);
    let h_context = g_rd_u32(cbuf + 32);
    checked(fails, checks, "O5", &format!("hContext = {}", h_context), h_context != 0);
    let dma_buf = g_rd_u64(cbuf + 40);
    let dma_size = g_rd_u32(cbuf + 48);
    checked(fails, checks, "O5", &format!("DMA buffer = {:#x} size {}", dma_buf, dma_size), dma_buf != 0 && dma_size > 0);
    if st5b != 0 || h_context == 0 {
        return;
    }

    // CREATEALLOCATION (standard allocation: one 64-byte info struct).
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
    checked(fails, checks, "O5", &format!("CREATEALLOCATION -> {:#x}", st5c), st5c == 0);
    let h_alloc = g_rd_u32(alloc_info);
    checked(fails, checks, "O5", &format!("hAllocation = {}", h_alloc), h_alloc != 0);

    // RENDER: command in the DMA buffer (pointer @12, length @8).
    let cmd = dma_buf;
    g_wr_u32(cmd, 0xE0E0E0E0);
    let rbuf = guest_alloc(384);
    g_zero(rbuf, 384);
    g_wr_u32(rbuf, h_context);
    g_wr_u32(rbuf + 8, 4);
    g_wr_u64(rbuf + 12, dma_buf);
    let (st5d, _, _) = ioctl(handle, IOCTL_D3DKMT_RENDER, rbuf, 384);
    checked(fails, checks, "O5", &format!("RENDER -> {:#x}", st5d), st5d == 0);

    // PRESENT (headless: no HWND, color 0xFF2080E0).
    let pbuf = guest_alloc(448);
    g_zero(pbuf, 448);
    g_wr_u32(pbuf, h_context);
    g_wr_u32(pbuf + 20, h_alloc);
    g_wr_u32(pbuf + 28, 0xFF20_80E0);
    let (st5e, _, _) = ioctl(handle, IOCTL_D3DKMT_PRESENT, pbuf, 448);
    checked(fails, checks, "O5", &format!("PRESENT -> {:#x}", st5e), st5e == 0);

    // Fence + interrupt + DPC, then verify miniport state.
    trigger_interrupt();
    drain_dpcs();
    let mst = miniport_state();
    checked(fails, checks, "O5", &format!("submit_count = {}", mst.submit_count), mst.submit_count >= 1);
    checked(fails, checks, "O5", &format!("present_count = {}", mst.present_count), mst.present_count >= 1);
    checked(fails, checks, "O5", &format!("last_present_color = {:#x}", mst.last_present_color), mst.last_present_color == 0xFF20_80E0);
    checked(fails, checks, "O5", &format!("interrupt_count = {}", mst.interrupt_count), mst.interrupt_count >= 1);
    checked(fails, checks, "O5", &format!("dpc_count = {}", mst.dpc_count), mst.dpc_count >= 1);
    let fence = wait_fence(1, 5000);
    checked(fails, checks, "O5", &format!("wait_fence(1) = {:?}", fence), fence.is_some());

    // Cleanup: destroy context/device, close adapter.
    let dctx = guest_alloc(96);
    g_zero(dctx, 96);
    g_wr_u32(dctx, h_context);
    let (st5f, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYCONTEXT, dctx, 96);
    checked(fails, checks, "O5", &format!("DESTROYCONTEXT -> {:#x}", st5f), st5f == 0);
    let ddev = guest_alloc(64);
    g_zero(ddev, 64);
    g_wr_u32(ddev, h_device);
    let (st5g, _, _) = ioctl(handle, IOCTL_D3DKMT_DESTROYDEVICE, ddev, 64);
    checked(fails, checks, "O5", &format!("DESTROYDEVICE -> {:#x}", st5g), st5g == 0);
    let cbuf2 = guest_alloc(16);
    g_zero(cbuf2, 16);
    g_wr_u32(cbuf2, ADAPTER_HANDLE);
    let (st5h, _, _) = ioctl(handle, IOCTL_D3DKMT_CLOSEADAPTER, cbuf2, 16);
    checked(fails, checks, "O5", &format!("CLOSEADAPTER -> {:#x}", st5h), st5h == 0);
}
